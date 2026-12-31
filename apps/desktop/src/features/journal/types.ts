import type { JournalProposal } from "../../lib/ipc/generated"

export type {
  CatalystKind,
  Conviction,
  EvidenceStatus,
  JournalBundle,
  JournalCatalyst,
  JournalDay,
  JournalEntry,
  JournalHolding,
  JournalProposal,
  JournalRealization,
  JournalTicker,
  MacroJudgment,
  RealizationStatus,
  RealizationTier,
  ReviewVerdict,
  SharedEvent,
  Stance,
} from "../../lib/ipc/generated"

export type JournalQuote = {
  symbol: string
  asOf: string
  close: number
  prevClose: number
  changePct: number
  sparkline: number[]
}

export type JournalFocus = {
  view: "matrix" | "detail" | "day"
  symbol?: string
  sessionDate?: string
  entryId?: string
}

export type JournalReview = JournalProposal & { key: string }
