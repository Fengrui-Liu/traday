import assert from "node:assert/strict"
import { execFileSync } from "node:child_process"
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import test from "node:test"

function fixture(t) {
  const cwd = mkdtempSync(join(tmpdir(), "traday-workspace-"))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  const write = (file, contents = "") => {
    const path = join(cwd, file)
    mkdirSync(dirname(path), { recursive: true })
    writeFileSync(path, contents, { mode: 0o755 })
  }
  return { cwd, write }
}

// Exercise Git's real file selection in a disposable repository. Only record
// package commands so these tests also work with a single app installed.
function push(t, files, installed, { cargoAudit = false, includeCargo = false } = {}) {
  const { cwd, write } = fixture(t)
  const basePath = (process.env.PATH || "")
    .split(":")
    .filter((dir) => dir && !existsSync(join(dir, "cargo-audit")))
    .join(":")
  const env = { PATH: join(cwd, "bin") + ":" + basePath, HOME: cwd, TMPDIR: tmpdir() }
  const git = (...args) => execFileSync("git", args, { cwd, env, encoding: "utf8" }).trim()
  git("init", "-q")
  for (const file of files) write(file)
  git("add", "--", ...files)
  const sha = git(
    "-c",
    "user.name=Test",
    "-c",
    "user.email=test@example.org",
    "commit-tree",
    git("write-tree"),
    "-m",
    "test",
  )
  if (installed.includes("desktop")) write("apps/desktop/node_modules/.bin/tsc")
  if (installed.includes("landing")) write("apps/landing-page/node_modules/.bin/esbuild")
  write("bin/pnpm", '#!/bin/sh\n[ "$pnpm_config_verify_deps_before_run" = warn ] || exit 1\necho "pnpm $*"\n')
  write("bin/cargo", '#!/bin/sh\necho "cargo $*"\n')
  if (cargoAudit) write("bin/cargo-audit", "#!/bin/sh\nexit 0\n")
  const input = `refs/heads/main ${sha} refs/heads/main ${"0".repeat(40)}\n`
  return execFileSync("bash", [join(import.meta.dirname, "../.githooks/pre-push")], {
    cwd,
    env,
    input,
    encoding: "utf8",
  })
    .split("\n")
    .filter((line) => line.startsWith("pnpm ") || (includeCargo && line.startsWith("cargo ")))
}

test("a landing-only install can push a package and lockfile change", (t) => {
  assert.deepEqual(push(t, ["apps/landing-page/package.json", "pnpm-lock.yaml"], ["landing"]), [
    "pnpm test:landing",
    "pnpm audit --audit-level=high --ignore-registry-errors",
  ])
})

test("shared configuration checks only installed apps", (t) => {
  const calls = push(t, ["pnpm-workspace.yaml"], ["desktop"])
  assert.ok(calls.some((line) => line.includes("tsc --noEmit")))
  assert.ok(calls.includes("pnpm audit --audit-level=high --ignore-registry-errors"))
  assert.ok(calls.every((line) => line.includes("traday-desktop") || line.startsWith("pnpm audit ")))
  assert.deepEqual(push(t, ["package.json"], ["landing"]), [
    "pnpm test:landing",
    "pnpm audit --audit-level=high --ignore-registry-errors",
  ])
})

test("source-only edits skip dependency audits", (t) => {
  const desktopCalls = push(t, ["apps/desktop/src/main.tsx"], ["desktop"])
  assert.ok(!desktopCalls.some((line) => line.startsWith("pnpm audit")))
  const rustCalls = push(t, ["apps/desktop/src-tauri/src/main.rs"], [], {
    cargoAudit: true,
    includeCargo: true,
  })
  assert.ok(rustCalls.some((line) => line.startsWith("cargo test ")))
  assert.ok(!rustCalls.some((line) => line.startsWith("cargo audit ")))
})

