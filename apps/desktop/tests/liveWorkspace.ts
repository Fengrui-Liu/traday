// Isolated test programs bind actual data tools. The app starts with empty boards.
import { add, initial, propose } from "../src/features/boards/board"
import { asBoard, normalizeDashboard } from "../src/features/boards/layout"
import queries from "./liveQueries.json"

export function liveWorkspace() {
  const workspace = initial()
  const sections = [queries.market, queries.reports].map(({ source }) =>
    source.slice(source.indexOf("\n") + 1),
  )
  workspace.boards[0].program = normalizeDashboard(
    asBoard(["root = Dashboard([marketSection, filings])", ...sections].join("\n")),
  )
  return workspace
}

export function queryProposal(key: keyof typeof queries, board: string) {
  return propose(queries[key], board, [key])
}

export function priceProposal(symbol: string, board: string) {
  return propose(
    {
      title: symbol,
      library: "dashboard",
      source: [
        "root = Dashboard([section])",
        'section = Section("", [row])',
        "row = Row([price], 320)",
        'price = Card("收盘价", [trend], "full", "USD", [period])',
        '$days = "60"',
        'period = ChipFilter($days, [{value:"20",label:"20 日"},{value:"60",label:"60 日"}])',
        'data = Query("price_history", {connection:"yahoo", symbol:' +
          JSON.stringify(symbol) +
          ",days:$days}, {rows:[]})",
        'trend = TimeSeries(data.rows.day, [Series("收盘价", data.rows.close)], "line", "number")',
      ].join("\n"),
    },
    board,
    ["price_history"],
  )
}

// An authored caption is part of a pinned conversation. It must survive
// as-is even though traday no longer adds its own currency or price line.
export const priceChatRequest = {
  title: "股价",
  library: "intelligent-ui",
  source: [
    "root = Col([period, price, Caption(q.quote.currency)])",
    '$range = "60"',
    'period = SegmentedControl($range, ["20","60","120","1y"])',
    'q = Query("price_history", {symbol:"NFLX",days:$range}, {rows:[]})',
    'price = Chart("line", q.rows,"day",["close"])',
  ].join("\n"),
}

export function pricesWorkspace() {
  const workspace = initial()
  const board = workspace.boards[0]
  const market = queryProposal("market", board.id)
  workspace.boards[0] = add({ ...board, program: market.program }, priceProposal("NFLX", board.id))
  const target = workspace.boards[1]
  workspace.boards[1] = add(target, propose(priceChatRequest, target.id, ["price_history"]))
  return workspace
}
