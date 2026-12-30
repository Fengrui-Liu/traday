// All edits operate on the current OpenUI program. This index is derived, never
// persisted. The SDK parses, serializes, merges and collects unused statements.
import {
  jsonToOpenUI,
  mergeStatements,
  parseExpression,
  split,
  tokenize,
  walkAST,
  type ASTNode,
} from "@openuidev/lang-core"
import type { Layout } from "react-grid-layout/core"
import { arrange, columns, gridItem, limits, sameBox, unit, validateBox } from "./grid"
import { chatAliases, libraries, versions, type PanelBox } from "../../openui/guide"
import { bindScripts, scriptKey, type Script } from "../../openui/scripts"
import type { Program } from "../../lib/workspace"

type Call = Extract<ASTNode, { k: "Comp" }>
type Ref = Extract<ASTNode, { k: "Ref" }>
const ref = (n: string): Ref => ({ k: "Ref", n })
const arr = (els: ASTNode[]): ASTNode => ({ k: "Arr", els })
const str = (v: string): ASTNode => ({ k: "Str", v })
const num = (v: number): ASTNode => ({ k: "Num", v })
const call = (name: string, ...args: ASTNode[]): Call => ({ k: "Comp", name, args })
export const asBoard = (openUI = "root = Dashboard([])"): Program => ({
  libraryId: "dashboard",
  libraryVersion: versions.dashboard,
  openUI,
})
const lib = libraries.dashboard
// Official Row and Card width hints are inputs when importing an OpenUI
// dashboard. Every edit and render thereafter uses the independent Panel.
const spans: Record<string, number> = {
  quarter: 6,
  third: 8,
  half: 12,
  "two-thirds": 16,
  "three-quarters": 18,
  full: 24,
}
export type CardInfo = PanelBox & {
  id: string
  title: string
  panel: string
  section: string
  strip: boolean
}
export type Adjustment = { title?: string } & Partial<PanelBox>
type Statements = Map<string, ASTNode>

