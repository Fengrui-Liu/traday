import { appendProgram, asBoard, cardsOf, normalizeDashboard, prefixFor, type CardInfo } from "./layout"
import {
  createParser,
  jsonToOpenUI,
  mergeStatements,
  parseExpression,
  split,
  tokenize,
  walkAST,
  type ASTNode,
} from "@openuidev/lang-core"
import { z } from "zod"
import type { Board, Program, Workspace } from "../../lib/workspace"
import { bindScripts, checkIterations, sameProgram, scriptsSchema } from "../../openui/scripts"
import { excluded, libraries, versions, type LibraryId } from "../../openui/guide"
import { tr } from "../../lib/i18n"

export type Target = { board: string; program: Program; card?: CardInfo; autoArrange?: boolean }
export type Proposal = {
  id: string
  title: string
  program: Program
  target?: Target
  board: string
  create?: { title: string; description: string }
  removed?: string[]
  diff?: string
}
export const uid = () => crypto.randomUUID()

const resultSchema = z.object({
  action: z.enum(["preview", "patch"]).default("preview"),
  scripts: scriptsSchema.optional(),
  queried: z.array(z.string()).optional(),
  source: z.string().trim().min(1).max(65536),
  title: z.string().trim().min(1).max(80),
  library: z.enum(["dashboard", "intelligent-ui"]),
})
// A query may start empty. Provider failures must never display fallback prices or filings.
function emptyDefault(node: ReturnType<typeof parseExpression>): boolean {
  switch (node.k) {
    case "Null":
      return true
    case "Str":
      return node.v === ""
    case "Arr":
      return node.els.length === 0
    case "Obj":
      return node.entries.every(([, value]) => emptyDefault(value))
    default:
      return false
  }
}
// lang-core parses built-in functions (including @Each) as Comp nodes
// without the fn flag. The public library spec lists only added functions.
const builtins = new Set([
  "Count",
  "First",
  "Last",
  "Sum",
  "Avg",
  "Min",
  "Max",
  "Sort",
  "Filter",
  "Round",
  "Abs",
  "Floor",
  "Ceil",
  "Each",
])
// Share the parser's declarations with the filter callback. Re-parsing a
// whole dashboard on every state notification makes the picker feel sticky.
const defaults = new WeakMap<Program, Record<string, unknown>>()
export function checked(program: Program, names?: string[]) {
  const { libraryId, libraryVersion, openUI } = program
  const lib = libraries[libraryId]
  if (!lib || versions[libraryId] !== libraryVersion) throw Error("不支持此组件版本")
  if (new TextEncoder().encode(openUI).length > (libraryId === "dashboard" ? 262144 : 65536))
    throw Error("组件定义过长")
  const spec = lib.toSpec()
  const statements = split(tokenize(openUI))
  const seen = new Map<string, ReturnType<typeof parseExpression>>()
  if (statements.length > (libraryId === "dashboard" ? 1024 : 256)) throw Error("语句过多")
  for (const s of statements) {
    if (seen.has(s.id)) throw Error("重复语句 " + s.id)
    const expr = parseExpression(s.tokens)
    seen.set(s.id, expr)
    walkAST(expr, (n) => {
      if (n.k === "Comp") {
        if (n.name === "Query") {
          if (n !== expr || n.args[0]?.k !== "Str" || n.args.length !== 3) throw Error("仅允许独立的只读查询")
          if (!emptyDefault(n.args[2])) throw Error("查询默认值只能为空，不能内置数据")
        } else if (
          excluded.has(n.name) ||
          ["Mutation", "Random", "Pick", "Shuffle", "OpenUrl", "ToAssistant", "CopyToClipboard"].includes(
            n.name,
          ) ||
          (!Object.hasOwn(spec.components, n.name) &&
            !builtins.has(n.name) &&
            !Object.hasOwn(spec.functions ?? {}, n.name))
        ) {
          throw Error("不支持的组件或操作 " + n.name)
        }
      }
      if (n.k === "Str" && /(?:javascript:|https?:\/\/|file:|data:|<iframe)/i.test(n.v))
        throw Error("不允许外部链接")
    })
  }
  checkIterations(seen)
  const parsed = createParser(lib.toJSONSchema(), lib.root).parse(openUI)
  const { meta } = parsed
  const error = meta.errors.find((e) => e.severity !== "warning")
  if (
    !seen.has("root") ||
    !parsed.root ||
    parsed.root.typeName !== lib.root ||
    meta.incomplete ||
    meta.unresolved.length ||
    error
  ) {
    throw Error(
      error?.message ||
        (meta.unresolved.length
          ? "未找到语句 " + meta.unresolved.join(", ")
          : "请检查根组件 " + lib.root + " 与括号"),
    )
  }
  if (
    (parsed.mutationStatements?.length ?? 0) > 0 ||
    (parsed.queryStatements?.length ?? 0) > (libraryId === "dashboard" ? 64 : 8)
  )
    throw Error("仅支持限量只读查询")
  const tools = new Set<string>()
  for (const q of parsed.queryStatements ?? []) {
    const name = q.toolAST?.k === "Str" ? q.toolAST.v : ""
    const script = program.scripts?.find((s) => s.name === name)
    if (!name || (!script && (name.startsWith("calc_") || (names && !names.includes(name)))) || q.refreshAST)
      throw Error("数据来源未授权或已停用")
    tools.add(name)
  }
  defaults.set(program, parsed.stateDeclarations ?? {})
  return [...tools]
}

