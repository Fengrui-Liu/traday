import { execFileSync } from "node:child_process"
import { existsSync, readFileSync, statSync } from "node:fs"
import { dirname, relative, resolve } from "node:path"
import { fileURLToPath } from "node:url"

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..")

function listMarkdownFiles() {
  const tracked = execFileSync("git", ["ls-files", "-z", "*.md"], { cwd: root, encoding: "utf8" })
    .split("\0")
    .filter(Boolean)
  const untracked = execFileSync("git", ["ls-files", "-z", "--others", "--exclude-standard", "*.md"], {
    cwd: root,
    encoding: "utf8",
  })
    .split("\0")
    .filter(Boolean)
  return [...new Set([...tracked, ...untracked])]
    .filter((f) => existsSync(resolve(root, f)))
    .sort()
}

function stripFencedCode(md) {
  return md.replace(/^```[\s\S]*?^```/gm, "")
}

function githubSlug(heading) {
  return heading
    .trim()
    .replace(/`([^`]*)`/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/<[^>]+>/g, "")
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s-]/gu, "")
    .trim()
    .replace(/\s+/g, "-")
}

const headingCache = new Map()
function getAnchors(absPath) {
  if (headingCache.has(absPath)) return headingCache.get(absPath)
  const text = stripFencedCode(readFileSync(absPath, "utf8"))
  const anchors = new Set()
  const counts = new Map()
  for (const match of text.matchAll(/^#{1,6}\s+(.+?)\s*#*$/gm)) {
    const base = githubSlug(match[1])
    if (!base) continue
    const n = counts.get(base) ?? 0
    counts.set(base, n + 1)
    anchors.add(n === 0 ? base : `${base}-${n}`)
  }
  for (const match of text.matchAll(/\b(?:id|name)=["']([^"']+)["']/g)) {
    anchors.add(match[1])
  }
  headingCache.set(absPath, anchors)
  return anchors
}

function extractTargets(md) {
  const clean = stripFencedCode(md)
  const targets = []
  // Markdown links & images: [text](target)
  for (const match of clean.matchAll(/!?\[[^\]]*\]\(([^)\s]+)(?:\s+["'][^"']*["'])?\)/g)) {
    targets.push(match[1])
  }
  // HTML href / src / srcset attributes
  for (const match of clean.matchAll(/\b(?:href|src|srcset)=["']([^"']+)["']/g)) {
    for (const part of match[1].split(",")) {
      const url = part.trim().split(/\s+/)[0]
      if (url) targets.push(url)
    }
  }
  return targets
}

const files = listMarkdownFiles()
const errors = []

for (const relFile of files) {
  const absFile = resolve(root, relFile)
  const md = readFileSync(absFile, "utf8")
  for (const raw of extractTargets(md)) {
    if (/^(?:https?:|mailto:|tel:|data:|javascript:)/i.test(raw)) continue
    const [pathPart, hashPart] = raw.split("#")
    const targetPath = pathPart ? resolve(dirname(absFile), decodeURIComponent(pathPart)) : absFile
    if (!existsSync(targetPath)) {
      errors.push(`${relFile}: broken link -> ${raw}`)
      continue
    }
    if (hashPart && statSync(targetPath).isFile() && targetPath.endsWith(".md")) {
      const anchors = getAnchors(targetPath)
      const decodedHash = decodeURIComponent(hashPart)
      if (!anchors.has(decodedHash)) {
        errors.push(`${relFile}: missing anchor #${decodedHash} in ${relative(root, targetPath)}`)
      }
    }
  }
}

if (errors.length > 0) {
  for (const err of errors) console.error(err)
  process.exit(1)
}
console.log(`Checked ${files.length} Markdown files: all local links and anchors valid.`)