function statements(source: string) {
  const nodes: Statements = new Map()
  for (const s of split(tokenize(source))) {
    if (nodes.has(s.id)) throw Error("重复的 OpenUI 标识 " + s.id)
    nodes.set(s.id, parseExpression(s.tokens))
  }
  return nodes
}
function component(node: ASTNode | undefined, name?: string): Call {
  if (node?.k !== "Comp" || (name && node.name !== name)) throw Error("请检查看板结构 " + (name ?? ""))
  return node
}
function list(nodes: Statements, c: Call, i = 0) {
  const a = c.args[i]
  const v = a?.k === "Ref" ? nodes.get(a.n) : a
  if (v?.k !== "Arr") throw Error(c.name + " 的布局必须是组件列表")
  return v.els
}
function unique(nodes: Statements, name: string) {
  const stem = name[0].toLowerCase() + name.slice(1)
  let id = stem
  for (let i = 2; nodes.has(id); i++) id = stem + i
  return id
}
// A removed card must disappear from its Section. Catch empty content even
// through a named list or the Col wrapper of a pinned chat view.
function emptyContent(nodes: Statements, value: ASTNode | undefined, seen = new Set<string>()): boolean {
  if (!value || value.k === "Null") return true
  if (value.k === "Ref") {
    if (seen.has(value.n)) return true
    seen.add(value.n)
    return emptyContent(nodes, nodes.get(value.n), seen)
  }
  if (value.k === "Arr") return value.els.every((el) => emptyContent(nodes, el, seen))
  if (value.k === "Comp" && ["Col", "ChatRow", "ChatCard"].includes(value.name))
    return emptyContent(nodes, value.args[0], seen)
  return false
}
// Lift inline layout calls into named statements so read_dashboard, drag
// handles, source inspection and subsequent patches all address the same id.
function graph(source: string) {
  const nodes = statements(source)
  const root = component(nodes.get("root"), "Dashboard")
  const seen = new Set<string>()
  const cards: CardInfo[] = []
  const sections: Ref[] = []
  const filters: ASTNode[] = []
  function named(expr: ASTNode) {
    const id = expr.k === "Ref" ? expr.n : unique(nodes, component(expr).name)
    if (seen.has(id)) throw Error("组件在布局中重复使用 " + id)
    seen.add(id)
    const c = component(expr.k === "Ref" ? nodes.get(id) : expr)
    nodes.set(id, c)
    return { id, c }
  }
  let bottom = 0
  for (const child of list(nodes, root)) {
    const { id: section, c: s } = named(child)
    if (s.name === "FilterBar") {
      filters.push(...list(nodes, s))
      continue
    }
    component(s, "Section")
    const panels: Ref[] = []
    function add(item: ReturnType<typeof named>, box: PanelBox, panel = unique(nodes, item.id + "Panel")) {
      const { id, c } = item
      const strip = c.name === "Kpis"
      let title = (s.args[0]?.k === "Str" && s.args[0].v) || "关键指标"
      if (strip) {
        if (!list(nodes, c).length) return
      } else {
        component(c, "Card")
        const [label, body] = c.args
        if (emptyContent(nodes, body)) throw Error("不能用空内容替代卡片，请从 Section 中移除对应 Panel")
        title = label?.k === "Str" ? label.v : id
        c.args[2] = str("full")
      }
      validateBox(box)
      nodes.set(panel, panelNode(id, box))
      panels.push(ref(panel))
      cards.push({ id, title, panel, section, strip, ...box })
      bottom = Math.max(bottom, box.y + box.h)
    }
    for (const r of list(nodes, s, 1)) {
      const row = named(r)
      const { id, c } = row
      if (c.name === "Panel") {
        const [item, ...coords] = c.args
        if (!item || coords.length !== 4 || coords.some((n) => n.k !== "Num"))
          throw Error("Panel 需要卡片和四个整数坐标与宽高")
        const [x, y, w, h] = coords.map((n) => (n.k === "Num" ? n.v : NaN))
        add(named(item), { x, y, w, h }, id)
      } else if (c.name === "Kpis") {
        add(row, { x: 0, y: bottom, w: columns, h: limits.minH })
      } else {
        const cells = list(nodes, component(c, "Row"))
        const height = c.args[1]
        const h = Math.max(limits.minH, Math.ceil(((height?.k === "Num" ? height.v : 400) + 40) / unit))
        let x = 0,
          y = bottom
        for (const cell of cells) {
          const card = named(cell)
          const hint = component(card.c, "Card").args[2]
          const w = hint?.k === "Str" ? spans[hint.v] : cells.length === 1 ? columns : columns / 2
          if (x + w > columns) {
            x = 0
            y = bottom
          }
          add(card, { x, y, w, h })
          x += w
        }
      }
    }
    s.args[1] = arr(panels)
    if (panels.length) sections.push(ref(section))
  }
  if (cards.length > 64) throw Error("每张看板最多放 64 个组件")
  let bar: Ref | undefined
  if (filters.length && sections.length) {
    const id = Array.from(seen).find((id) => component(nodes.get(id)).name === "FilterBar")!
    nodes.set(id, call("FilterBar", arr(filters)))
    bar = ref(id)
  }
  root.args[0] = arr(bar ? [bar, ...sections] : sections)
  cards.sort((a, b) => a.y - b.y || a.x - b.x)
  return { nodes, root, bar, cards }
}
function panelNode(id: string, { x, y, w, h }: PanelBox) {
  return call("Panel", ref(id), num(x), num(y), num(w), num(h))
}
type Graph = ReturnType<typeof graph>

// The SDK serializer accepts ASTs as values and preserves expressions, state
// references and Query bindings. Never serialize the evaluated renderer tree.
function emit(nodes: Statements) {
  const root = component(nodes.get("root"), "Dashboard")
  const values = Object.fromEntries([...nodes].filter(([id]) => id !== "root"))
  return jsonToOpenUI(
    { type: "element", typeName: "Dashboard", props: { children: root.args[0] }, partial: false },
    lib,
    { stateDeclarations: values },
  )
}
function finish(nodes: Statements, scripts?: Script[]) {
  const output = emit(nodes)
  // mergeStatements strips unused data and visual definitions. The SDK keeps
  // state variables, so also drop defaults belonging only to deleted filters.
  const merged = mergeStatements(output, output.split("\n", 1)[0])
  const used = new Set<string>()
  const parsed = statements(merged)
  for (const v of parsed.values())
    walkAST(v, (n) => {
      if (n.k === "StateRef") used.add(n.n)
    })
  const obsolete = [...parsed.keys()].filter((id) => id.startsWith("$") && !used.has(id))
  return bindScripts(
    asBoard(
      obsolete.length ? mergeStatements(merged, obsolete.map((k) => k + " = null").join("\n")) : merged,
    ),
    scripts,
  )
}
// A single drag can move several panels. Persist the whole resolved layout
// in one edit so the saved program and the final drag preview agree.
function writeLayout(g: Graph, layout: Layout) {
  let changed = false
  const positions = new Map(layout.map((item) => [item.i, item]))
  for (const card of g.cards) {
    const next = positions.get(card.id)
    if (!next) throw Error("看板布局已变化")
    if (sameBox(card, next)) continue
    validateBox(next)
    g.nodes.set(card.panel, panelNode(card.id, next))
    changed = true
  }
  return changed
}
export function applyLayout(program: Program, layout: Layout) {
  const g = graph(program.openUI)
  return writeLayout(g, layout) ? finish(g.nodes, program.scripts) : program
}
export function normalizeDashboard(program: Program, baseline?: Program, autoArrange = true) {
  const g = graph(program.openUI)
  const priority = new Set<string>()
  if (!autoArrange && baseline) {
    const previous = cardsOf(baseline)
    for (const card of g.cards) {
      const before = previous.find((c) => c.id === card.id)
      if (before && !sameBox(before, card)) priority.add(card.id)
    }
  }
  writeLayout(
    g,
    arrange(
      g.cards.map((c) => gridItem(c.id, c)),
      autoArrange,
      priority,
    ),
  )
  return finish(g.nodes, program.scripts)
}
// Moving a panel must not remount the live OpenUI renderer: that tears down
// queries, focus and scroll position. Keep content changes as a reset boundary.
const viewKeys = new WeakMap<Program, string>()
export function contentKey(program: Program) {
  if (program.libraryId !== "dashboard") return program.openUI + scriptKey(program.scripts)
  let key = viewKeys.get(program)
  if (key === undefined) {
    const source = program.openUI
    key =
      split(tokenize(source))
        .map((s) => {
          const node = parseExpression(s.tokens)
          if (node.k === "Comp" && node.name === "Panel" && node.args[0]?.k === "Ref")
            return s.id + " = Panel(" + node.args[0].n + ")"
          return source.slice(s.start, s.end).trim()
        })
        .join("\n") + scriptKey(program.scripts)
    viewKeys.set(program, key)
  }
  return key
}
const cache = new WeakMap<Program, CardInfo[]>()
export function cardsOf(program: Program) {
  let result = cache.get(program)
  if (!result) {
    result = graph(program.openUI).cards
    cache.set(program, result)
  }
  return result
}

