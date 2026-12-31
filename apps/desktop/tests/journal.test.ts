import { describe, expect, it } from "vitest"
import {
  addDaysIso,
  buildMatrixModel,
  freshEntry,
  groupJournalTickers,
  hasPendingReview,
  isCarriedJudgment,
  pinnedMethodKey,
  resolveLinkedMethod,
  type EntityLink,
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
    holdings: [],
    realizations: {},
    links: [],
  }
}

describe("journal matrix, 3-tier targets, and 4-way D-Pad navigation", () => {
  it("leaves a new journal empty until the user writes an entry", () => {
    const model = buildMatrixModel(
      { entries: [], days: [], tickers: [], holdings: [], realizations: {}, links: [] },
      defaultFilters,
    )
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
        targetHorizonUnit: "calendar_days",
        claims: [],
        methodLinks: [],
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
        direction: "no_consensus",
        conviction: "high",
        targetHorizonUnit: "us_trading_days",
        claims: [],
        methodLinks: [],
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
    expect(fresh.direction).toBe("no_consensus")
    // Hard invariant mirrored in frontend mapper: no_consensus strips conviction.
    expect(fresh.conviction).toBeNull()
    expect(fresh.targetHorizonUnit).toBe("us_trading_days")
  })

  it("handles horizon dates, matured reviews, carried judgments, and synced holdings", () => {
    expect(addDaysIso("2026-01-10", 90)).toBe("2026-04-10")

    const keptEn = {
      ...freshEntry("NVDA", "2026-03-01"),
      stance: "holding" as const,
      previousStance: "holding" as const,
      reviewVerdict: "keep" as const,
      summary: "Thesis unchanged after Q4 earnings.",
    }
    expect(isCarriedJudgment(keptEn)).toBe(true)

    const switched = { ...keptEn, previousStance: "watching" as const }
    expect(isCarriedJudgment(switched)).toBe(false)

    const maturedPending = {
      ...freshEntry("NVDA", "2026-01-10"),
      targetHorizonDays: 30,
      targetDate: "2026-02-09",
      reviewDate: "",
      reviewVerdict: null,
    }
    expect(hasPendingReview(maturedPending, "2026-02-15")).toBe(true)
    expect(hasPendingReview({ ...maturedPending, reviewVerdict: "keep" }, "2026-02-15")).toBe(false)

    const bundle = journalRecords()
    bundle.holdings = [
      {
        symbol: "LITE",
        broker: "ibkr",
        accountCount: 1,
        quantity: 50,
        currency: "USD",
        marketValue: 5000,
        weightPct: 8.5,
        unrealizedPnl: 400,
        unrealizedPnlPct: 8.7,
        asOf: "2026-12-23",
      },
      {
        symbol: "AAPL",
        broker: "ibkr",
        accountCount: 1,
        quantity: 20,
        currency: "USD",
        marketValue: 4000,
        weightPct: 6.8,
        unrealizedPnl: 200,
        unrealizedPnlPct: 5.2,
        asOf: "2026-12-23",
      },
    ]

    const heldModel = buildMatrixModel(bundle, { ...defaultFilters, onlyHeld: true }, "2026-12-26")
    expect(heldModel.heldCount).toBe(1)
    expect(heldModel.columns.map((c) => c.symbol)).toEqual(["LITE"])
    expect(heldModel.columns[0].holding?.weightPct).toBe(8.5)

    // News ticker grouping includes synced brokerage holdings even if not yet in journal entries.
    const groups = groupJournalTickers(bundle)
    expect(groups.holdings).toContain("AAPL")
    expect(groups.holdings).toContain("LITE")

    // Abandoned and formerly-held (exited) filter tabs
    const abandonedModel = buildMatrixModel(bundle, { ...defaultFilters, onlyAbandoned: true }, "2026-12-26")
    expect(abandonedModel.abandonedCount).toBe(1)
    expect(abandonedModel.columns.map((c) => c.symbol)).toEqual(["MU"])

    bundle.entries.push({
      ...freshEntry("TSM", "2026-12-26"),
      stance: "watching",
      previousStance: "holding",
      summary: "Sold out into strength.",
    })
    const exitedModel = buildMatrixModel(bundle, { ...defaultFilters, onlyExited: true }, "2026-12-26")
    expect(exitedModel.exitedCount).toBe(1)
    expect(exitedModel.columns.map((c) => c.symbol)).toEqual(["TSM"])
  })

  it("resolves linked methods at their exact pinned revision instead of substituting latest edits", () => {
    const baseMethod = {
      id: "m1",
      kind: "rule" as const,
      group: "",
      tags: [],
      scope: "",
      quote: "",
      enabled: true,
      constraints: null,
      clauses: [],
      updatedAt: "2026-06-01T00:00:00Z",
    }
    const v1 = { ...baseMethod, revision: 1, title: "Original Rule v1", body: "Original body v1" }
    const v2 = { ...baseMethod, revision: 2, title: "Edited Rule v2", body: "Edited body v2" }
    const linkV1: EntityLink = {
      id: "l1",
      fromKind: "journal_entry",
      fromId: "e1",
      fromRev: 1,
      toKind: "method",
      toId: "m1",
      toRev: 1,
      relation: "applies_method",
      note: "",
      createdAt: "2026-06-01T00:00:00Z",
    }
    const methodsById = new Map([["m1", v2]])

    // Before history is loaded, must NOT substitute v2 under the v1 label.
    const pending = resolveLinkedMethod(linkV1, methodsById, {})
    expect(pending.pinned).toBeNull()
    expect(pending.current?.revision).toBe(2)
    expect(pending.unavailable).toBe(false)

    // Once history is loaded, resolves exact v1 snapshot.
    const resolved = resolveLinkedMethod(linkV1, methodsById, { [pinnedMethodKey("m1", 1)]: v1 })
    expect(resolved.pinned?.title).toBe("Original Rule v1")
    expect(resolved.pinned?.body).toBe("Original body v1")
    expect(resolved.unavailable).toBe(false)

    // When historical revision is missing (e.g. deleted method), marks unavailable explicitly.
    const missing = resolveLinkedMethod(linkV1, new Map(), { [pinnedMethodKey("m1", 1)]: null })
    expect(missing.pinned).toBeNull()
    expect(missing.unavailable).toBe(true)

    // Exact match against current latest revision resolves immediately without extra lookup.
    const linkV2: EntityLink = { ...linkV1, id: "l2", toRev: 2 }
    const latestMatch = resolveLinkedMethod(linkV2, methodsById, {})
    expect(latestMatch.pinned?.title).toBe("Edited Rule v2")
    expect(latestMatch.unavailable).toBe(false)
  })
})
