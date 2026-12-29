import { expect, test, vi } from "vitest"
import { add, checked, initial, propose, targetChanged, withFilters } from "../src/features/boards/board"
import { createDashboardInterpreter } from "../src/openui/dataTools"
import {
  adjustCard,
  cardsOf,
  contentKey,
  isolate,
  normalizeDashboard,
  removeCard,
} from "../src/features/boards/layout"
import { scriptCatalog } from "../src/openui/scripts"
import { priceChatRequest } from "./liveWorkspace"

const script = {
  name: "calc_prices",
  code: 'return tool("price_history",args)',
  tools: ["price_history"],
}
const trial = {
  ...priceChatRequest,
  scripts: [script],
  queried: [script.name],
  source: priceChatRequest.source.replace('"price_history"', '"calc_prices"'),
}
const names = ["price_history"]
function pinned() {
  const board = initial().boards[0]
  return add(board, propose(trial, board.id, names))
}
test("只接收成功试跑的计算，不接受无脚本、未授权数据或模型自填的计算名", () => {
  expect(() => propose({ ...trial, scripts: [] }, "x", names)).toThrow()
  expect(() => propose({ ...trial, queried: [] }, "x", names)).toThrow()
  expect(() => propose(trial, "x", [])).toThrow()
  const direct = priceChatRequest.source.replace("q.rows,", '@Each(@Each(q.rows,"x",x),"r",r),')
  const named = priceChatRequest.source.replace("q.rows,", '@Each(xs,"r",r),') + '\nxs = @Each(q.rows,"x",x)'
  for (const source of [direct, named])
    expect(() => propose({ ...priceChatRequest, source }, "b", names)).toThrow(/本地计算/)
})
test("同名脚本分离，固定、布局、筛选、隔离和移除均保留正确绑定", () => {
  const first = pinned()
  const other = { ...script, code: "const d=tool('price_history',args);return {rows:d.rows}" }
  const b = add(first, propose({ ...trial, scripts: [other] }, first.id, names))
  const p = normalizeDashboard(b.program)
  const [a, c] = cardsOf(p)
  expect(p.scripts?.map((s) => s.name)).toEqual(["calc_prices", "calc_prices_1"])
  expect(checked(p, names)).toEqual(["calc_prices", "calc_prices_1"])
  expect(isolate(p, a.id).scripts).toEqual([script])
  expect(isolate(p, c.id).scripts?.[0].code).toBe(other.code)
  expect(removeCard(p, c.id).scripts).toEqual([script])
  expect(removeCard(first.program, a.id).scripts).toBeUndefined()
  const adjusted = adjustCard(p, a.id, { h: 20 })
  expect(contentKey(adjusted)).toEqual(contentKey(p))
  const period = adjusted.openUI.match(/(\$\w+range) = /)![1]
  const filtered = withFilters(adjusted, { [period]: "20" }, names)
  expect(filtered.openUI).toContain(period + ' = "20"')
  expect(filtered.scripts).toEqual(p.scripts)
})
test("AI 仅更新脚本也能预览、检测冲突和重建渲染器", () => {
  const b = pinned()
  const target = { board: b.id, program: b.program }
  const reloaded = {
    ...b,
    program: { ...b.program, scripts: [{ code: script.code, name: script.name, tools: script.tools }] },
  }
  expect(targetChanged(reloaded, target)).toBe(false)
  expect(contentKey(reloaded.program)).toBe(contentKey(b.program))
  const updated = { ...script, code: 'const {rows}=tool("price_history",args); return {rows}' }
  const p = propose(
    {
      ...trial,
      library: "dashboard",
      action: "patch",
      scripts: [updated],
      source: b.program.openUI.split("\n")[0],
    },
    b.id,
    names,
    target,
  )
  expect(p.program.openUI).toBe(b.program.openUI)
  expect(p.diff).toContain(script.name)
  expect(contentKey(p.program)).not.toBe(contentKey(b.program))
  expect(targetChanged(add(b, p), target)).toBe(true)
})
test("计算只注册给所属看板，通过官方解释器传递参数和取消信号，停用来源后不可用", async () => {
  const base = {
    epoch: 7,
    online: true,
    available: [],
    connections: [],
    tools: [
      {
        name: "price_history",
        connection: "yahoo",
        description: "",
        external: true,
        parameters: {},
        callers: ["agent", "dashboard"] as const,
      },
    ],
  }
  const run = vi.fn().mockResolvedValue({ rows: [] })
  const catalog = scriptCatalog(base, [script])
  expect(catalog.tools.at(-1)?.external).toBe(true)
  expect(base.tools.length).toBe(1)
  const args = { symbol: "NFLX", days: 60 }
  const execute = createDashboardInterpreter(catalog, "dashboard", run)
  await execute(script.name, args, "")
  expect(run).toHaveBeenCalledWith(
    { name: script.name, arguments: args },
    "",
    7,
    script,
    expect.any(AbortSignal),
  )
  expect(scriptCatalog({ ...base, tools: [] }, [script]).tools).toHaveLength(0)
})
