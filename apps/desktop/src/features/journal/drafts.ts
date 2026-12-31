import type {
  JournalEntry,
  JournalTicker,
  JournalDay,
  JournalBundle,
  JournalProposal,
  JournalQuote,
} from "./types"
import { todayIso } from "./format"
export function freshEntry(
  symbol = "",
  sessionDate = todayIso(),
  previous?: JournalEntry,
  ticker?: JournalTicker,
): JournalEntry {
  return {
    id: crypto.randomUUID(),
    revision: 0,
    symbol: symbol.toUpperCase(),
    companyName: ticker?.companyName ?? previous?.companyName ?? "",
    sessionDate,
    stance: previous?.stance ?? "watching",
    previousStance: previous?.stance ?? null,
    conviction: previous?.conviction ?? "medium",
    anchorPrice: previous?.anchorPrice ?? null,
    anchorChangePct: null,
    targetBear: previous?.targetBear ?? null,
    targetBase: previous?.targetBase ?? null,
    targetBull: previous?.targetBull ?? null,
    targetHorizonDays: previous?.targetHorizonDays ?? null,
    targetDate: "",
    summary: "",
    analysis: "",
    invalidation: previous?.invalidation ?? "",
    reviewDate: "",
    reviewNote: "",
    catalysts: previous?.catalysts?.filter((c) => c.kind === "upcoming") ?? [],
    tags: previous?.tags ? [...previous.tags] : [],
    reviewVerdict: null,
    sourceQuote: "",
    updatedAt: "",
  }
}

export function freshDay(sessionDate = todayIso()): JournalDay {
  return {
    sessionDate,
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
  const live = quotes[sym]

  if (existing) {
    return {
      ...existing,
      companyName: proposal.companyName || existing.companyName || ticker?.companyName || "",
      stance: proposal.stance,
      conviction: proposal.conviction ?? existing.conviction,
      anchorPrice: proposal.anchorPrice ?? existing.anchorPrice ?? live?.close ?? null,
      anchorChangePct: proposal.anchorChangePct ?? existing.anchorChangePct ?? live?.changePct ?? null,
      targetBear: proposal.targetBear ?? existing.targetBear ?? null,
      targetBase: proposal.targetBase ?? existing.targetBase ?? null,
      targetBull: proposal.targetBull ?? existing.targetBull ?? null,
      targetHorizonDays: proposal.targetHorizonDays ?? existing.targetHorizonDays ?? null,
      targetDate: proposal.targetDate || existing.targetDate || "",
      summary: proposal.summary || existing.summary,
      analysis: proposal.analysis || existing.analysis,
      invalidation: proposal.invalidation ?? existing.invalidation,
      reviewDate: proposal.reviewDate ?? existing.reviewDate,
      reviewNote: proposal.reviewNote || existing.reviewNote,
      sourceQuote: proposal.quote || existing.sourceQuote,
    }
  }

  return {
    ...freshEntry(sym, sessionDate, prev, ticker),
    companyName: proposal.companyName || ticker?.companyName || prev?.companyName || "",
    stance: proposal.stance,
    previousStance: prev?.stance ?? null,
    conviction: proposal.conviction ?? prev?.conviction ?? "medium",
    anchorPrice: proposal.anchorPrice ?? live?.close ?? null,
    anchorChangePct: proposal.anchorChangePct ?? live?.changePct ?? null,
    targetBear: proposal.targetBear ?? prev?.targetBear ?? null,
    targetBase: proposal.targetBase ?? prev?.targetBase ?? null,
    targetBull: proposal.targetBull ?? prev?.targetBull ?? null,
    targetHorizonDays: proposal.targetHorizonDays ?? prev?.targetHorizonDays ?? null,
    targetDate: proposal.targetDate || "",
    summary: proposal.summary,
    analysis: proposal.analysis || proposal.summary,
    invalidation: proposal.invalidation || prev?.invalidation || "",
    reviewDate: proposal.reviewDate || "",
    reviewNote: proposal.reviewNote || "",
    sourceQuote: proposal.quote || "",
  }
}