// The upstream Text component suggests Markdown links. Keep the attribution
// as plain text in model proposals. Never rewrite a query, a filter default,
// or a reference shared with a non-text expression. checked() still rejects
// URLs in the resulting program and in all saved or manually edited programs.
function plainCitations(source: string, library: LibraryId) {
  if (!/https?:\/\//i.test(source)) return source
  const parts = split(tokenize(source)).map((s) => ({ ...s, expr: parseExpression(s.tokens) }))
  const captions = new Set<ASTNode>()
  const cited = new Set<string>()
  const other = new Set<string>()
  for (const { id, expr } of parts) {
    if (!id.startsWith("$") && !(expr.k === "Comp" && expr.name === "Query"))
      walkAST(expr, (node) => {
        if (node.k === "Comp" && node.name === "Text" && node.args[0])
          walkAST(node.args[0], (child) => captions.add(child))
      })
    walkAST(expr, (node) => {
      if (node.k === "Ref") (captions.has(node) ? cited : other).add(node.n)
    })
  }
  for (const { id, start, end, expr } of parts.reverse()) {
    let changed = false
    // A Text template may look up a different source for each row.
    if (
      !id.startsWith("$") &&
      expr.k === "Obj" &&
      expr.entries.length > 0 &&
      cited.has(id) &&
      !other.has(id) &&
      expr.entries.every(([, v]) => v.k === "Str" && /^https?:\/\/\S+$/i.test(v.v))
    ) {
      for (const [, v] of expr.entries) {
        if (v.k === "Str") v.v = new URL(v.v).hostname
      }
      changed = true
    }
    walkAST(expr, (node) => {
      if (node.k === "Str" && captions.has(node)) {
        const text = node.v.replace(
          /\[([^\]\n]+)\]\((https?:\/\/[^)\s]+)\)/gi,
          (_, label, url) => label + "（" + new URL(url).hostname + "）",
        )
        if (text !== node.v) {
          node.v = text
          changed = true
        }
      }
    })
    if (!changed) continue
    // Use the SDK to escape string literals and preserve formula structure.
    const lib = libraries[library]
    const serialized = jsonToOpenUI(
      { type: "element", typeName: lib.root!, props: {}, partial: false },
      lib,
      {
        stateDeclarations: { [id]: expr },
      },
    )
    source = source.slice(0, start) + serialized.slice(serialized.indexOf("\n") + 1) + source.slice(end)
  }
  return source
}

// A standalone Card is valid in the upstream app, but our library root is
// Col. Wrap the original expression only. All normal AST checks still apply.
function normalizeRoot(source: string, library: LibraryId) {
  if (library !== "intelligent-ui") return source
  const root = split(tokenize(source)).find((s) => s.id === "root")
  if (!root) return source
  const expr = parseExpression(root.tokens)
  if (
    expr.k !== "Comp" ||
    expr.fn ||
    expr.name === "Col" ||
    !Object.hasOwn(libraries[library].toSpec().components, expr.name)
  )
    return source
  const start = root.tokens[0].start
  if (start === undefined) return source
  return source.slice(0, start) + "Col([" + source.slice(start, root.end) + "])" + source.slice(root.end)
}
export function propose(raw: unknown, board: string, names: string[], target?: Target): Proposal {
  const r = resultSchema.parse(raw)
  const edit = r.action === "patch"
  if (edit && (!target || target.board !== board || target.program.libraryId !== r.library))
    throw Error("请重新引用要修改的组件")
  const source = edit ? mergeStatements(target!.program.openUI, r.source) : r.source
  const openUI = normalizeRoot(plainCitations(source, r.library), r.library)
  const scripts = new Map((edit ? target?.program.scripts : [])?.map((s) => [s.name, s]))
  for (const script of r.scripts ?? []) {
    if (!r.queried?.includes(script.name) || script.tools.some((t) => !names.includes(t)))
      throw Error("计算脚本未通过数据试跑")
    scripts.set(script.name, script)
  }
  const rawProgram = bindScripts({ libraryId: r.library, libraryVersion: versions[r.library], openUI }, [
    ...scripts.values(),
  ])
  if ((rawProgram.scripts?.length ?? 0) > 16) throw Error("每张看板最多使用 16 个计算脚本")
  const existing = edit ? checked(target!.program) : []
  const allowed = [...new Set([...names, ...existing])]
  checked(rawProgram, allowed)
  const program =
    r.library === "dashboard"
      ? normalizeDashboard(rawProgram, edit ? target?.program : undefined, edit ? target?.autoArrange : true)
      : rawProgram
  const bindings = checked(program, allowed)
  if (r.library === "dashboard" && !edit && !cardsOf(program).length) throw Error("看板没有可显示的组件")
  if (!edit && r.queried?.length && !bindings.some((name) => r.queried?.includes(name)))
    throw Error("图表缺少本轮真实数据绑定")
  if (r.queried) {
    const known = new Set([...r.queried, ...existing])
    if (bindings.some((name) => !known.has(name))) throw Error("新增的数据工具需要先查询成功")
  }
  let diff: string | undefined, removed: string[] | undefined
  if (edit) {
    const before = target!.program.openUI
    const lines = (text: string) => split(tokenize(text)).map((s) => text.slice(s.start, s.end).trim())
    const old = lines(before),
      next = lines(program.openUI)
    if (sameProgram(target!.program, program)) throw Error("没有检测到实际修改")
    if (r.library === "dashboard") {
      const remaining = new Set(cardsOf(program).map((c) => c.id))
      removed = cardsOf(target!.program)
        .filter((c) => !remaining.has(c.id))
        .map((c) => c.title)
    }
    diff = [
      ...(program.scripts ?? [])
        .filter((s) => !target!.program.scripts?.some((old) => old.name === s.name && old.code === s.code))
        .map((s) => "更新本地计算 " + s.name),
      ...old.filter((x) => !next.includes(x)).map((x) => "− " + x),
      ...next.filter((x) => !old.includes(x)).map((x) => "+ " + x),
    ].join("\n")
  }
  return { id: uid(), board, title: r.title, program, target: edit ? target : undefined, removed, diff }
}

