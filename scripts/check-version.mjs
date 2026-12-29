import { readFileSync } from "node:fs"

const read = (name) => readFileSync(new URL("../" + name, import.meta.url), "utf8")
const tag = process.argv[2]
if (!/^v\d+\.\d+\.\d+$/.test(tag)) throw Error("Expected tag vMAJOR.MINOR.PATCH")

const files = ["apps/desktop/package.json", "apps/desktop/src-tauri/tauri.conf.json"]
for (const file of files) {
  if (JSON.parse(read(file)).version !== tag.slice(1)) throw Error("Tag differs from " + file)
}
const cargo = read("apps/desktop/src-tauri/Cargo.toml").split(/^\[(?!package\])/m)[0]
if (cargo.match(/^version\s*=\s*"([^"]+)"/m)?.[1] !== tag.slice(1)) throw Error("Tag differs from Cargo.toml")
console.log("Version verified", tag)
