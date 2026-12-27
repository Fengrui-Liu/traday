import { describe, expect, it } from "vitest"
import {
  buildMatrixModel,
  freshEntry,
  type JournalBundle,
  type Stance,
  dpadNeighbors,
  proposalToEntry,
  rulerPosition,
  upsidePct,
  type MatrixFilters,
} from "../src/features/journal"

const defaultFilters: MatrixFilters = {
  query: "",
  fromDate: "",
  toDate: "",
  sort: "stance",
  onlyReview: false,
}

function journalRecords(): JournalBundle {
  const entry = (symbol: string, date: string, stance: Stance, summary = "") => ({
    ...freshEntry(symbol, date),
    stance,
    summary,
  })
  return {
    entries: [
      entry("NVDA", "2026-12-23", "holding"),
      entry("TSM", "2026-12-23", "holding"),
      entry("LITE", "2026-12-23", "focused"),
      { ...entry("MU", "2026-12-23", "abandoned", "NAND 34.5%"), reviewDate: "2027-01-10" },
      entry("NVDA", "2026-12-18", "watching"),
      entry("LITE", "2026-12-18", "watching"),
      entry("MU", "2026-12-18", "watching", "NAND"),
    ],
    days: [],
    tickers: [],
  }
}

describe("journal matrix, 3-tier targets, and 4-way D-Pad navigation", () => {
  it("leaves a new journal empty until the user writes an entry", () => {
    const model = buildMatrixModel({ entries: [], days: [], tickers: [] }, defaultFilters)
    expect(model.columns).toEqual([])
    expect(model.dates).toEqual([])
    expect(model.cells.size).toBe(0)
    expect(model.dueCount).toBe(0)
  })

  it("sorts columns by stance priority and computes upside percentages", () => {
    const bundle = journalRecords()
    const model = buildMatrixModel(bundle, defaultFilters, "2026-12-26")

    // holding (NVDA, TSM) -> focused (LITE) -> abandoned (MU)
    expect(model.columns.map((c) => c.symbol)).toEqual(["NVDA", "TSM", "LITE", "MU"])
    expect(model.dates).toEqual(["2026-12-23", "2026-12-18"])
    expect(model.totalSymbols).toBe(4)
    expect(model.totalDates).toBe(2)

    expect(upsidePct(84, 96.2)).toBeCloseTo(-12.68, 1)
    expect(upsidePct(102, 96.2)).toBeCloseTo(6.03, 1)
    expect(upsidePct(118, 96.2)).toBeCloseTo(22.66, 1)
    expect(upsidePct(100, null)).toBeNull()
  })

  it("maps current price accurately on the 3-tier ruler", () => {
    expect(rulerPosition(84, 84, 102, 118)).toBeCloseTo(14, 1)
    expect(rulerPosition(102, 84, 102, 118)).toBeCloseTo(50, 1)
    expect(rulerPosition(118, 84, 102, 118)).toBeCloseTo(86, 1)
    const muPos = rulerPosition(96.2, 84, 102, 118)!
    expect(muPos).toBeGreaterThan(36)
    expect(muPos).toBeLessThan(40)
    // Clamping outside range
    expect(rulerPosition(20, 84, 102, 118)).toBe(4)
    expect(rulerPosition(300, 84, 102, 118)).toBe(96)
  })

  it("navigates 4-way D-Pad up/down across dates and left/right across symbols", () => {
    const bundle = journalRecords()
    const model = buildMatrixModel(bundle, defaultFilters, "2026-12-26")

    const muLatest = dpadNeighbors(model, "MU", "2026-12-23")
    expect(muLatest.up).toBeNull()
    expect(muLatest.down?.sessionDate).toBe("2026-12-18")
    expect(muLatest.left?.symbol).toBe("LITE")
    expect(muLatest.left?.sessionDate).toBe("2026-12-23")
    expect(muLatest.right).toBeNull()

    const muOlder = dpadNeighbors(model, "MU", "2026-12-18")
    expect(muOlder.up?.sessionDate).toBe("2026-12-23")
    expect(muOlder.down).toBeNull()
    expect(muOlder.left?.symbol).toBe("LITE")
    expect(muOlder.left?.sessionDate).toBe("2026-12-18")

    const nvdaOlder = dpadNeighbors(model, "NVDA", "2026-12-18")
    // TSM has no 12-18 entry, so right skips to LITE on 12-18!
    expect(nvdaOlder.right?.symbol).toBe("LITE")
    expect(nvdaOlder.right?.sessionDate).toBe("2026-12-18")
  })

  it("filters by query and review status cleanly", () => {
    const bundle = journalRecords()
    const searchModel = buildMatrixModel(bundle, { ...defaultFilters, query: "34.5%" }, "2026-12-26")
    expect(searchModel.columns.map((c) => c.symbol)).toEqual(["MU"])
    expect(searchModel.dates).toEqual(["2026-12-23"])

    const broadModel = buildMatrixModel(bundle, { ...defaultFilters, query: "NAND" }, "2026-12-26")
    expect(broadModel.columns.map((c) => c.symbol)).toEqual(["MU"])
    expect(broadModel.dates).toEqual(["2026-12-23", "2026-12-18"])

    const reviewModel = buildMatrixModel(bundle, { ...defaultFilters, onlyReview: true }, "2026-12-26")
    expect(reviewModel.columns.some((c) => c.symbol === "MU")).toBe(true)
  })

  it("merges AI proposals onto existing same-day entries without creating duplicates", () => {
    const bundle = journalRecords()
    bundle.entries.forEach((e) => {
      e.revision = 1
    })
    const existingMu = bundle.entries.find((e) => e.symbol === "MU" && e.sessionDate === "2026-12-23")!

    const updated = proposalToEntry(
      {
        symbol: "mu",
        sessionDate: "2026-12-23",
        stance: "watching",
        targetBear: 86,
        targetBase: 105,
        targetBull: 122,
        summary: "合约价企稳，恢复观察。",
      },
      bundle,
      {},
    )
    expect(updated.id).toBe(existingMu.id)
    expect(updated.revision).toBe(1)
    expect(updated.stance).toBe("watching")
    expect(updated.targetBase).toBe(105)

    const fresh = proposalToEntry(
      {
        symbol: "MU",
        sessionDate: "2026-12-26",
        stance: "watching",
        summary: "节后重新跟踪。",
      },
      bundle,
      {
        MU: {
          symbol: "MU",
          asOf: "2026-12-26",
          close: 98.5,
          prevClose: 96.2,
          changePct: 2.39,
          sparkline: [],
        },
      },
    )
    expect(fresh.revision).toBe(0)
    expect(fresh.previousStance).toBe("abandoned")
    expect(fresh.anchorPrice).toBe(98.5)
  })
})