export function setAutoArrange(board: Board, enabled: boolean): Board {
  if ((board.autoArrange ?? true) === enabled) return board
  return {
    ...board,
    autoArrange: enabled,
    program: enabled ? normalizeDashboard(board.program) : board.program,
  }
}
export function targetChanged(board: Board, target: Target) {
  return (
    target.board !== board.id ||
    !sameProgram(board.program, target.program) ||
    (board.autoArrange ?? true) !== (target.autoArrange ?? true)
  )
}
export function add(board: Board, p: Proposal): Board {
  if (p.board !== board.id) throw Error("请切回生成预览时的看板")
  if (p.target && targetChanged(board, p.target)) throw Error("看板已改变，请重新追问")
  if (p.target || (p.create && p.program.libraryId === "dashboard")) {
    if (p.program.libraryId !== "dashboard") throw Error("整板操作需要 Dashboard 程序")
    return { ...board, program: p.program }
  }
  if (cardsOf(board.program).some((c) => c.id.startsWith(prefixFor(p.id)))) return board
  const program = appendProgram(board.program, p.program, p.title, p.id, board.autoArrange)
  checked(program)
  return { ...board, program }
}
// Only declared OpenUI bindings can leave a live view. Query responses, extra
// renderer state and transient selections never become a second board document.
export type Filters = Record<string, string | number | boolean | string[]>
export function filtersFor(program: Program, state: Record<string, unknown>): Filters {
  const lib = libraries[program.libraryId]
  const declarations =
    defaults.get(program) ??
    createParser(lib.toJSONSchema(), lib.root).parse(program.openUI).stateDeclarations
  const filters: Filters = {}
  for (const [key, original] of Object.entries(declarations ?? {})) {
    if (!key.startsWith("$")) continue
    const value = state[key]
    if (typeof value !== typeof original || JSON.stringify(value) === JSON.stringify(original)) continue
    if (
      typeof value === "boolean" ||
      (typeof value === "number" && Number.isFinite(value)) ||
      (typeof value === "string" && value.length <= 1024) ||
      (Array.isArray(original) &&
        original.every((v) => typeof v === "string") &&
        Array.isArray(value) &&
        value.length <= 256 &&
        value.every((v) => typeof v === "string" && v.length <= 256))
    )
      filters[key] = value
  }
  return filters
}
export function withFilters(program: Program, state: Record<string, unknown>, names: string[]): Program {
  return applyFilters(program, filtersFor(program, state), names)
}
export function applyFilters(program: Program, filters: Filters, names: string[]): Program {
  const patch = Object.entries(filters).map(([key, v]) => key + " = " + JSON.stringify(v))
  if (!patch.length) return program
  const result = { ...program, openUI: mergeStatements(program.openUI, patch.join("\n")) }
  checked(result, names)
  return result
}
export function duplicate(board: Board): Board {
  const suffix = tr("board.copySuffix")
  return { ...board, id: uid(), title: board.title.slice(0, 80 - suffix.length) + suffix }
}
export function initial(): Workspace {
  return {
    version: 5,
    boards: [
      { id: uid(), title: tr("board.defaultMarket"), program: asBoard() },
      { id: uid(), title: tr("board.defaultStocks"), program: asBoard() },
    ],
  }
}
