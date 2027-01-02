import { workspacePrefs } from "../settings/preferences"
import type { JournalEntry, JournalRealization, ResearchClaim } from "./types"

export type ComparisonMode = "none" | "expected_return" | "downside_adjusted"

export type LocalComparisonPrefs = {
  mode: ComparisonMode
  downsidePenalty: number
  compactDensity: boolean
}

export const DEFAULT_COMPARISON_PREFS: LocalComparisonPrefs = {
  mode: "none",
  downsidePenalty: 1.5,
  compactDensity: false,
}

const PREFS_KEY = "traday.journal.localComparison.v1"

export function clampDownsidePenalty(v: number): number {
  if (!Number.isFinite(v)) return DEFAULT_COMPARISON_PREFS.downsidePenalty
  return Math.max(0, Math.min(5, Math.round(v * 10) / 10))
}

export function loadLocalComparisonPrefs(): LocalComparisonPrefs {
  try {
    const raw = workspacePrefs().getItem(PREFS_KEY)
    if (!raw) return { ...DEFAULT_COMPARISON_PREFS }
    const parsed = JSON.parse(raw) as Partial<LocalComparisonPrefs>
    const mode: ComparisonMode =
      parsed.mode === "expected_return" || parsed.mode === "downside_adjusted" ? parsed.mode : "none"
    return {
      mode,
      downsidePenalty: clampDownsidePenalty(
        parsed.downsidePenalty ?? DEFAULT_COMPARISON_PREFS.downsidePenalty,
      ),
      compactDensity: Boolean(parsed.compactDensity),
    }
  } catch {
    return { ...DEFAULT_COMPARISON_PREFS }
  }
}

export function saveLocalComparisonPrefs(prefs: LocalComparisonPrefs): void {
  try {
    workspacePrefs().setItem(
      PREFS_KEY,
      JSON.stringify({
        mode: prefs.mode,
        downsidePenalty: clampDownsidePenalty(prefs.downsidePenalty),
        compactDensity: Boolean(prefs.compactDensity),
      }),
    )
  } catch {
    // Ignore storage quota / private mode failures.
  }
}

/** Canonical comparability key for an entry's primary targets. Empty string means non-comparable. */
export function comparabilityKeyForEntry(
  entry: JournalEntry,
  realization?: JournalRealization | null,
): string {
  if (realization?.comparabilityKey?.trim()) return realization.comparabilityKey.trim()
  if (entry.targetHorizonDays && entry.targetHorizonDays > 0) {
    return `price:${entry.targetHorizonDays}:${entry.targetHorizonUnit}`
  }
  if (entry.targetDate?.trim()) {
    return `price:fixed:${entry.targetDate.trim()}`
  }
  return ""
}

export type TargetDeltas = {
  comparable: boolean
  bearDeltaPct: number | null
  baseDeltaPct: number | null
  bullDeltaPct: number | null
}

function pctChange(curr: number | null | undefined, prev: number | null | undefined): number | null {
  if (
    curr === null ||
    curr === undefined ||
    prev === null ||
    prev === undefined ||
    !Number.isFinite(curr) ||
    !Number.isFinite(prev) ||
    prev <= 0
  ) {
    return null
  }
  const delta = ((curr - prev) / prev) * 100
  return Math.abs(delta) < 0.05 ? 0 : delta
}

/** Computes Bear/Base/Bull deltas vs the immediately prior session ONLY when comparability keys match. */
export function targetDeltasForEntry(
  entry: JournalEntry,
  prevEntry: JournalEntry | null | undefined,
  realizations: Readonly<Record<string, JournalRealization>> = {},
): TargetDeltas {
  if (!prevEntry) {
    return { comparable: false, bearDeltaPct: null, baseDeltaPct: null, bullDeltaPct: null }
  }
  const currKey = comparabilityKeyForEntry(entry, realizations[entry.id])
  const prevKey = comparabilityKeyForEntry(prevEntry, realizations[prevEntry.id])
  if (!currKey || !prevKey || currKey !== prevKey) {
    return { comparable: false, bearDeltaPct: null, baseDeltaPct: null, bullDeltaPct: null }
  }
  return {
    comparable: true,
    bearDeltaPct: pctChange(entry.targetBear, prevEntry.targetBear),
    baseDeltaPct: pctChange(entry.targetBase, prevEntry.targetBase),
    bullDeltaPct: pctChange(entry.targetBull, prevEntry.targetBull),
  }
}

export type LocalComparisonScore = {
  score: number
  expectedReturnPct: number
  downsidePct: number
  usedDistribution: boolean
}

function horizonKey(
  days: number | null | undefined,
  unit: string | undefined,
  targetDate: string | null | undefined,
): string {
  if (typeof days === "number" && Number.isFinite(days) && days > 0) {
    return `${unit || "calendar_days"}:${days}`
  }
  const d = targetDate?.trim()
  if (d) return `date:${d}`
  return ""
}