function cardIn(g: Graph, id: string) {
  const card = g.cards.find((c) => c.id === id)
  if (!card) throw Error("目标卡片已变化")
  return card
}
export function removeCard(program: Program, id: string, autoArrange = true) {
  const g = graph(program.openUI)
  const card = cardIn(g, id)
  const section = component(g.nodes.get(card.section))
  section.args[1] = arr(list(g.nodes, section, 1).filter((n) => n.k !== "Ref" || n.n !== card.panel))
  return normalizeDashboard({ ...program, openUI: emit(g.nodes) }, undefined, autoArrange)
}

export function adjustCard(program: Program, id: string, change: Adjustment, autoArrange = true) {
  const g = graph(program.openUI)
  const card = cardIn(g, id)
  if (change.title !== undefined)
    component(g.nodes.get(card.strip ? card.section : id)).args[0] = str(change.title)
  const next = { ...card, ...change }
  validateBox(next)
  if (sameBox(card, next)) return change.title === undefined ? program : finish(g.nodes, program.scripts)
  g.nodes.set(card.panel, panelNode(id, next))
  return normalizeDashboard({ ...program, openUI: emit(g.nodes) }, program, autoArrange)
}
function collectStateRefs(nodes: Statements, roots: ASTNode[]) {
  const refs = new Set<string>()
  const visited = new Set<string>()
  function visit(node: ASTNode | undefined) {
    if (!node) return
    walkAST(node, (n) => {
      if (n.k === "StateRef") refs.add(n.n)
      else if (n.k === "Ref" && !visited.has(n.n)) {
        visited.add(n.n)
        visit(nodes.get(n.n))
      }
    })
  }
  for (const r of roots) visit(r)
  return refs
}

export function isolate(program: Program, id: string) {
  const g = graph(program.openUI)
  const c = cardIn(g, id)
  component(g.nodes.get(c.section)).args[1] = arr([ref(c.panel)])
  g.nodes.set(c.panel, panelNode(id, { x: 0, y: 0, w: columns, h: 22 }))
  g.root.args[0] = arr([...(g.bar ? [g.bar] : []), ref(c.section)])
  return finish(g.nodes, program.scripts)
}

export function isolateCards(program: Program, ids: readonly string[]) {
  const idSet = new Set(ids)
  const g = graph(program.openUI)
  const selected = g.cards.filter((c) => idSet.has(c.id))
  if (!selected.length || selected.length === g.cards.length) return program
  const panelsBySection = new Map<string, Ref[]>()
  let y = 0
  for (const card of selected) {
    g.nodes.set(card.panel, panelNode(card.id, { x: 0, y, w: columns, h: card.h }))
    y += card.h
    const bucket = panelsBySection.get(card.section) ?? []
    bucket.push(ref(card.panel))
    panelsBySection.set(card.section, bucket)
  }
  const sections: Ref[] = []
  for (const child of list(g.nodes, g.root)) {
    if (child.k !== "Ref") continue
    const kept = panelsBySection.get(child.n)
    if (!kept?.length) continue
    component(g.nodes.get(child.n), "Section").args[1] = arr(kept)
    sections.push(child)
  }
  let keepBar = false
  if (g.bar) {
    const barVars = collectStateRefs(g.nodes, [g.bar])
    const cardVars = collectStateRefs(
      g.nodes,
      selected.map((c) => ref(c.panel)),
    )
    keepBar = [...barVars].some((v) => cardVars.has(v))
  }
  g.root.args[0] = arr([...(keepBar && g.bar ? [g.bar] : []), ...sections])
  return finish(g.nodes, program.scripts)
}

