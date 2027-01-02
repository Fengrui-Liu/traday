import type { JournalDayProposal, JournalProposal } from "../../lib/ipc/generated"

export type {
  ArgumentSide,
  CatalystKind,
  ClaimAuthor,
  ClaimRealization,
  ConditionEvalStatus,
  ConditionEvaluation,
  ConditionRole,
  ConditionStatus,
  Conviction,
  CreateEntityLinkInput,
  EntityKind,
  EntityLink,
  EntityLinkQuery,
  EntryStaleness,
  EvidenceStatus,
  HistoricalHolding,
  HistoricalHoldingCoverage,
  HistoricalHoldingStatus,
  HorizonUnit,
  JournalBundle,
  JournalCatalyst,
  JournalDay,
  JournalDayProposal,
  JournalEntry,
  JournalHolding,
  JournalProposal,
  JournalRealization,
  JournalTicker,
  LinkRelation,
  MacroJudgment,
  MethodLinkInput,
  PredicateOp,
  PricedInStatus,
  RealizationStatus,
  RealizationTier,
  ResearchClaim,
  ResearchDirection,
  ReviewVerdict,
  ScenarioOutcome,
  SharedEvent,
  StalenessReason,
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
  view: "matrix" | "detail" | "day" | "plans" | "timeline"
  symbol?: string
  sessionDate?: string
  entryId?: string
}

export type JournalReview = JournalProposal & { key: string }
export type JournalDayReview = JournalDayProposal & { key: string }