test("Cargo manifest and lockfile edits run cargo audit when installed", (t) => {
  const withAudit = push(t, ["apps/desktop/src-tauri/Cargo.lock"], [], {
    cargoAudit: true,
    includeCargo: true,
  })
  assert.ok(withAudit.includes("cargo audit --file apps/desktop/src-tauri/Cargo.lock"))

  const withoutAudit = push(t, ["apps/desktop/src-tauri/Cargo.toml"], [], {
    cargoAudit: false,
    includeCargo: true,
  })
  assert.ok(withoutAudit.some((line) => line.startsWith("cargo test ")))
  assert.ok(!withoutAudit.some((line) => line.startsWith("cargo audit ")))
})

test("shared brand changes build both installed frontends", (t) => {
  const calls = push(t, ["assets/brand/brand.css"], ["desktop", "landing"])
  assert.ok(calls.includes("pnpm --filter traday-desktop exec vite build"))
  assert.ok(calls.includes("pnpm build:landing"))
})

test("a shared file cannot suppress checks for directly edited desktop code", (t) => {
  const calls = push(t, ["apps/desktop/src/main.tsx", "pnpm-lock.yaml"], ["landing"])
  assert.ok(calls.some((line) => line.includes("tsc --noEmit")))
})

test("desktop tags validate the desktop manifests independently of the site", (t) => {
  const { cwd, write } = fixture(t)
  mkdirSync(join(cwd, "scripts"))
  copyFileSync(new URL("./check-version.mjs", import.meta.url), join(cwd, "scripts/check-version.mjs"))
  write("apps/desktop/package.json", '{"version":"1.2.3"}')
  write("apps/desktop/src-tauri/tauri.conf.json", '{"version":"1.2.3"}')
  write("apps/desktop/src-tauri/Cargo.toml", '[package]\nversion = "1.2.3"')
  write("apps/landing-page/package.json", '{"version":"0.1.0"}')
  const verify = () =>
    execFileSync(process.execPath, ["scripts/check-version.mjs", "v1.2.3"], { cwd, stdio: "pipe" })
  verify()
  write("apps/desktop/src-tauri/Cargo.toml", '[package]\nversion = "1.2.4"')
  assert.throws(verify, /Tag differs from Cargo.toml/)
})

test("renaming or deleting a linked file triggers Markdown link checks on pre-push", (t) => {
  const { cwd, write } = fixture(t)
  mkdirSync(join(cwd, "scripts"))
  copyFileSync(new URL("./check-links.mjs", import.meta.url), join(cwd, "scripts/check-links.mjs"))
  const env = { PATH: process.env.PATH, HOME: cwd, TMPDIR: tmpdir() }
  const git = (...args) => execFileSync("git", args, { cwd, env, encoding: "utf8" }).trim()
  git("init", "-q")
  write("docs/GUIDE.md", "See [src](../src/foo.rs).\n")
  write("src/foo.rs", "fn main() {}\n")
  git("add", "-A")
  const baseSha = git(
    "-c",
    "user.name=Test",
    "-c",
    "user.email=test@example.org",
    "commit-tree",
    git("write-tree"),
    "-m",
    "base",
  )
  // Move src/foo.rs -> src/bar.rs without updating docs/GUIDE.md
  rmSync(join(cwd, "src/foo.rs"))
  write("src/bar.rs", "fn main() {}\n")
  git("add", "-A")
  const headSha = git(
    "-c",
    "user.name=Test",
    "-c",
    "user.email=test@example.org",
    "commit-tree",
    git("write-tree"),
    "-p",
    baseSha,
    "-m",
    "move",
  )
  const input = `refs/heads/main ${headSha} refs/heads/main ${baseSha}\n`
  assert.throws(
    () =>
      execFileSync("bash", [join(import.meta.dirname, "../.githooks/pre-push")], {
        cwd,
        env,
        input,
        stdio: "pipe",
      }),
    /docs\/GUIDE\.md: broken link -> \.\.\/src\/foo\.rs/,
  )
})
