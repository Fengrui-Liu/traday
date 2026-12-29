import type { JournalEntry } from "./types"
import { cellKey, type MatrixModel } from "./matrix"
export type DPadNeighbors = {
  up: JournalEntry | null
  down: JournalEntry | null
  left: JournalEntry | null
  right: JournalEntry | null
}

/**
 * 4-way matrix D-Pad navigation:
 * - up/down: newer/older trading dates for the SAME symbol
 * - left/right: previous/next symbol in the matrix column order on the SAME date (falling back to that symbol's nearest session)
 */
export function dpadNeighbors(model: MatrixModel, symbol: string, sessionDate: string): DPadNeighbors {
  const colIndex = model.columns.findIndex((c) => c.symbol === symbol)
  const sameSymbolDates = model.dates.filter((d) => model.cells.has(cellKey(symbol, d)))
  const dateIdx = sameSymbolDates.indexOf(sessionDate)

  const up = dateIdx > 0 ? (model.cells.get(cellKey(symbol, sameSymbolDates[dateIdx - 1])) ?? null) : null
  const down =
    dateIdx >= 0 && dateIdx < sameSymbolDates.length - 1
      ? (model.cells.get(cellKey(symbol, sameSymbolDates[dateIdx + 1])) ?? null)
      : null

  const findHorizontal = (step: -1 | 1): JournalEntry | null => {
    if (colIndex < 0) return null
    for (let i = colIndex + step; i >= 0 && i < model.columns.length; i += step) {
      const sym = model.columns[i].symbol
      const exact = model.cells.get(cellKey(sym, sessionDate))
      if (exact) return exact
    }
    for (let i = colIndex + step; i >= 0 && i < model.columns.length; i += step) {
      const col = model.columns[i]
      if (col.latest) return col.latest
    }
    return null
  }

  return {
    up,
    down,
    left: findHorizontal(-1),
    right: findHorizontal(1),
  }
}

export function previousEntryFor(entries: JournalEntry[], current: JournalEntry) {
  return entries
    .filter((e) => e.symbol === current.symbol && e.sessionDate < current.sessionDate)
    .sort((a, b) => b.sessionDate.localeCompare(a.sessionDate))[0]
}