/** Local read-only ranking heuristic (never persisted to SQLite or fed back as an AI conclusion). */
export function computeLocalComparisonScore(
  entry: JournalEntry | undefined,
  refPrice: number | null | undefined,
  prefs: LocalComparisonPrefs,
): LocalComparisonScore | null {
  if (prefs.mode === "none" || !entry || !refPrice || !Number.isFinite(refPrice) || refPrice <= 0) {
    return null
  }

  let expectedReturnPct: number | null = null
  let bearPrice: number | null = null
  let usedDistribution = false

  const primaryHorizon = horizonKey(entry.targetHorizonDays, entry.targetHorizonUnit, entry.targetDate)
  const hasPrimaryTarget = typeof entry.targetBase === "number" && Number.isFinite(entry.targetBase)

  // Only select a valuation price distribution that matches the primary forecast horizon,
  // and derive both expected return and downside strictly from that same distribution.
  const distClaim = (entry.claims ?? []).find((c) => {
    if (c.kind !== "distribution") return false
    if (c.metric.trim().toLowerCase() !== "price") return false
    if (c.role.trim().toLowerCase() !== "valuation") return false
    if (c.outcomes.length < 2) return false
    if (
      !c.outcomes.every(
        (o) =>
          Number.isFinite(o.value) &&
          typeof o.probabilityPct === "number" &&
          Number.isFinite(o.probabilityPct),
      )
    ) {
      return false
    }
    const probSum = c.outcomes.reduce((s, o) => s + (o.probabilityPct ?? 0), 0)
    if (Math.abs(probSum - 100) > 0.5) return false

    const distHorizon = horizonKey(c.horizonDays, c.horizonUnit, c.targetDate)
    if (primaryHorizon) return distHorizon === primaryHorizon
    if (hasPrimaryTarget) return distHorizon === ""
    return true
  })

  if (distClaim && distClaim.kind === "distribution") {
    const evPrice = distClaim.outcomes.reduce((s, o) => s + o.value * ((o.probabilityPct ?? 0) / 100), 0)
    expectedReturnPct = ((evPrice - refPrice) / refPrice) * 100
    bearPrice = Math.min(...distClaim.outcomes.map((o) => o.value))
    usedDistribution = true
  }

  if (expectedReturnPct === null) {
    if (!hasPrimaryTarget) {
      return null
    }
    expectedReturnPct = ((entry.targetBase! - refPrice) / refPrice) * 100
    bearPrice = entry.targetBear ?? null
  }

  const bearReturnPct =
    bearPrice !== null && Number.isFinite(bearPrice)
      ? ((bearPrice - refPrice) / refPrice) * 100
      : Math.min(0, expectedReturnPct)
  const downsidePct = Math.max(0, -bearReturnPct)

  const score =
    prefs.mode === "downside_adjusted"
      ? expectedReturnPct - clampDownsidePenalty(prefs.downsidePenalty) * downsidePct
      : expectedReturnPct

  return {
    score: Math.round(score * 10) / 10,
    expectedReturnPct: Math.round(expectedReturnPct * 10) / 10,
    downsidePct: Math.round(downsidePct * 10) / 10,
    usedDistribution,
  }
}

function claimSignature(claim: ResearchClaim): string {
  if (claim.kind === "distribution") {
    return JSON.stringify({
      kind: "distribution",
      metric: claim.metric.trim().toLowerCase(),
      role: claim.role.trim().toLowerCase(),
      horizonDays: claim.horizonDays ?? null,
      horizonUnit: claim.horizonUnit,
      // Only compare fixed targetDate when no rolling horizonDays is specified.
      targetDate: claim.horizonDays == null ? claim.targetDate.trim() : "",
      outcomes: claim.outcomes.map((o) => ({
        label: o.label.trim(),
        value: o.value,
        probabilityPct: o.probabilityPct ?? null,
        assumptions: o.assumptions.map((a) => a.trim()),
      })),
    })
  }
  if (claim.kind === "condition") {
    return JSON.stringify({
      kind: "condition",
      role: claim.role,
      statement: claim.statement.trim(),
      metric: claim.metric?.trim() ?? null,
      op: claim.op ?? null,
      threshold: claim.threshold ?? null,
      validUntil: claim.validUntil.trim(),
      fillProbabilityPct: claim.fillProbabilityPct ?? null,
      status: claim.status,
    })
  }
  return JSON.stringify({
    kind: "argument",
    side: claim.side,
    author: claim.author,
    pricedIn: claim.pricedIn ?? null,
    statement: claim.statement.trim(),
    sourceUrl: claim.sourceUrl.trim(),
  })
}

function claimsSignature(claims: readonly ResearchClaim[] | undefined): string {
  return JSON.stringify((claims ?? []).map(claimSignature).sort())
}

/** True when an entry materially changed stance, direction, targets, forecast horizon, claims, or invalidation vs the prior session. */
export function isEntryChangedFromPrev(entry: JournalEntry, prev: JournalEntry | null | undefined): boolean {
  if (!prev) return true
  const fixedTargetDateChanged =
    entry.targetHorizonDays == null &&
    prev.targetHorizonDays == null &&
    entry.targetDate.trim() !== prev.targetDate.trim()
  return (
    entry.stance !== prev.stance ||
    (entry.direction ?? null) !== (prev.direction ?? null) ||
    (entry.conviction ?? null) !== (prev.conviction ?? null) ||
    (entry.targetBear ?? null) !== (prev.targetBear ?? null) ||
    (entry.targetBase ?? null) !== (prev.targetBase ?? null) ||
    (entry.targetBull ?? null) !== (prev.targetBull ?? null) ||
    (entry.targetHorizonDays ?? null) !== (prev.targetHorizonDays ?? null) ||
    entry.targetHorizonUnit !== prev.targetHorizonUnit ||
    fixedTargetDateChanged ||
    entry.invalidation.trim() !== prev.invalidation.trim() ||
    claimsSignature(entry.claims) !== claimsSignature(prev.claims)
  )
}
