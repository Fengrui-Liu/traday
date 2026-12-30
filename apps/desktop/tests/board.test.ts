import { describe, expect, test } from "vitest"
import { liveWorkspace, queryProposal, priceProposal, priceChatRequest } from "./liveWorkspace"
import { readFileSync, readdirSync, existsSync } from "node:fs"
import { add, checked, initial, propose, setAutoArrange, type Target } from "../src/features/boards/board"
import {
  adjustCard,
  applyLayout,
  cardsOf,
  contentKey,
  isolate,
  isolateCards,
  normalizeDashboard,
  patchPreview,
  removeCard,
  asBoard,
} from "../src/features/boards/layout"
import { verticalCompactor } from "react-grid-layout/core"
import { columns, gridItem, place } from "../src/features/boards/grid"
const tools = ["market", "reports"]
describe("OpenUI editor", () => {
  test("fresh dashboards contain no preset cards or data queries", () => {
    const workspace = initial()
    expect(workspace.boards.length).toBeGreaterThan(0)
    for (const board of workspace.boards) {
      expect(cardsOf(board.program)).toEqual([])
      expect(checked(board.program, [])).toEqual([])
      expect(board.autoArrange).not.toBe(false)
    }
  })
  test("one native Dashboard with real per-card queries", () => {
    const b = liveWorkspace().boards[0]
    expect(Object.keys(b)).toEqual(["id", "title", "program"])
    expect(cardsOf(b.program).map((x) => x.title)).toEqual(["半导体股与 SPY", "半导体毛利率"])
    expect(checked(b.program, tools)).toEqual(tools)
    expect(checked(isolate(b.program, "marketCard"), tools)).toEqual(["market"])
    expect(checked(isolate(b.program, "marginCard"), tools)).toEqual(["reports"])
    expect(normalizeDashboard(b.program)).toEqual(b.program)
  })
  test("a public quote keeps its symbol and price binding when pinned, without embedding the downloaded data", () => {
    const board = initial().boards[1]
    expect(() => propose(priceChatRequest, board.id, tools)).toThrow()
    const proposal = propose(priceChatRequest, board.id, [...tools, "price_history"])
    const saved = add(board, proposal)
    expect(cardsOf(saved.program)).toHaveLength(1)
    expect(saved.program.openUI).toContain('Query("price_history"')
    expect(saved.program.openUI).toContain("NFLX")
    expect(checked(saved.program, ["price_history"])).toEqual(["price_history"])
    expect(add(saved, proposal)).toBe(saved)
  })
  test("with auto arrange off, single cards can shrink in both axes, move to free space and stay there", () => {
    const original = liveWorkspace().boards[0].program
    const source = removeCard(original, "marginCard")
    const sized = adjustCard(source, "marketCard", { x: 5, y: 7, w: 11, h: 10, title: "走势" }, false)
    expect(cardsOf(sized)[0]).toMatchObject({ x: 5, y: 7, w: 11, h: 10, title: "走势" })
    expect(checked(sized, tools)).toEqual(["market"])
    expect(normalizeDashboard(asBoard(sized.openUI), undefined, false)).toEqual(sized)
    expect(removeCard(sized, "marketCard")).toEqual(asBoard())
    expect(cardsOf(isolate(sized, "marketCard"))[0]).toMatchObject({ x: 0, y: 0, w: 24 })
  })
  test("default arrangement closes gaps above a card without changing its size", () => {
    const b = liveWorkspace().boards[0]
    const [, second] = cardsOf(b.program)
    const smaller = adjustCard(b.program, "marketCard", { h: 12 })
    expect(cardsOf(smaller)[1]).toEqual({ ...second, y: 12 })
    const larger = adjustCard(smaller, "marketCard", { h: 19 })
    expect(cardsOf(larger)[1]).toEqual({ ...second, y: 19 })
    expect(cardsOf(removeCard(larger, "marketCard"))).toEqual([{ ...second, y: 0 }])
    expect(cardsOf(b.program)[1].y).toBe(15)
  })
  test("re-enabling uses React Grid Layout vertical compaction and persists the entire result", () => {
    const b = liveWorkspace().boards[0]
    const off = setAutoArrange(b, false)
    expect(off.program).toBe(b.program)
    const left = adjustCard(off.program, "marketCard", { w: 10, h: 12 }, off.autoArrange)
    const free = adjustCard(left, "marginCard", { x: 12, y: 22, w: 12, h: 11 }, off.autoArrange)
    const before = cardsOf(free)
    const items = before.map((c) => gridItem(c.id, c))
    const compact = verticalCompactor.compact(items, columns)
    const on = setAutoArrange({ ...off, program: free }, true)
    expect(on.autoArrange).toBe(true)
    expect(on.program).toEqual(applyLayout(free, compact))
    expect(cardsOf(on.program)).toEqual(before.map((c) => ({ ...c, y: 0 })))
    expect(cardsOf(free)[1].y).toBe(22)
    expect(contentKey(on.program)).toEqual(contentKey(free))
    expect(checked(on.program, tools)).toEqual(tools)
    expect(setAutoArrange(on, true)).toBe(on)
    expect(applyLayout(on.program, compact)).toBe(on.program)
  })
  test("dragging one panel past another writes all final coordinates in one edit", () => {
    const { program } = liveWorkspace().boards[0]
    const [a, b] = cardsOf(program)
    const swapped = applyLayout(program, [gridItem(a.id, { ...a, y: 15 }), gridItem(b.id, { ...b, y: 0 })])
    expect(cardsOf(swapped)).toEqual([
      { ...b, y: 0 },
      { ...a, y: 15 },
    ])
    expect(normalizeDashboard(swapped)).toEqual(swapped)
  })
  test("adjacent cards keep independent width and height even across sections", () => {
    const original = liveWorkspace().boards[0].program
    const left = adjustCard(original, "marketCard", { w: 10, h: 12 })
    expect(cardsOf(left)[1]).toEqual({ ...cardsOf(original)[1], y: 12 })
    const pair = adjustCard(left, "marginCard", { x: 12, y: 0, w: 12, h: 19 })
    expect(cardsOf(pair)[0]).toEqual(cardsOf(left)[0])
    const next = adjustCard(pair, "marketCard", { w: 11, h: 30 })
    expect(cardsOf(next)[1]).toEqual(cardsOf(pair)[1])
    expect(cardsOf(removeCard(next, "marketCard"))[0]).toEqual(cardsOf(pair)[1])
    expect(checked(next, tools)).toEqual(tools)
    expect(next.openUI).toContain('$days = "20"')
  })
  test("with auto arrange off, collision moves only affected cards and the preview matches manual and AI commits", () => {
    const b = liveWorkspace().boards[0]
    const left = adjustCard(b.program, "marketCard", { w: 12 })
    const pair = adjustCard(left, "marginCard", { x: 12, y: 0, w: 12, h: 11 })
    const cards = cardsOf(pair)
    const next = adjustCard(pair, "marginCard", { x: 9, y: 0, w: 15, h: 13 }, false)
    const patch = propose(
      {
        action: "patch",
        library: "dashboard",
        title: "调大",
        source: cards[1].panel + " = Panel(marginCard,9,0,15,13)",
      },
      b.id,
      tools,
      { board: b.id, program: pair, autoArrange: false },
    )
    expect(patch.program).toEqual(next)
    const moved = cardsOf(next)
    expect(moved[1]).toEqual({ ...cards[0], y: 13 })
    const preview = place(
      cards.map((c) => gridItem(c.id, c)),
      gridItem("marginCard", moved[0]),
      false,
    )
    expect(preview).toEqual(moved.map((c) => gridItem(c.id, c)))
    expect(normalizeDashboard(next, undefined, false)).toEqual(next)
  })
  test("reversing a drag leaves no accumulated displacement or compaction", () => {
    const a = gridItem("a", { x: 0, y: 0, w: 8, h: 10 })
    const b = gridItem("b", { x: 0, y: 10, w: 8, h: 11 })
    const c = gridItem("c", { x: 0, y: 21, w: 8, h: 10 })
    const d = gridItem("d", { x: 14, y: 16, w: 9, h: 10 })
    const original = [a, b, c, d]
    const preview = place(original, { ...a, h: 17 }, false)
    expect(preview).toEqual([{ ...a, h: 17 }, { ...b, y: 17 }, d, { ...c, y: 28 }])
    expect(place(original, a, false)).toEqual([a, b, d, c])
    expect(place(original, { ...a, h: 8 }, false)).toEqual([{ ...a, h: 8 }, b, d, c])
  })
  test("rejects invalid grid dimensions before they can reach the renderer", () => {
    const b = liveWorkspace().boards[0]
    for (const value of [
      { x: 1 },
      { x: -1 },
      { w: 5 },
      { w: 24.5 },
      { y: -2 },
      { h: 7 },
      { h: 97 },
      { w: NaN },
    ])
      expect(() => adjustCard(b.program, "marketCard", value)).toThrow()
    expect(() =>
      normalizeDashboard(
        asBoard(b.program.openUI.replace(/Panel\(marketCard,[^)]+\)/, "Panel(marketCard,0,0,28,10)")),
      ),
    ).toThrow()
  })
  test("moving a panel keeps the OpenUI renderer mounted, editing content resets it", () => {
    const board = liveWorkspace().boards[0].program
    const moved = adjustCard(board, "marketCard", { x: 2, w: 19, h: 18 })
    expect(contentKey(moved)).toEqual(contentKey(board))
    expect(contentKey(adjustCard(moved, "marketCard", { title: "市场" }))).not.toEqual(contentKey(moved))
    expect(contentKey(removeCard(moved, "marketCard"))).not.toEqual(contentKey(moved))
  })
  test("new pins start below the last panel and preserve a deliberate gap", () => {
    const b = liveWorkspace().boards[0]
    const manual = {
      ...b,
      autoArrange: false,
      program: adjustCard(b.program, "marginCard", { y: 32, h: 13, w: 8 }, false),
    }
    const next = add(manual, priceProposal("NFLX", b.id))
    expect(cardsOf(next.program).slice(0, 2)).toEqual(cardsOf(manual.program))
    expect(cardsOf(next.program)[2]).toMatchObject({ y: 45, x: 0, w: 24 })
  })
  test("pinning creates independent statements, with filter defaults", () => {
    const b = liveWorkspace().boards[0]
    const first = add(b, priceProposal("NFLX", b.id))
    const second = add(first, priceProposal("AMD", b.id))
    expect(cardsOf(second.program)).toHaveLength(4)
    expect(second.program.openUI.match(/\$\w+ = "60"/g)).toHaveLength(2)
    expect(second.program.openUI).toContain('$days = "20"')
    expect(second.program.openUI.match(/Dashboard\(/g) ?? []).toHaveLength(1)
    expect(checked(second.program, tools.concat("price_history")).sort()).toEqual([
      "market",
      "price_history",
      "reports",
    ])
  })
  test("inline siblings with shared queries retain only live dependencies", () => {
    const b = liveWorkspace().boards[0]
    const p = normalizeDashboard(
      asBoard(
        b.program.openUI.replace(
          /marketCardPanel = Panel\(marketCard,[^)]+\)/,
          'marketCardPanel = Row([marketCard, Card("比较", [trend], "half")], 320)',
        ),
      ),
    )
    const other = cardsOf(p)[1]
    expect(other.title).toBe("比较")
    const removed = removeCard(p, "marketCard")
    expect(removed.openUI).toContain('Query("market"')
    expect(removed.openUI).toContain('$days = "20"')
    const final = removeCard(removed, other.id)
    expect(final.openUI).not.toContain("$days")
    expect(checked(final, tools)).toEqual(["reports"])
  })
  test("chat and dashboard components retain distinct definitions on pin", () => {
    const b = initial().boards[1]
    const p = propose(
      { title: "联动", library: "intelligent-ui", source: 'root = Col([Card([Row([Text("Card")])])])' },
      b.id,
      [],
    )
    const pinned = add(b, p)
    expect(pinned.program.openUI).toContain('ChatCard([ChatRow([Text("Card")])])')
    expect(checked(pinned.program, [])).toEqual([])
  })
  test("rejects embedded query rows and an unbound replacement after fetching actual data", () => {
    const p = queryProposal("market", "board")
    const proposal = { title: p.title, library: p.program.libraryId, source: p.program.openUI }
    expect(() =>
      propose(
        { ...proposal, source: proposal.source.replace("{rows: []}", '{rows: [{date:"a", MU:1}]}') },
        "board",
        tools,
      ),
    ).toThrow("查询默认值")
    expect(() => propose({ ...proposal, queried: ["reports"] }, "board", tools)).toThrow("真实数据绑定")
    expect(() => propose({ ...proposal, queried: ["market"] }, "board", tools)).not.toThrow()
  })
  test("web research keeps inert source names in Text without changing data bindings", () => {
    const source = [
      'root = Col([Text("[报告](https://issuer.example/report?a=1)"), note, Text(q.name)])',
      'note = Text("[" + q.name + "](" + refs[q.id] + ")")',
      'refs = {filing:"https://filings.example/path"}',
      'q = Query("market",{connection:"daily"},{name:"",id:""})',
    ].join("\n")
    const input = { title: "主题", library: "intelligent-ui", source, queried: ["market"] }
    const p = propose(input, "1", tools)
    expect(p.program.openUI).toContain("报告（issuer.example）")
    expect(p.program.openUI).toContain("filings.example")
    expect(p.program.openUI).not.toContain("https:")
    expect(p.program.openUI).toContain('q = Query("market",{connection:"daily"},{name:"",id:""})')
    expect(checked(p.program, tools)).toEqual(["market"])
    expect(() => checked({ ...p.program, openUI: source }, tools)).toThrow("不允许外部链接")
    for (const replacement of ["refs.filing", '"[x](https://evil.test)"']) {
      const unsafe = source.replace('connection:"daily"', "connection:" + replacement)
      expect(() => propose({ ...input, source: unsafe }, "1", tools)).toThrow("不允许外部链接")
    }
  })
  test("reject unsafe, missing, incorrect library or denied tools", () => {
    for (const source of [
      'root = Col([Link("x","https://evil.test")])',
      "root = Dashboard([])",
      "root = Col([missing])",
      'root = Col([HtmlView("x")])',
      'root = Col([Text(q.x)])\nq = Mutation("watch", {}, {})',
      'root = Col([Text(q.a)])\nq = Query("watch",{days:"5"},{rows:[]})',
    ]) {
      expect(() => propose({ source, title: "test", library: "intelligent-ui" }, "1", tools)).toThrow()
    }
    const p = propose(
      {
        title: "临时",
        library: "intelligent-ui",
        source: 'root = Col([Text(q.name)])\nq = Query("unknown_757", {}, {name:""})',
      },
      "1",
      ["unknown_757"],
    )
    expect(checked(p.program, ["unknown_757"])).toEqual(["unknown_757"])
  })
  test("patchPreview isolates only added or modified cards while keeping layout-only edits full-board", () => {
    const b = liveWorkspace().boards[0]
    const withNew = add(b, priceProposal("NFLX", b.id))
    const addedView = patchPreview(b.program, withNew.program)
    expect(addedView.isolated).toBe(true)
    expect(addedView.added).toBe(1)
    expect(addedView.modified).toBe(0)
    expect(cardsOf(addedView.program)).toHaveLength(1)
    expect(cardsOf(addedView.program)[0].id).toBe(cardsOf(withNew.program)[2].id)
    expect(cardsOf(addedView.program)[0].title).toBe(cardsOf(withNew.program)[2].title)
    expect(checked(addedView.program, [...tools, "price_history"])).toEqual(["price_history"])

    const editedTitle = adjustCard(b.program, "marginCard", { title: "更新后毛利率" })
    const editedView = patchPreview(b.program, editedTitle)
    expect(editedView.isolated).toBe(true)
    expect(editedView.added).toBe(0)
    expect(editedView.modified).toBe(1)
    expect(cardsOf(editedView.program).map((c) => c.id)).toEqual(["marginCard"])
    expect(checked(editedView.program, tools)).toEqual(["reports"])

    const resizedOnly = adjustCard(b.program, "marketCard", { h: 19 })
    const layoutView = patchPreview(b.program, resizedOnly)
    expect(layoutView.isolated).toBe(false)
    expect(layoutView.added).toBe(0)
    expect(layoutView.modified).toBe(0)
    expect(cardsOf(layoutView.program)).toHaveLength(2)

    const removed = removeCard(b.program, "marginCard")
    const removedView = patchPreview(b.program, removed)
    expect(removedView.isolated).toBe(false)
    expect(cardsOf(removedView.program).map((c) => c.id)).toEqual(["marketCard"])

    const subset = isolateCards(withNew.program, ["marginCard", cardsOf(withNew.program)[2].id])
    expect(cardsOf(subset)).toHaveLength(2)
    expect(cardsOf(subset)[0]).toMatchObject({ x: 0, y: 0, w: 24 })
    expect(cardsOf(subset)[1]).toMatchObject({ x: 0, y: cardsOf(subset)[0].h, w: 24 })
    expect(checked(subset, [...tools, "price_history"]).sort()).toEqual(["price_history", "reports"])
  })
})
if (process.env.RESULTS && existsSync(".test-output")) {
  for (const provider of ["codex", "antigravity"]) {
    const available = [...tools, "watch", "price_history"]
    const files = readdirSync(".test-output").filter(
      (f) => f.startsWith(provider + "-") && f.endsWith(".json"),
    )
    const read = (file: string) => JSON.parse(readFileSync(".test-output/" + file, "utf-8")).response.Ok
    for (const file of files)
      test(file, () => {
        const b = initial().boards[1]
        let target: Target | undefined
        if (file.includes("00-edit"))
          target = {
            board: b.id,
            program: propose(read(provider + "-00-watch.json"), b.id, available).program,
          }
        const p = propose(read(file), b.id, available, target)
        const names = checked(p.program, available)
        if (file.includes("00-")) {
          // Older offline recordings use the local demo. Current online runs bind market.
          expect([["watch"], ["market"]]).toContainEqual(names)
          if (target) expect(names).toEqual(checked(target.program, available))
        } else expect(names).toEqual(file.includes("06-") ? ["reports"] : [])
        expect(cardsOf(add(b, { ...p, target: undefined }).program).length).toBeGreaterThan(0)
      })
  }
}
