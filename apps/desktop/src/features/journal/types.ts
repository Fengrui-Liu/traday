export type Stance = "holding" | "focused" | "watching" | "abandoned"
export type Conviction = "high" | "medium" | "low"
export type ReviewVerdict = "keep" | "revise" | "reopen" | "defer"
export type CatalystKind = "upcoming" | "past"
export type EvidenceStatus = "support" | "mixed" | "against"

export type JournalCatalyst = {
  title: string
  date: string
  kind: CatalystKind
  note: string
}

export type JournalEntry = {
  id: string
  revision: number
  symbol: string
  companyName: string
  sessionDate: string
  stance: Stance
  previousStance?: Stance | null
  conviction: Conviction
  anchorPrice?: number | null
  anchorChangePct?: number | null
  targetBear?: number | null
  targetBase?: number | null
  targetBull?: number | null
  summary: string
  analysis: string
  invalidation: string
  reviewDate: string
  reviewNote: string
  catalysts: JournalCatalyst[]
  tags: string[]
  reviewVerdict?: ReviewVerdict | null
  sourceQuote: string
  updatedAt: string
}

export type SharedEvent = {
  category: string
  title: string
  date: string
  impact: string
}

export type MacroJudgment = {
  title: string
  rationale: string
  evidence: EvidenceStatus
}

export type JournalDay = {
  sessionDate: string
  headline: string
  marketNote: string
  sharedEvents: SharedEvent[]
  macroJudgments: MacroJudgment[]
  updatedAt: string
}

export type JournalTicker = {
  symbol: string
  companyName: string
  pe?: number | null
  forwardPe?: number | null
  weightPct?: number | null
  nextCatalyst: string
  updatedAt: string
}

export type JournalBundle = {
  entries: JournalEntry[]
  days: JournalDay[]
  tickers: JournalTicker[]
}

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

export type JournalProposal = {
  symbol: string
  companyName?: string
  sessionDate: string
  stance: Stance
  conviction?: Conviction
  anchorPrice?: number | null
  anchorChangePct?: number | null
  targetBear?: number | null
  targetBase?: number | null
  targetBull?: number | null
  summary: string
  analysis?: string
  invalidation?: string
  reviewDate?: string
  reviewNote?: string
  quote?: string
}

export type JournalReview = JournalProposal & { key: string }