export type PatchPreview = {
  program: Program
  isolated: boolean
  added: number
  modified: number
}

export function patchPreview(before: Program, after: Program): PatchPreview {
  if (before.libraryId !== "dashboard" || after.libraryId !== "dashboard") {
    return { program: after, isolated: false, added: 0, modified: 0 }
  }
  const beforeCards = cardsOf(before)
  const afterCards = cardsOf(after)
  const beforeIds = new Set(beforeCards.map((c) => c.id))
  const addedIds: string[] = []
  const modifiedIds: string[] = []
  for (const card of afterCards) {
    if (!beforeIds.has(card.id)) {
      addedIds.push(card.id)
    } else if (contentKey(isolate(before, card.id)) !== contentKey(isolate(after, card.id))) {
      modifiedIds.push(card.id)
    }
  }
  const focusIds = [...addedIds, ...modifiedIds]
  if (focusIds.length > 0 && focusIds.length < afterCards.length) {
    return {
      program: isolateCards(after, focusIds),
      isolated: true,
      added: addedIds.length,
      modified: modifiedIds.length,
    }
  }
  return {
    program: after,
    isolated: false,
    added: addedIds.length,
    modified: modifiedIds.length,
  }
}

export const prefixFor = (id: string) => "p" + id.replaceAll("-", "") + "_"
// Import once, at pin time. Each pin gets its own statement and filter names.
// These are actual SDK nodes, so text, field names and query arguments survive.
export function appendProgram(
  previous: Program,
  program: Program,
  title: string,
  pin: string,
  autoArrange = true,
) {
  const g = graph(previous.openUI)
  const chat = program.libraryId === "intelligent-ui"
  const incoming = chat ? statements(program.openUI) : graph(program.openUI).nodes
  const bottom = Math.max(0, ...g.cards.map((c) => c.y + c.h))
  const prefix = prefixFor(pin)
  const scripts = [...(previous.scripts ?? [])]
  const renamed = new Map<string, string>()
  for (const script of program.scripts ?? []) {
    let name = script.name
    let suffix = 0
    while (
      scripts.some(
        (s) => s.name === name && (s.code !== script.code || s.tools.join() !== script.tools.join()),
      )
    )
      name = script.name.slice(0, 54) + "_" + ++suffix
    if (!scripts.some((s) => s.name === name)) scripts.push({ ...script, name })
    renamed.set(script.name, name)
  }
  if (scripts.length > 16) throw Error("每张看板最多使用 16 个计算脚本")
  const rename = (id: string) => (id.startsWith("$") ? "$" + prefix + id.slice(1) : prefix + id)
  for (const [id, node] of incoming) {
    if (node.k === "Comp" && node.name === "Query" && node.args[0]?.k === "Str") {
      const name = renamed.get(node.args[0].v)
      if (name) node.args[0] = str(name)
    }
    if (!chat && node.k === "Comp" && node.name === "Panel" && node.args[2]?.k === "Num")
      node.args[2] = num(node.args[2].v + bottom)
    walkAST(node, (n) => {
      if ((n.k === "Ref" || n.k === "StateRef") && incoming.has(n.n)) n.n = rename(n.n)
      if (chat && n.k === "Comp") n.name = chatAliases.get(n.name) ?? n.name
    })
    if (chat || id !== "root") g.nodes.set(rename(id), node)
  }
  const children = list(g.nodes, g.root)
  if (chat) {
    const card = unique(g.nodes, rename("pinnedCard")),
      panel = unique(g.nodes, rename("pinnedPanel")),
      section = unique(g.nodes, rename("pinnedSection"))
    g.nodes.set(card, call("Card", str(title), arr([ref(rename("root"))]), str("full")))
    g.nodes.set(panel, panelNode(card, { x: 0, y: bottom, w: columns, h: 19 }))
    g.nodes.set(section, call("Section", str(""), arr([ref(panel)])))
    children.push(ref(section))
  } else {
    children.push(...list(incoming, component(incoming.get("root"))))
  }
  return normalizeDashboard(bindScripts(asBoard(emit(g.nodes)), scripts), undefined, autoArrange)
}
