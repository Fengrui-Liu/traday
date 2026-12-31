import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { resolve, dirname } from "node:path"
import { fileURLToPath } from "node:url"
import { build } from "vite"
import { excluded, guide, libraries, versions } from "../src/openui/guide.ts"

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..")
const outDir = resolve(root, "src-tauri/openui")
const tmpDir = resolve(root, "node_modules/.cache/traday-validator-build")
mkdirSync(outDir, { recursive: true })
mkdirSync(tmpDir, { recursive: true })

// Extract pure JSON specs from the exact React libraries so Rust/QuickJS runs
// the identical @openuidev/lang-core schema validation without React or DOM.
const specs = Object.fromEntries(
  Object.entries(libraries).map(([id, lib]) => {
    const spec = lib.toSpec()
    return [
      id,
      {
        version: versions[id],
        root: lib.root,
        schema: lib.toJSONSchema(),
        components: Object.keys(spec.components),
        functions: Object.keys(spec.functions ?? {}),
      },
    ]
  }),
)

const entryPath = resolve(tmpDir, "entry.mjs")
writeFileSync(
  entryPath,
  `import {
  createParser,
  mergeStatements,
  parseExpression,
  split,
  tokenize,
  walkAST,
} from "@openuidev/lang-core"

const SPECS = ${JSON.stringify(specs)}
const EXCLUDED = new Set(${JSON.stringify([...excluded])})
const BUILTINS = new Set([
  "Count", "First", "Last", "Sum", "Avg", "Min", "Max",
  "Sort", "Filter", "Round", "Abs", "Floor", "Ceil", "Each",
])
const FORBIDDEN = new Set([
  "Mutation", "Random", "Pick", "Shuffle", "OpenUrl", "ToAssistant", "CopyToClipboard",
])

function emptyDefault(node) {
  switch (node?.k) {
    case "Null": return true
    case "Str": return node.v === ""
    case "Arr": return node.els.length === 0
    case "Obj": return node.entries.every(([, v]) => emptyDefault(v))
    default: return false
  }
}

function checkIterations(expressions) {
  const iterations = new Set()
  for (const [id, expr] of expressions) {
    walkAST(expr, (n) => {
      if (n.k === "Comp" && n.name === "Each") iterations.add(id)
    })
  }
  if (!iterations.size) return
  const seen = new Set()
  const inspect = (node) => {
    walkAST(node, (child) => {
      if (child.k === "Comp" && child.name === "Each") {
        throw Error("多层逐行计算请使用 openui_create_script 本地计算脚本，避免嵌套 @Each")
      }
      if (child.k === "Ref" && !seen.has(child.n)) {
        seen.add(child.n)
        const next = expressions.get(child.n)
        if (next) inspect(next)
      }
    })
  }
  for (const id of iterations) {
    walkAST(expressions.get(id), (n) => {
      if (n.k === "Comp" && n.name === "Each") n.args.forEach(inspect)
    })
  }
}

function stripTextCitations(source) {
  if (!/https?:\\/\\//i.test(source)) return source
  return source.replace(
    /\\[([^\\]\\n]+)\\]\\((https?:\\/\\/([^\\/)\\s]+)[^)\\s]*)\\)/gi,
    (_, label, _url, host) => label + "（" + host + "）",
  )
}

function normalizeRoot(source, libraryId, compSet) {
  if (libraryId !== "intelligent-ui") return source
  const rootStmt = split(tokenize(source)).find((s) => s.id === "root")
  if (!rootStmt) return source
  const expr = parseExpression(rootStmt.tokens)
  if (expr.k !== "Comp" || expr.fn || expr.name === "Col" || !compSet.has(expr.name)) return source
  const start = rootStmt.tokens[0]?.start
  if (start === undefined) return source
  return source.slice(0, start) + "Col([" + source.slice(start, rootStmt.end) + "])" + source.slice(rootStmt.end)
}

globalThis.__tradayValidateOpenUI = function (payloadJson) {
  try {
    const req = JSON.parse(payloadJson)
    const spec = SPECS[req.library]
    if (!spec) return JSON.stringify({ ok: false, error: "不支持的组件库 " + req.library })

    const compSet = new Set(spec.components)
    const fnSet = new Set(spec.functions)
    let openUI = String(req.source ?? "").trim()
    if (!openUI) return JSON.stringify({ ok: false, error: "source 不能为空" })
    if (req.action === "patch") {
      if (typeof req.base !== "string" || !req.base.trim()) {
        return JSON.stringify({ ok: false, error: "缺少目标看板的基础程序，请先调用 read_dashboard" })
      }
      openUI = mergeStatements(req.base, openUI)
    }
    if (req.allowTextCitations) {
      openUI = stripTextCitations(openUI)
    }
    openUI = normalizeRoot(openUI, req.library, compSet)

    const stmts = split(tokenize(openUI))
    const maxStmts = req.library === "dashboard" ? 1024 : 256
    if (stmts.length > maxStmts) {
      return JSON.stringify({ ok: false, error: "语句过多（上限 " + maxStmts + "）" })
    }
    const seen = new Map()
    for (const s of stmts) {
      if (seen.has(s.id)) return JSON.stringify({ ok: false, error: "重复语句 " + s.id })
      const expr = parseExpression(s.tokens)
      seen.set(s.id, expr)
      walkAST(expr, (n) => {
        if (n.k === "Comp") {
          if (n.name === "Query") {
            if (n !== expr || n.args[0]?.k !== "Str" || n.args.length !== 3) {
              throw Error("仅允许 3 个参数的独立只读 Query(\\"工具名\\", {参数}, {空默认})，不要传入刷新间隔等第 4 个参数")
            }
            if (!emptyDefault(n.args[2])) {
              throw Error("Query 默认值只能为空（如 {rows: []}），不能内置模拟数据")
            }
          } else if (
            EXCLUDED.has(n.name) ||
            FORBIDDEN.has(n.name) ||
            (!compSet.has(n.name) && !BUILTINS.has(n.name) && !fnSet.has(n.name))
          ) {
            throw Error("不支持的组件或函数 " + n.name)
          }
        }
        if (n.k === "Str" && /(?:javascript:|https?:\\/\\/|file:|data:|<iframe)/i.test(n.v)) {
          throw Error("source 中不允许包含外部 URL 或链接，请只写纯文字来源名称")
        }
      })
    }
    checkIterations(seen)

    const parsed = createParser(spec.schema, spec.root).parse(openUI)
    const { meta } = parsed
    const err = meta.errors.find((e) => e.severity !== "warning")
    if (!seen.has("root") || !parsed.root || parsed.root.typeName !== spec.root || meta.incomplete || meta.unresolved.length || err) {
      const msg =
        err?.message ||
        (meta.unresolved.length
          ? "未找到引用的语句: " + meta.unresolved.join(", ")
          : "请检查根组件 " + spec.root + " 与括号匹配")
      return JSON.stringify({ ok: false, error: msg })
    }
    const maxQueries = req.library === "dashboard" ? 64 : 8
    if ((parsed.mutationStatements?.length ?? 0) > 0 || (parsed.queryStatements?.length ?? 0) > maxQueries) {
      return JSON.stringify({ ok: false, error: "仅支持限量只读查询，禁止 Mutation" })
    }
    const allowed = Array.isArray(req.allowedTools) ? new Set(req.allowedTools) : null
    const scripts = new Set(Array.isArray(req.scripts) ? req.scripts : [])
    const queries = []
    for (const q of parsed.queryStatements ?? []) {
      const name = q.toolAST?.k === "Str" ? q.toolAST.v : ""
      if (!name || q.refreshAST) {
        return JSON.stringify({ ok: false, error: "Query 必须指定有效工具名且禁止 refresh 轮询" })
      }
      if (!scripts.has(name) && (name.startsWith("calc_") || (allowed && !allowed.has(name)))) {
        return JSON.stringify({ ok: false, error: "数据工具未授权、未注册或脚本未试跑: " + name })
      }
      if (!queries.includes(name)) queries.push(name)
    }
    return JSON.stringify({ ok: true, queries })
  } catch (e) {
    return JSON.stringify({ ok: false, error: e instanceof Error ? e.message : String(e) })
  }
}
`,
)

await build({
  configFile: false,
  logLevel: "silent",
  build: {
    outDir: tmpDir,
    emptyOutDir: false,
    minify: true,
    target: "es2020",
    lib: {
      entry: entryPath,
      name: "TradayOpenUIValidator",
      formats: ["iife"],
      fileName: () => "openui_validator.js",
    },
  },
})

const bundle = readFileSync(resolve(tmpDir, "openui_validator.js"), "utf-8")
writeFileSync(resolve(outDir, "openui_validator.js"), bundle)
writeFileSync(resolve(outDir, "openui_guide.txt"), guide)
rmSync(tmpDir, { recursive: true, force: true })
console.log(
  `Generated openui_validator.js (${Math.round(bundle.length / 1024)} KB) and openui_guide.txt (${Math.round(guide.length / 1024)} KB)`,
)
