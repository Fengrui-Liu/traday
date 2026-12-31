import { tr } from "../../lib/i18n"
import type {
  Stance,
  Conviction,
  EvidenceStatus,
  JournalEntry,
  LinkRelation,
  ResearchDirection,
} from "./types"
export const stanceLabel: Record<Stance, string> = {
  get holding() {
    return tr("journal.stance.holding")
  },
  get focused() {
    return tr("journal.stance.focused")
  },
  get watching() {
    return tr("journal.stance.watching")
  },
  get abandoned() {
    return tr("journal.stance.abandoned")
  },
}

export const stanceOrder: Record<Stance, number> = {
  holding: 0,
  focused: 1,
  watching: 2,
  abandoned: 3,
}

export const convictionLabel: Record<Conviction, string> = {
  get high() {
    return tr("journal.conviction.high")
  },
  get medium() {
    return tr("journal.conviction.medium")
  },
  get low() {
    return tr("journal.conviction.low")
  },
}

export const directionLabel: Record<ResearchDirection, string> = {
  get bullish() {
    return tr("journal.direction.bullish")
  },
  get bearish() {
    return tr("journal.direction.bearish")
  },
  get neutral() {
    return tr("journal.direction.neutral")
  },
  get no_consensus() {
    return tr("journal.direction.no_consensus")
  },
}

export const linkRelationLabel: Record<LinkRelation, string> = {
  get applies_method() {
    return tr("links.relation.applies_method")
  },
  get ignores_method() {
    return tr("links.relation.ignores_method")
  },
  get supports() {
    return tr("links.relation.supports")
  },
  get refutes() {
    return tr("links.relation.refutes")
  },
  get cites_evidence() {
    return tr("links.relation.cites_evidence")
  },
  get transmits_event() {
    return tr("links.relation.transmits_event")
  },
  get supersedes() {
    return tr("links.relation.supersedes")
  },
  get backs_allocation() {
    return tr("links.relation.backs_allocation")
  },
}

export const evidenceLabel: Record<EvidenceStatus, string> = {
  get support() {
    return tr("journal.evidence.support")
  },
  get mixed() {
    return tr("journal.evidence.mixed")
  },
  get against() {
    return tr("journal.evidence.against")
  },
}

export function todayIso() {
  const now = new Date()
  const y = now.getFullYear()
  const m = String(now.getMonth() + 1).padStart(2, "0")
  const d = String(now.getDate()).padStart(2, "0")
  return `${y}-${m}-${d}`
}

export function formatPrice(value?: number | null) {
  if (value === undefined || value === null || !Number.isFinite(value)) return "—"
  const digits = value >= 1000 ? 0 : value >= 100 && Number.isInteger(value) ? 0 : 2
  return "$" + value.toFixed(digits)
}

export function formatTargetPrice(value?: number | null) {
  if (value === undefined || value === null || !Number.isFinite(value)) return "—"
  return "$" + (Number.isInteger(value) ? String(value) : value.toFixed(2))
}

export function formatSignedPct(value?: number | null, digits = 1) {
  if (value === undefined || value === null || !Number.isFinite(value)) return "—"
  const sign = value > 0 ? "+" : ""
  return `${sign}${value.toFixed(digits)}%`
}

export function upsidePct(target?: number | null, refPrice?: number | null) {
  if (
    target === undefined ||
    target === null ||
    refPrice === undefined ||
    refPrice === null ||
    !Number.isFinite(target) ||
    !Number.isFinite(refPrice) ||
    refPrice <= 0
  ) {
    return null
  }
  return ((target - refPrice) / refPrice) * 100
}

export function formatRatio(value?: number | null) {
  if (value === undefined || value === null || !Number.isFinite(value)) return "—"
  return `${value.toFixed(1)}x`
}

export function formatDateSlash(iso: string) {
  return iso ? iso.replace(/-/g, "/") : ""
}

export function formatShortMonthDay(iso: string) {
  if (!iso || iso.length < 10) return iso
  return `${Number(iso.slice(5, 7))}/${Number(iso.slice(8, 10))}`
}

export function daysUntil(iso: string, today = todayIso()) {
  if (!iso || iso.length < 10) return null
  const a = Date.parse(`${today}T00:00:00Z`)
  const b = Date.parse(`${iso}T00:00:00Z`)
  if (!Number.isFinite(a) || !Number.isFinite(b)) return null
  return Math.round((b - a) / 86_400_000)
}

export function addDaysIso(baseIso: string, days: number) {
  if (!baseIso || baseIso.length < 10 || !Number.isFinite(days)) return ""
  const ms = Date.parse(`${baseIso.slice(0, 10)}T00:00:00Z`)
  if (!Number.isFinite(ms)) return ""
  return new Date(ms + Math.trunc(days) * 86_400_000).toISOString().slice(0, 10)
}

export function isCarriedJudgment(entry: JournalEntry) {
  const stanceChanged =
    entry.previousStance !== null &&
    entry.previousStance !== undefined &&
    entry.previousStance !== entry.stance
  return !stanceChanged && entry.reviewVerdict === "keep"
}

export function hasPendingReview(entry: JournalEntry, today = todayIso()) {
  if (entry.reviewDate) {
    const diff = daysUntil(entry.reviewDate, today)
    if (diff !== null && diff <= 30) return true
  }
  if (entry.targetDate && entry.targetDate <= today && !entry.reviewVerdict) {
    return true
  }
  return false
}

/**
 * Maps current price onto the 3-tier visual ruler where:
 * BEAR = 14%, BASE = 50%, BULL = 86% (piecewise linear, clamped to [4%, 96%]).
 */
export function rulerPosition(
  current?: number | null,
  bear?: number | null,
  base?: number | null,
  bull?: number | null,
) {
  if (current === undefined || current === null || !Number.isFinite(current)) return null
  const lo = bear ?? (base ? base * 0.85 : null)
  const mid = base ?? (lo && bull ? (lo + bull) / 2 : null)
  const hi = bull ?? (base ? base * 1.15 : null)
  if (!lo || !mid || !hi || hi <= lo) return 50
  let pos: number
  if (current <= mid) {
    const span = mid - lo
    pos = span > 0 ? 14 + ((current - lo) / span) * 36 : 50
  } else {
    const span = hi - mid
    pos = span > 0 ? 50 + ((current - mid) / span) * 36 : 50
  }
  return Math.max(4, Math.min(96, pos))
}
