import type { Stance, JournalEntry, JournalHolding, JournalTicker, JournalDay, JournalBundle } from "./types"
import { canonicalJournalSymbol } from "./comparison"
import { todayIso, stanceOrder, stanceLabel } from "./format"
export type MatrixScope = "all" | "review" | "stale" | "held" | "exited" | "abandoned"

export type MatrixFilters = {
  query: string
  fromDate: string
  toDate: string
  sort: "stance" | "symbol" | "recent" | "expected_return"
  scope: MatrixScope
}

export const DEFAULT_MATRIX_FILTERS: MatrixFilters = {
  query: "",
  fromDate: "",
  toDate: "",
  sort: "stance",
  scope: "all",
}

export type MatrixColumn = {
  symbol: string
  ticker: JournalTicker
  holding?: JournalHolding
  latest?: JournalEntry
  stance: Stance
  hasReview: boolean
  wasHeld?: boolean
}

export type MatrixModel = {
  asOfDate: string
  columns: MatrixColumn[]
  dates: string[]
  cells: Map<string, JournalEntry>
  daysByDate: Map<string, JournalDay>
  latestDueIds: Set<string>
  latestStaleIds: Set<string>
  totalDates: number
  totalSymbols: number
  dueCount: number
  staleCount: number
  heldCount: number
  abandonedCount: number
  exitedCount: number
  hasSyncedPortfolio: boolean
}

export const cellKey = (symbol: string, sessionDate: string) => `${symbol}::${sessionDate}`

export function buildMatrixModel(
  bundle: JournalBundle,
  filters: MatrixFilters,
  today = bundle.asOfDate || todayIso(),
): MatrixModel {
  const dueIdSet = new Set(bundle.reviewDueIds ?? [])
  const staleEntriesMap = bundle.staleEntries ?? {}
  const q = filters.query.trim().toLowerCase()
  const holdingsList = bundle.holdings ?? []
  const holdingMap = new Map<string, JournalHolding>(
    holdingsList.map((h) => [canonicalJournalSymbol(h.symbol), h]),
  )
  const tickerMap = new Map<string, JournalTicker>()
  for (const t of bundle.tickers) {
    tickerMap.set(t.symbol, t)
  }

  const entriesBySymbol = new Map<string, JournalEntry[]>()
  const allDatesSet = new Set<string>()
  const everHeldSymbols = new Set<string>((bundle.everHeldSymbols ?? []).map(canonicalJournalSymbol))
  for (const entry of bundle.entries) {
    allDatesSet.add(entry.sessionDate)
    if (entry.stance === "holding" || entry.previousStance === "holding") {
      everHeldSymbols.add(canonicalJournalSymbol(entry.symbol))
    }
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
  const latestDueIds = new Set<string>()
  const latestStaleIds = new Set<string>()
  let dueCount = 0
  let staleCount = 0
  const abandonedSymbols = new Set<string>()
  const exitedSymbols = new Set<string>()
  for (const [sym, list] of entriesBySymbol) {
    list.sort((a, b) => b.sessionDate.localeCompare(a.sessionDate) || b.revision - a.revision)
    const latest = list[0]
    if (latest) {
      latestBySymbol.set(sym, latest)
      if (dueIdSet.has(latest.id)) {
        dueCount += 1
        latestDueIds.add(latest.id)
      }
      if (staleEntriesMap[latest.id]) {
        staleCount += 1
        latestStaleIds.add(latest.id)
      }
      if (latest.stance === "abandoned") abandonedSymbols.add(sym)
      const canon = canonicalJournalSymbol(sym)
      if (everHeldSymbols.has(canon) && !holdingMap.has(canon) && latest.stance !== "holding") {
        exitedSymbols.add(sym)
      }
    }
  }

  const symbolPassesScope = (sym: string) => {
    if (filters.scope === "held") return holdingMap.has(canonicalJournalSymbol(sym))
    if (filters.scope === "abandoned") return abandonedSymbols.has(sym)
    if (filters.scope === "exited") return exitedSymbols.has(sym)
    return true
  }

  const hasScopeFilter = filters.scope !== "all"

  const matchingEntries = bundle.entries.filter((e) => {
    if (filters.fromDate && e.sessionDate < filters.fromDate) return false
    if (filters.toDate && e.sessionDate > filters.toDate) return false
    if (filters.scope === "review" && !latestDueIds.has(e.id)) return false
    if (filters.scope === "stale" && !latestStaleIds.has(e.id)) return false
    if (!symbolPassesScope(e.symbol)) return false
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

  if (!q && !hasScopeFilter) {
    for (const d of bundle.days) {
      if (filters.fromDate && d.sessionDate < filters.fromDate) continue
      if (filters.toDate && d.sessionDate > filters.toDate) continue
      activeDates.add(d.sessionDate)
    }
    for (const sym of tickerMap.keys()) {
      activeSymbols.add(sym)
    }
  } else if (hasScopeFilter && !q && filters.scope !== "review" && filters.scope !== "stale") {
    for (const sym of tickerMap.keys()) {
      if (symbolPassesScope(sym)) activeSymbols.add(sym)
    }
  } else if (q && filters.scope !== "review" && filters.scope !== "stale") {
    for (const [sym, t] of tickerMap) {
      if (!symbolPassesScope(sym)) continue
      if ((sym + " " + t.companyName + " " + t.nextCatalyst).toLowerCase().includes(q)) {
        activeSymbols.add(sym)
      }
    }
  }

  let heldCount = 0
  for (const sym of tickerMap.keys()) {
    if (holdingMap.has(canonicalJournalSymbol(sym))) heldCount += 1
  }

  const columns: MatrixColumn[] = Array.from(activeSymbols).map((sym) => {
    const ticker = tickerMap.get(sym)!
    const latest = latestBySymbol.get(sym)
    const stance = latest?.stance ?? "watching"
    return {
      symbol: sym,
      ticker,
      holding: holdingMap.get(canonicalJournalSymbol(sym)),
      latest,
      stance,
      hasReview: latest ? latestDueIds.has(latest.id) : false,
      wasHeld: exitedSymbols.has(sym),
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
    asOfDate: today,
    columns,
    dates,
    cells,
    daysByDate,
    latestDueIds,
    latestStaleIds,
    totalDates: allDatesSet.size,
    totalSymbols: tickerMap.size,
    dueCount,
    staleCount,
    heldCount,
    abandonedCount: abandonedSymbols.size,
    exitedCount: exitedSymbols.size,
    hasSyncedPortfolio: holdingsList.length > 0,
  }
}
