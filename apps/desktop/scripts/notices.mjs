// Run on macOS after pnpm install and cargo fetch. No network lookups for notices.
import { execFileSync } from "node:child_process"
import { readFileSync, writeFileSync, readdirSync, existsSync, realpathSync } from "node:fs"
import { dirname, join, resolve } from "node:path"
import { fileURLToPath } from "node:url"
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..")
const workspaceRoot = resolve(root, "../..")
const text = (path) => readFileSync(path, "utf8").replaceAll("\r\n", "\n").trim()
const attributions = text(join(root, "ATTRIBUTIONS.txt"))
const manual = new Set(attributions.split("\n").filter((line) => /^(cargo|npm) \S+@\S+$/.test(line)))
const packages = new Map()
const licenses = new Map()
function record(id, dir, license, extra) {
  if (packages.has(id)) return
  const files = readdirSync(dir, { withFileTypes: true })
    .filter((f) => f.isFile() && /^(?:licen[sc]e|copying|notice|copyright)(?:[-_. ].*)?$/i.test(f.name))
    .map((f) => f.name)
  if (extra && !files.includes(extra)) files.push(extra)
  const label = typeof license === "string" ? license : license?.type
  if (!files.length && !manual.has(id))
    throw Error("Review and add missing license text to ATTRIBUTIONS.txt for " + id)
  packages.set(id, label || "see included text")
  for (const file of files.sort()) {
    const body = text(join(dir, file)).replace(/[ \t]+$/gm, "")
    if (!body || body.includes("\u0000")) throw Error("Invalid notice in " + id)
    if (!licenses.has(body)) licenses.set(body, new Set())
    licenses.get(body).add(id)
  }
}
const seen = new Set()
function visit(dir, first = false) {
  if (seen.has(dir)) return
  seen.add(dir)
  const pkg = JSON.parse(text(join(dir, "package.json")))
  if (!first)
    record(
      "npm " + pkg.name + "@" + pkg.version,
      dir,
      pkg.license ?? pkg.licenses?.map((l) => l.type).join(" OR "),
    )
  for (const name of Object.keys({
    ...pkg.dependencies,
    ...pkg.peerDependencies,
    ...pkg.optionalDependencies,
  }).sort()) {
    let cur = dir,
      found = false
    while (cur.startsWith(workspaceRoot)) {
      const dep = join(cur, "node_modules", name)
      if (existsSync(join(dep, "package.json"))) {
        visit(realpathSync(dep))
        found = true
        break
      }
      cur = dirname(cur)
    }
    if (!found && pkg.dependencies?.[name] && !pkg.optionalDependencies?.[name])
      throw Error("Missing dependency " + name)
  }
}
visit(root, true)
for (const target of ["aarch64-apple-darwin", "x86_64-apple-darwin"]) {
  const visited = new Set()
  const metadata = JSON.parse(
    execFileSync(
      "cargo",
      ["metadata", "--locked", "--offline", "--format-version", "1", "--filter-platform", target],
      { cwd: join(root, "src-tauri"), maxBuffer: 32 * 1024 * 1024 },
    ),
  )
  const crates = new Map(metadata.packages.map((pkg) => [pkg.id, pkg]))
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]))
  function cargo(id) {
    if (visited.has(id)) return
    visited.add(id)
    const pkg = crates.get(id)
    if (id !== metadata.resolve.root)
      record(
        "cargo " + pkg.name + "@" + pkg.version,
        dirname(pkg.manifest_path),
        pkg.license,
        pkg.license_file,
      )
    for (const dep of nodes.get(id).deps) if (dep.dep_kinds.some((k) => k.kind === null)) cargo(dep.pkg)
  }
  cargo(metadata.resolve.root)
}
for (const id of manual) {
  if (!packages.has(id)) throw Error("Review stale manual attribution for " + id)
}
for (const title of ["CC0 1.0 Universal", "Mozilla Public License Version 2.0"]) {
  if (![...licenses.keys()].some((body) => body.includes(title)))
    throw Error("Missing referenced license: " + title)
}
const inventory = [...packages.keys()].sort().map((id) => id + "  " + packages.get(id))
const notices = [...licenses].map(([body, ids]) => [...ids].sort().join(", ") + "\n\n" + body).sort()
const content =
  [
    "Traday — Apache-2.0",
    text(join(workspaceRoot, "LICENSE")),
    attributions,
    "Dependency inventory\n\n" + inventory.join("\n"),
    ...notices,
  ].join("\n\n--------------------\n\n") + "\n"
const path = join(root, "src-tauri/THIRD_PARTY_NOTICES.txt")
if (process.argv.includes("--check")) {
  if (content.trim() !== text(path)) throw Error("Stale third-party notices. Run pnpm notices on macOS.")
} else writeFileSync(path, content)
console.log(packages.size + " dependencies, " + notices.length + " distinct notice texts")
