import { describe, expect, test } from "vitest"
import { liveWorkspace, queryProposal, priceProposal } from "./liveWorkspace"
import { duplicate, filtersFor, withFilters, add, checked } from "../src/features/boards/board"
import { asBoard, cardsOf, removeCard, adjustCard } from "../src/features/boards/layout"
import { guide } from "../src/openui/guide"
import { preview } from "../src/features/boards/dashboardPlan"
import { sessionChatStorage } from "../src/features/assistant/ChatStorage"

describe("OpenDashboards 操作与 OpenUI 交互状态", () => {
  test("复用只读看板规则，禁止无来源时造数和未成功调用的新增工具", () => {
    const margins = queryProposal("reports", "a").program
    const withEach = {
      ...margins,
      openUI: margins.openUI.replace("data.rows.quarter", '@Each(data.rows,"r",r.quarter)'),
    }
    expect(checked(withEach, ["reports"])).toEqual(["reports"])
    expect(guide).toContain("With a data tool")
    expect(guide).not.toContain("Without a data tool")
    const doc = liveWorkspace(),
      b = doc.boards[0]
    const r = {
      action: "preview",
      library: "intelligent-ui",
      title: "股价",
      source: 'root = Col([Chart("line", q.rows,"day",["MU"])])\nq = Query("market", {}, {rows: []})',
      queried: [],
    }
    expect(() => preview(r, doc, b.id, names)).toThrow()
    expect(() =>
      preview(
        {
          ...r,
          source: 'root = Col([Text("ok")])\nq = Query("market", {}, {rows: []}, 60)',
          queried: ["market"],
        },
        doc,
        b.id,
        names,
      ),
    ).toThrow()
    expect(() => checked({ ...b.program, openUI: "root = Col([Text(@Random(1, 100))])" }, names)).toThrow()
  })
  test("将有效的卡片根组件放入官方 Col，保留其余查询语句并校验", () => {
    const doc = liveWorkspace(),
      b = doc.boards[0]
    const source =
      'root = Card([period, trend])\n$days = "60"\nperiod = SegmentedControl($days, ["20","60"])\ndata = Query("price_history", {symbol:"NFLX",days:$days}, {rows:[]})\ntrend = Chart("line",data.rows,"day",["close"])'
    const r = preview(
      { action: "preview", library: "intelligent-ui", source, title: "走势", queried: ["price_history"] },
      doc,
      b.id,
      names,
    )
    if (!("p" in r)) throw Error()
    expect(r.p.program.openUI).toContain("Col([Card([period, trend])])")
    expect(checked(r.p.program, names)).toEqual(["price_history"])
    const other = doc.boards[1]
    const saved = add(other, { ...r.p, board: other.id, create: { title: "走势", description: "" } })
    expect(saved.program.libraryId).toBe("dashboard")
    expect(cardsOf(saved.program).map((c) => c.title)).toEqual(["走势"])
    expect(checked(saved.program, names)).toEqual(["price_history"])
  })
  const names = ["market", "reports", "price_history"]
  test("只把实际声明的绑定写回 OpenUI，拒绝注入链接和替换行集", () => {
    const p = priceProposal("NFLX", "b").program
    const updated = withFilters(p, { $days: "20", rows: [{}], $token: "ignored" }, names)
    expect(updated.openUI).toContain('$days = "20"')
    expect(updated.openUI).not.toContain("ignored")
    expect(checked(updated, names)).toEqual(["price_history"])
    expect(withFilters(updated, { $days: { value: "60" } }, names)).toBe(updated)
    expect(() => withFilters(p, { $days: "https://example.org" }, names)).toThrow()
    expect(withFilters(p, { $days: "60" }, names)).toBe(p)
  })
  test("官方 MultiSelectFilter 和单值筛选可以一起更新，追问只携带已更改的绑定", () => {
    const source = queryProposal("market", "b").program
    const p = {
      ...source,
      openUI:
        source.openUI
          .replace("[period])", "[period, symbols])")
          .replace("days: $days", "days: $days, symbols:$tickers") +
        '\n$tickers = ["MU","NVDA","AMD","SPY"]\nsymbols = MultiSelectFilter($tickers,[{label:"MU",value:"MU"},{label:"NVDA",value:"NVDA"},{label:"AMD",value:"AMD"},{label:"SPY",value:"SPY"}],"标的")',
    }
    const state = { $days: "60", $tickers: ["NVDA", "SPY"] }
    expect(filtersFor(p, { ...state, $unknown: "secret", rows: [{ data: "ignored" }] })).toEqual(state)
    const next = withFilters(p, state, names)
    expect(checked(next, names)).toEqual(["market"])
    expect(next.openUI).toContain('$tickers = ["NVDA","SPY"]')
    expect(next.openUI).toContain('$days = "60"')
    expect(withFilters(next, state, names)).toBe(next)
    expect(withFilters(p, { $tickers: [{ value: "NVDA" }] }, names)).toBe(p)
    expect(withFilters(p, { $tickers: [] }, names).openUI).toContain("$tickers = []")
    expect(() => withFilters(p, { $tickers: ["https://example.org"] }, names)).toThrow()
  })
  test("会话工作区只索引已检查的图表，按线程移除，新的权限范围没有旧图表", async () => {
    const { storage, save, selections } = sessionChatStorage()
    const t = storage.thread!
    const first = { id: "u", role: "user" as const, content: "对比行情" }
    const thread = await t.createThread!(first)
    const p = queryProposal("market", "b")
    const tool = (id: string, content: unknown) => ({
      role: "tool" as const,
      id,
      toolCallId: id,
      content: JSON.stringify(content),
    })
    save(thread.id, [
      first,
      tool("r-1-preview", { p }),
      tool("r-2-preview", { remove: { id: "b" } }),
      tool("r-tool-1", { p }),
    ])
    selections.set(p.id, { $days: "60" })
    const browser = storage.artifact!
    const { artifacts } = await browser.list({ name: "SPY" })
    expect(artifacts).toEqual([expect.objectContaining({ id: p.id, title: p.title, threadId: thread.id })])
    expect(artifacts[0]).not.toHaveProperty("content")
    expect((await browser.get(p.id)).content).toEqual({ p })
    expect((await sessionChatStorage().storage.artifact!.list()).artifacts).toEqual([])
    await t.deleteThread!(thread.id)
    expect((await browser.list()).artifacts).toEqual([])
    expect(selections.has(p.id)).toBe(false)
    await expect(browser.get(p.id)).rejects.toThrow()
  })
  test("副本按看板 ID 隔离，内部语句和绑定不变", () => {
    const base = liveWorkspace().boards[0]
    const copy = duplicate(base)
    expect(copy.id).not.toEqual(base.id)
    expect(copy.program).toEqual(base.program)
    expect(guide).toContain("To remove a component")
    expect(guide).toContain("Patch size guide")
  })
  test("生成新看板不会改动当前看板，应用时仍保留共享查询", () => {
    const doc = liveWorkspace(),
      b = doc.boards[0],
      p = queryProposal("reports", b.id).program
    const r = preview(
      {
        plan: { op: "create", title: "季度比较", description: "按披露日期" },
        action: "preview",
        library: "dashboard",
        title: "毛利",
        source: p.openUI,
        queried: ["reports"],
      },
      doc,
      b.id,
      names,
    )
    if (!("p" in r)) throw Error()
    expect(r.p.board).not.toEqual(b.id)
    expect(add({ id: r.p.board, title: "目标", program: asBoard() }, r.p).program).toEqual(p)
    expect(doc.boards).toHaveLength(2)
  })
  test("AI 删除卡片遵循目标看板的自动排列，切换后拒绝过期预览", () => {
    const doc = liveWorkspace()
    const [b, other] = doc.boards
    const patch = {
      action: "patch",
      library: "dashboard",
      title: "移除第一张卡",
      source: "root = Dashboard([filings])",
      queried: [],
      plan: { op: "edit", dashboard: b.id },
    }
    const free = { ...b, autoArrange: false }
    const compact = preview(patch, doc, other.id, names)
    const manual = preview(patch, { ...doc, boards: [free, other] }, other.id, names)
    if (!("p" in compact) || !("p" in manual)) throw Error()
    expect(cardsOf(compact.p.program)[0].y).toBe(0)
    expect(cardsOf(manual.p.program)[0].y).toBe(15)
    expect(add(free, manual.p).program).toEqual(removeCard(b.program, "marketCard", false))
    expect(() => add(free, compact.p)).toThrow()
    expect(() => add(b, manual.p)).toThrow()
  })
  test("使用创建本轮时的目标，拒绝错误组件、过期修改和删除最后一张看板", () => {
    const doc = liveWorkspace(),
      [b, other] = doc.boards
    const patch = {
      action: "patch",
      library: "dashboard",
      title: "移除半导体股与 SPY",
      source: "root = Dashboard([filings])",
      queried: [],
    }
    const plan = { op: "edit", dashboard: b.id }
    const result = preview({ ...patch, plan }, doc, other.id, names)
    if (!("p" in result)) throw Error()
    expect(result.p.board).toBe(b.id)
    expect(result.p.removed).toEqual(["半导体股与 SPY"])
    expect(result.p.program).toEqual(removeCard(b.program, "marketCard"))
    expect(checked(result.p.program, names)).toEqual(["reports"])
    expect(() => add(other, result.p)).toThrow()
    expect(() => add(add(b, result.p), result.p)).toThrow()
    expect(() => add({ ...b, program: adjustCard(b.program, "marginCard", { w: 12 }) }, result.p)).toThrow()
    expect(() =>
      preview({ ...patch, plan: { op: "edit", dashboard: "missing" } }, doc, b.id, names),
    ).toThrow()
    expect(() => preview(patch, doc, b.id, names)).toThrow()
    for (const source of [
      'marketCard = Card("空卡", [])',
      'marketCard = Card("空卡", content)\ncontent = []',
      'marketCard = Card("空卡", [view])\nview = Col([])',
    ]) {
      expect(() => preview({ ...patch, plan, source }, doc, b.id, names)).toThrow()
    }
    expect(() =>
      preview({ ...patch, plan, source: "root = Dashboard([marketSection,filings])" }, doc, b.id, names),
    ).toThrow()
    expect(cardsOf(b.program)).toHaveLength(2)
    const del = { action: "delete", plan: { op: "delete", dashboard: b.id, title: b.title } }
    expect(preview(del, doc, other.id, names)).toHaveProperty("remove.snapshot", JSON.stringify(b))
    expect(() => preview(del, { version: 5, boards: [b] }, b.id, names)).toThrow()
  })
  test("会话切换可以恢复，授权范围切换后隔离，删除不再返回", async () => {
    const { storage, save } = sessionChatStorage()
    const t = storage.thread!
    const first = { id: "u", role: "user" as const, content: "查询 NFLX" }
    const thread = await t.createThread!(first)
    save(thread.id, [first, { id: "a", role: "assistant", content: "回答" }])
    expect(await t.getMessages!(thread.id)).toHaveLength(2)
    expect(await sessionChatStorage().storage.thread!.getMessages!(thread.id)).toHaveLength(0)
    await t.deleteThread!(thread.id)
    expect(await t.getMessages!(thread.id)).toHaveLength(0)
  })
})
