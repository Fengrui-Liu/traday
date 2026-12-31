import type { Stance, JournalEntry, JournalHolding, JournalTicker, JournalDay, JournalBundle } from "./types"
import { todayIso, hasPendingReview, stanceOrder, stanceLabel } from "./format"
export type MatrixFilters = {
  query: string
  fromDate: string
  toDate: string
  sort: "stance" | "symbol" | "recent"
  onlyReview: boolean
  onlyHeld?: boolean
}

export type MatrixColumn = {
  symbol: string
  ticker: JournalTicker
  holding?: JournalHolding
  latest?: JournalEntry
  stance: Stance
  hasReview: boolean
}

export type MatrixModel = {
  columns: MatrixColumn[]
  dates: string[]
  cells: Map<string, JournalEntry>
  daysByDate: Map<string, JournalDay>
  totalDates: number
  totalSymbols: number
  dueCount: number
  heldCount: number
  hasSyncedPortfolio: boolean
}

export const cellKey = (symbol: string, sessionDate: string) => `${symbol}::${sessionDate}`

export function buildMatrixModel(
  bundle: JournalBundle,
  filters: MatrixFilters,
  today = todayIso(),
): MatrixModel {
  const q = filters.query.trim().toLowerCase()
  const holdingsList = bundle.holdings ?? []
  const holdingMap = new Map<string, JournalHolding>(holdingsList.map((h) => [h.symbol, h]))
  const tickerMap = new Map<string, JournalTicker>()
  for (const t of bundle.tickers) {
    tickerMap.set(t.symbol, t)
  }

  const entriesBySymbol = new Map<string, JournalEntry[]>()
  const allDatesSet = new Set<string>()
  for (const entry of bundle.entries) {
    allDatesSet.add(entry.sessionDate)
    const list = entriesBySymbol.get(entry.symbol) ?? []
    list.push(entry)
    entriesBySymbol.set(entry.symbol, list)
    if (!tickerMap.has(entry.symbol)) {
      tickerMap.set(entry.symbol, {
        symbol: entry.symbol,
        companyName: entry.companyName,
        pe: null,
        forwardPe: null,
        weightPct: null,
        nextCatalyst: "",
        updatedAt: entry.updatedAt,
      })
    }
  }
  for (const day of bundle.days) {
    allDatesSet.add(day.sessionDate)
  }

  const daysByDate = new Map<string, JournalDay>()
  for (const d of bundle.days) daysByDate.set(d.sessionDate, d)

  const latestBySymbol = new Map<string, JournalEntry>()
  let dueCount = 0
  for (const [sym, list] of entriesBySymbol) {
    list.sort((a, b) => b.sessionDate.localeCompare(a.sessionDate))
    const latest = list[0]
    if (latest) {
      latestBySymbol.set(sym, latest)
      if (hasPendingReview(latest, today)) dueCount += 1
    }
  }

  const matchingEntries = bundle.entries.filter((e) => {
    if (filters.fromDate && e.sessionDate < filters.fromDate) return false
    if (filters.toDate && e.sessionDate > filters.toDate) return false
    if (filters.onlyReview && !hasPendingReview(e, today)) return false
    if (filters.onlyHeld && !holdingMap.has(e.symbol)) return false
    if (!q) return true
    const ticker = tickerMap.get(e.symbol)
    const haystack = [
      e.symbol,
      e.companyName,
      ticker?.companyName ?? "",
      stanceLabel[e.stance],
      e.summary,
      e.analysis,
      e.invalidation,
      e.reviewNote,
      ...e.tags,
    ]
      .join(" ")
      .toLowerCase()
    return q.split(/\s+/).every((w) => haystack.includes(w))
  })

  const cells = new Map<string, JournalEntry>()
  const activeDates = new Set<string>()
  const activeSymbols = new Set<string>()
  for (const e of matchingEntries) {
    cells.set(cellKey(e.symbol, e.sessionDate), e)
    activeDates.add(e.sessionDate)
    activeSymbols.add(e.symbol)
  }

  if (!q && !filters.onlyReview && !filters.onlyHeld) {
    for (const d of bundle.days) {
      if (filters.fromDate && d.sessionDate < filters.fromDate) continue
      if (filters.toDate && d.sessionDate > filters.toDate) continue
      activeDates.add(d.sessionDate)
    }
    for (const sym of tickerMap.keys()) {
      activeSymbols.add(sym)
    }
  } else if (filters.onlyHeld && !q && !filters.onlyReview) {
    for (const sym of tickerMap.keys()) {
      if (holdingMap.has(sym)) activeSymbols.add(sym)
    }
  } else if (q && !filters.onlyReview) {
    for (const [sym, t] of tickerMap) {
      if (filters.onlyHeld && !holdingMap.has(sym)) continue
      if ((sym + " " + t.companyName + " " + t.nextCatalyst).toLowerCase().includes(q)) {
        activeSymbols.add(sym)
      }
    }
  }

  let heldCount = 0
  for (const sym of tickerMap.keys()) {
    if (holdingMap.has(sym)) heldCount += 1
  }

  const columns: MatrixColumn[] = Array.from(activeSymbols).map((sym) => {
    const ticker = tickerMap.get(sym)!
    const latest = latestBySymbol.get(sym)
    const stance = latest?.stance ?? "watching"
    return {
      symbol: sym,
      ticker,
      holding: holdingMap.get(sym),
      latest,
      stance,
      hasReview: latest ? hasPendingReview(latest, today) : false,
    }
  })

  columns.sort((a, b) => {
    if (filters.sort === "symbol") return a.symbol.localeCompare(b.symbol)
    if (filters.sort === "recent") {
      const da = a.latest?.sessionDate ?? ""
      const db = b.latest?.sessionDate ?? ""
      if (da !== db) return db.localeCompare(da)
    }
    const oa = stanceOrder[a.stance]
    const ob = stanceOrder[b.stance]
    if (oa !== ob) return oa - ob
    return a.symbol.localeCompare(b.symbol)
  })

  const dates = Array.from(activeDates).sort((a, b) => b.localeCompare(a))

  return {
    columns,
    dates,
    cells,
    daysByDate,
    totalDates: allDatesSet.size,
    totalSymbols: tickerMap.size,
    dueCount,
    heldCount,
    hasSyncedPortfolio: holdingsList.length > 0,
  }
}
