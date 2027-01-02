import type {
  JournalEntry,
  JournalTicker,
  JournalDay,
  JournalDayProposal,
  JournalBundle,
  JournalProposal,
  JournalQuote,
} from "./types"
import { todayIso } from "./format"

export function sameDayQuoteFor(
  quotes: Record<string, JournalQuote>,
  symbol: string,
  sessionDate: string,
): JournalQuote | null {
  if (!sessionDate) return null
  const live = quotes[symbol.trim().toUpperCase()]
  return live && live.asOf === sessionDate ? live : null
}

export function freshEntry(
  symbol = "",
  sessionDate = todayIso(),
  previous?: JournalEntry,
  ticker?: JournalTicker,
): JournalEntry {
  const direction = previous?.direction ?? null
  return {
    id: crypto.randomUUID(),
    revision: 0,
    symbol: symbol.toUpperCase(),
    companyName: ticker?.companyName ?? previous?.companyName ?? "",
    sessionDate,
    stance: previous?.stance ?? "watching",
    previousStance: previous?.stance ?? null,
    direction,
    conviction: direction === "no_consensus" ? null : (previous?.conviction ?? "medium"),
    anchorPrice: null,
    anchorObservedAt: "",
    anchorChangePct: null,
    targetBear: previous?.targetBear ?? null,
    targetBase: previous?.targetBase ?? null,
    targetBull: previous?.targetBull ?? null,
    targetHorizonDays: previous?.targetHorizonDays ?? null,
    targetHorizonUnit: previous?.targetHorizonUnit ?? "calendar_days",
    targetDate: "",
    targetCalendarVersion: "",
    summary: "",
    analysis: "",
    invalidation: previous?.invalidation ?? "",
    reviewDate: "",
    reviewNote: "",
    catalysts:
      previous?.catalysts
        ?.filter((c) => c.kind === "upcoming")
        .map((c) => ({
          ...c,
          publishedDate: c.publishedDate ?? "",
          sourceUrl: c.sourceUrl ?? "",
        })) ?? [],
    claims: [],
    tags: previous?.tags ? [...previous.tags] : [],
    reviewVerdict: null,
    sourceQuote: "",
    updatedAt: "",
  }
}

export function freshDay(sessionDate = todayIso()): JournalDay {
  return {
    sessionDate,
    revision: 0,
    headline: "",
    marketNote: "",
    sharedEvents: [],
    macroJudgments: [],
    updatedAt: "",
  }
}

export function proposalToEntry(
  proposal: JournalProposal,
  bundle: JournalBundle,
  quotes: Record<string, JournalQuote>,
): JournalEntry {
  const sym = proposal.symbol.trim().toUpperCase()
  const sessionDate = proposal.sessionDate || todayIso()
  const existing = bundle.entries.find((e) => e.symbol === sym && e.sessionDate === sessionDate)
  const prev = bundle.entries
    .filter((e) => e.symbol === sym && e.sessionDate < sessionDate)
    .sort((a, b) => b.sessionDate.localeCompare(a.sessionDate))[0]
  const ticker = bundle.tickers.find((t) => t.symbol === sym)
  const sameDayQuote = sameDayQuoteFor(quotes, sym, sessionDate)

  if (existing) {
    const direction = proposal.direction ?? existing.direction ?? null
    const conviction =
      direction === "no_consensus" ? null : (proposal.conviction ?? existing.conviction ?? null)
    return {
      ...existing,
      companyName: proposal.companyName || existing.companyName || ticker?.companyName || "",
      stance: proposal.stance,
      direction,
      conviction,
      anchorPrice: proposal.anchorPrice ?? existing.anchorPrice ?? sameDayQuote?.close ?? null,
      anchorObservedAt: proposal.anchorObservedAt || existing.anchorObservedAt || sameDayQuote?.asOf || "",
      anchorChangePct:
        proposal.anchorChangePct ?? existing.anchorChangePct ?? sameDayQuote?.changePct ?? null,
      targetBear: proposal.targetBear ?? existing.targetBear ?? null,
      targetBase: proposal.targetBase ?? existing.targetBase ?? null,
      targetBull: proposal.targetBull ?? existing.targetBull ?? null,
      targetHorizonDays: proposal.targetHorizonDays ?? existing.targetHorizonDays ?? null,
      targetHorizonUnit: proposal.targetHorizonUnit ?? existing.targetHorizonUnit ?? "calendar_days",
      targetDate: proposal.targetDate || existing.targetDate || "",
      targetCalendarVersion: proposal.targetCalendarVersion || existing.targetCalendarVersion || "",
      summary: proposal.summary || existing.summary,
      analysis: proposal.analysis || existing.analysis,
      invalidation: proposal.invalidation || existing.invalidation,
      reviewDate: proposal.reviewDate?.trim() || existing.reviewDate,
      reviewNote: proposal.reviewNote || existing.reviewNote,
      claims: proposal.claims && proposal.claims.length > 0 ? proposal.claims : existing.claims,
      sourceQuote: proposal.quote || existing.sourceQuote,
    }
  }

  const direction = proposal.direction ?? prev?.direction ?? null
  const conviction =
    direction === "no_consensus" ? null : (proposal.conviction ?? prev?.conviction ?? "medium")
  return {
    ...freshEntry(sym, sessionDate, prev, ticker),
    companyName: proposal.companyName || ticker?.companyName || prev?.companyName || "",
    stance: proposal.stance,
    previousStance: prev?.stance ?? null,
    direction,
    conviction,
    anchorPrice: proposal.anchorPrice ?? sameDayQuote?.close ?? null,
    anchorObservedAt: proposal.anchorObservedAt || sameDayQuote?.asOf || "",
    anchorChangePct: proposal.anchorChangePct ?? sameDayQuote?.changePct ?? null,
    targetBear: proposal.targetBear ?? prev?.targetBear ?? null,
    targetBase: proposal.targetBase ?? prev?.targetBase ?? null,
    targetBull: proposal.targetBull ?? prev?.targetBull ?? null,
    targetHorizonDays: proposal.targetHorizonDays ?? prev?.targetHorizonDays ?? null,
    targetHorizonUnit: proposal.targetHorizonUnit ?? prev?.targetHorizonUnit ?? "calendar_days",
    targetDate: proposal.targetDate || "",
    targetCalendarVersion: proposal.targetCalendarVersion || "",
    summary: proposal.summary,
    analysis: proposal.analysis || proposal.summary,
    invalidation: proposal.invalidation || prev?.invalidation || "",
    reviewDate: proposal.reviewDate?.trim() || "",
    reviewNote: proposal.reviewNote || "",
    claims: proposal.claims ?? [],
    sourceQuote: proposal.quote || "",
  }
}

export function dayProposalToDay(proposal: JournalDayProposal, bundle: JournalBundle): JournalDay {
  const existing = bundle.days.find((d) => d.sessionDate === proposal.sessionDate)
  const base = existing ?? freshDay(proposal.sessionDate)
  return {
    ...base,
    sessionDate: proposal.sessionDate,
    headline: proposal.headline || base.headline,
    marketNote: proposal.marketNote || base.marketNote,
    sharedEvents:
      proposal.sharedEvents.length > 0
        ? proposal.sharedEvents.map((ev) => ({
            ...ev,
            id: ev.id || crypto.randomUUID(),
            publishedDate: ev.publishedDate ?? "",
            sourceUrl: ev.sourceUrl ?? "",
          }))
        : base.sharedEvents,
    macroJudgments: proposal.macroJudgments.length > 0 ? proposal.macroJudgments : base.macroJudgments,
  }
}
