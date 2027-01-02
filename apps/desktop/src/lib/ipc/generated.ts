// AUTO-GENERATED from Rust IPC types via `ts-rs` — DO NOT EDIT MANUALLY.
// Regenerate with:
// UPDATE_IPC_TYPES=1 cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml ipc_generated_types_are_up_to_date

export type TableInput = { name: string, url: string, path: string, };

export type McpInput = { name: string, url: string, authHeader: string, };

export type LocalMcpStatus = { running: boolean, url?: string | null, port?: number | null, readOnly: boolean, toolCount: number, toolNames: Array<string>, };

export type HttpConnectionInput = { baseUrl: string, model: string, localOnly?: boolean, };

export type BrokerageStatus = "connected" | "needs_auth" | "configured" | "error";

export type BrokerageConnectionType = "mcp" | "connector" | "plugin";

export type BrokerageDetailKind = "ready_tools" | "connector_authorized" | "claude_connected" | "oauth_required" | "claude_auth_required" | "claude_failed" | "loopback_online" | "loopback_offline" | "config_unverified" | "upstream_error";

export type DetectedBrokerage = { brokerId: string, serverName: string, connectionType: BrokerageConnectionType, status: BrokerageStatus, toolCount?: number, detailKind?: BrokerageDetailKind, port?: number, transportHint?: string, 
/**
 * Raw upstream error text when detail_kind == Some(BrokerageDetailKind::UpstreamError).
 */
detail?: string, authUrl?: string, loginCommand?: string, };

export type CliBrokerageReport = { installed: boolean, source: string, items: Array<DetectedBrokerage>, };

export type CliBrokeragesSnapshot = { checkedAt: number, codex: CliBrokerageReport, claude: CliBrokerageReport, antigravity: CliBrokerageReport, };

export type Provider = "codex" | "claude" | "antigravity" | "http";

export type ApprovalChoice = "allow_once" | "allow_session" | "deny";

export type SlashCommandInfo = { name: string, description: string, inputHint?: string, };

export type AssistantCapabilities = { supportsImages: boolean, slashCommands: Array<SlashCommandInfo>, };

export type RemoteScope = { epoch: number, date: string, useMethods: boolean, };

export type HorizonUnit = "calendar_days" | "us_trading_days";

export type EntityKind = "journal_entry" | "journal_day" | "method" | "portfolio_plan" | "news" | "filing" | "event";

export type LinkRelation = "applies_method" | "ignores_method" | "supports" | "refutes" | "cites_evidence" | "transmits_event" | "supersedes" | "backs_allocation";

export type EntityLink = { id: string, fromKind: EntityKind, fromId: string, fromRev: number, toKind: EntityKind, toId: string, toRev: number, relation: LinkRelation, note: string, createdAt: string, };

export type CreateEntityLinkInput = { fromKind: EntityKind, fromId: string, fromRev: number, toKind: EntityKind, toId: string, toRev: number, relation: LinkRelation, note: string, };

export type EntityLinkQuery = { kind?: EntityKind | null, id?: string | null, relation?: LinkRelation | null, limit?: number | null, };

export type Kind = "profile" | "rule" | "experience";

export type ConstraintMode = "none" | "guidance" | "strict";

export type PolicyScope = "group" | "portfolio" | "research";

export type PolicyOp = "lte" | "gte" | "between" | "require";

export type PolicyMetric = "group.weight_pct" | "group.count" | "portfolio.ewma_volatility_pct" | "research.require_claim";

export type GroupFilterKey = "market" | "asset_class" | "currency" | "symbol";

export type RequiredClaimKind = "distribution" | "distribution_prob_100" | "condition_invalidation" | "condition_entry_limit" | "argument_bull" | "argument_bear";

export type PolicyClause = { id: string, label: string, enforcement: ConstraintMode, scope: PolicyScope, metric: PolicyMetric, op: PolicyOp, threshold?: number | null, thresholdMax?: number | null, filterKey?: GroupFilterKey | null, filterValue?: string | null, requiredClaimKind?: RequiredClaimKind | null, };

export type PortfolioConstraints = { mode: ConstraintMode, minCashWeightPct?: number | null, minPositionWeightPct?: number | null, maxPositionWeightPct?: number | null, maxHoldings?: number | null, maxNewPositions?: number | null, maxAdjustedPositions?: number | null, maxOneWayTurnoverPct?: number | null, maxWeightChangePctPoints?: number | null, };

export type Suggestion = { kind: Kind, title: string, body: string, quote: string, scope: string, };

export type Method = { id: string, revision: number, kind: Kind, title: string, body: string, group: string, tags: Array<string>, scope: string, quote: string, enabled: boolean, constraints?: PortfolioConstraints | null, clauses: Array<PolicyClause>, updatedAt: string, };

export type ResearchProtocol = { enabled: boolean, customPrompt: string, defaultPrompt: string, effectivePrompt: string, isCustom: boolean, updatedAt: string, };

export type Stance = "holding" | "focused" | "watching" | "abandoned";

export type ResearchDirection = "bullish" | "bearish" | "neutral" | "no_consensus";

export type Conviction = "high" | "medium" | "low";

export type PricedInStatus = "not_priced" | "partial" | "mostly_priced" | "overpriced" | "unclear";

export type ArgumentSide = "bull" | "bear" | "dissent" | "alternative";

export type ClaimAuthor = "user" | "agent" | "external";

export type ConditionRole = "invalidation" | "entry_limit" | "breakout_trigger" | "review_trigger" | "premise";

export type ConditionStatus = "pending" | "triggered" | "expired" | "confirmed" | "refuted";

export type PredicateOp = "lte" | "gte" | "lt" | "gt";

export type ScenarioOutcome = { label: string, value: number, probabilityPct?: number | null, assumptions: Array<string>, };

export type ResearchClaim = { "kind": "distribution", id: string, metric: string, role: string, horizonDays?: number | null, horizonUnit: HorizonUnit, targetDate: string, calendarVersion: string, outcomes: Array<ScenarioOutcome>, comparabilityKey: string, } | { "kind": "condition", id: string, role: ConditionRole, statement: string, metric?: string | null, op?: PredicateOp | null, threshold?: number | null, validUntil: string, fillProbabilityPct?: number | null, status: ConditionStatus, } | { "kind": "argument", id: string, side: ArgumentSide, author: ClaimAuthor, pricedIn?: PricedInStatus | null, statement: string, sourceUrl: string, };

export type MethodLinkInput = { methodId: string, methodRevision: number, relation: LinkRelation, note: string, };

export type ReviewVerdict = "keep" | "revise" | "reopen" | "defer";

export type CatalystKind = "upcoming" | "past";

export type EvidenceStatus = "support" | "mixed" | "against";

export type JournalCatalyst = { title: string, date: string, publishedDate: string, kind: CatalystKind, note: string, sourceUrl: string, };

export type JournalEntry = { id: string, revision: number, symbol: string, companyName: string, sessionDate: string, stance: Stance, previousStance?: Stance | null, direction?: ResearchDirection | null, conviction?: Conviction | null, anchorPrice?: number | null, anchorObservedAt: string, anchorChangePct?: number | null, targetBear?: number | null, targetBase?: number | null, targetBull?: number | null, targetHorizonDays?: number | null, targetHorizonUnit: HorizonUnit, targetDate: string, targetCalendarVersion: string, summary: string, analysis: string, invalidation: string, reviewDate: string, reviewNote: string, catalysts: Array<JournalCatalyst>, claims: Array<ResearchClaim>, tags: Array<string>, reviewVerdict?: ReviewVerdict | null, sourceQuote: string, updatedAt: string, };

export type SharedEvent = { id: string, category: string, title: string, date: string, publishedDate: string, impact: string, sourceUrl: string, };

export type MacroJudgment = { title: string, rationale: string, evidence: EvidenceStatus, };

export type JournalDay = { sessionDate: string, revision: number, headline: string, marketNote: string, sharedEvents: Array<SharedEvent>, macroJudgments: Array<MacroJudgment>, updatedAt: string, };

export type JournalTicker = { symbol: string, companyName: string, pe?: number | null, forwardPe?: number | null, weightPct?: number | null, nextCatalyst: string, updatedAt: string, };

export type JournalHolding = { symbol: string, broker: string, accountCount: number, quantity: number, currency: string, marketValue?: number | null, weightPct?: number | null, unrealizedPnl?: number | null, unrealizedPnlPct?: number | null, asOf: string, };

export type HistoricalHoldingStatus = "held" | "cleared" | "not_held";

export type HistoricalHoldingCoverage = "full" | "partial";

export type HistoricalHolding = { status: HistoricalHoldingStatus, asOf: string, earliestAsOf: string, coverage: HistoricalHoldingCoverage, coveredAccounts: number, totalAccounts: number, broker: string, quantity?: number | null, weightPct?: number | null, unrealizedPnlPct?: number | null, };

export type RealizationStatus = "pending" | "matured" | "missing_price";

export type RealizationTier = "bear" | "base" | "bull";

export type ClaimRealization = { claimId: string, role: string, metric: string, comparabilityKey: string, status: RealizationStatus, targetDate: string, daysRemaining?: number | null, realizedDate?: string | null, realizedValue?: number | null, realizedReturnPct?: number | null, nearestOutcome?: string | null, };

export type ConditionEvalStatus = "pending" | "triggered" | "expired" | "confirmed" | "refuted" | "missing_price";

export type ConditionEvaluation = { claimId: string, role: ConditionRole, statement: string, status: ConditionEvalStatus, validUntil: string, metric?: string | null, op?: PredicateOp | null, threshold?: number | null, triggerDate?: string | null, triggerValue?: number | null, priceBasis?: string | null, daysRemaining?: number | null, };

export type JournalRealization = { status: RealizationStatus, targetDate: string, horizonDays?: number | null, horizonUnit: HorizonUnit, comparabilityKey: string, daysRemaining?: number | null, anchorPrice?: number | null, realizedDate?: string | null, realizedPrice?: number | null, realizedReturnPct?: number | null, nearestTier?: RealizationTier | null, claimRealizations: Array<ClaimRealization>, conditionEvaluations: Array<ConditionEvaluation>, };

export type StalenessReason = "method_updated" | "new_filing" | "price_move";

export type EntryStaleness = { entryId: string, symbol: string, reasons: Array<StalenessReason>, priceMovePct?: number | null, latestFilingDate?: string | null, latestMethodUpdatedAt?: string | null, };

export type JournalBundle = { asOfDate: string, entries: Array<JournalEntry>, days: Array<JournalDay>, tickers: Array<JournalTicker>, holdings: Array<JournalHolding>, historicalHoldings: { [key in string]: HistoricalHolding }, everHeldSymbols: Array<string>, realizations: { [key in string]: JournalRealization }, comparabilityKeys: { [key in string]: string }, staleEntries: { [key in string]: EntryStaleness }, staleUncheckedSymbols: Array<string>, reviewDueIds: Array<string>, links: Array<EntityLink>, };

export type JournalProposal = { symbol: string, companyName?: string, sessionDate: string, stance: Stance, direction?: ResearchDirection | null, conviction?: Conviction | null, anchorPrice?: number | null, anchorObservedAt?: string, anchorChangePct?: number | null, targetBear?: number | null, targetBase?: number | null, targetBull?: number | null, targetHorizonDays?: number | null, targetHorizonUnit: HorizonUnit, targetDate?: string, targetCalendarVersion?: string, summary: string, analysis?: string, invalidation?: string, reviewDate?: string, reviewNote?: string, claims: Array<ResearchClaim>, methodLinks: Array<MethodLinkInput>, quote?: string, };

export type JournalDayProposal = { sessionDate: string, headline: string, marketNote: string, sharedEvents: Array<SharedEvent>, macroJudgments: Array<MacroJudgment>, };

export type CustomFeed = { id: string, name: string, url: string, enabled: boolean, };

export type NewsStory = { id: string, title: string, summary: string, publisher: string, link: string, publishedAt: string, symbols: Array<string>, provider: string, saved: boolean, };

export type NewsStatus = { finnhubConfigured: boolean, feeds: Array<CustomFeed>, saved: Array<NewsStory>, };

export type NewsBatch = { stories: Array<NewsStory>, fetchedAt: string, sourcesUsed: Array<string>, warning?: string | null, };

export type NewsTranslationEntry = { id: string, title: string, summary: string, };

export type NewsTranslateOutput = { locale: string, engine: string, translations: Array<NewsTranslationEntry>, warning?: string | null, };

export type Broker = "ibkr" | "futu" | "robinhood" | "longbridge" | "alpaca" | "schwab" | "tiger" | "public" | "other";

export type PlanAllocation = { symbol: string, targetWeightPct: number, rationale: string, entryId?: string | null, entryRevision?: number | null, };

export type PlanDiffRow = { symbol: string, previousTargetWeightPct?: number | null, currentWeightPct: number, targetWeightPct: number, targetDeltaPp?: number | null, allocationGapPp: number, action: string, rationale: string, baseScenarioReturnPct?: number | null, currentContributionPct?: number | null, proposedContributionPct?: number | null, };

export type ScenarioBridge = { comparable: boolean, comparabilityKey?: string | null, currentBaseReturnPct?: number | null, proposedBaseReturnPct?: number | null, deltaPp?: number | null, fundingSourceBaseReturnPct?: number | null, fundedTargetBaseReturnPct?: number | null, fundingSpreadPp?: number | null, missingSymbols: Array<string>, };

export type PortfolioPlan = { id: string, revision: number, accountScope: string, title: string, baseAsOf: string, contextFingerprint: string, cashTargetWeightPct: number, allocations: Array<PlanAllocation>, rationale: string, currentVolatilityPct?: number | null, proposedVolatilityPct?: number | null, volatilityDeltaPp?: number | null, policyMode: ConstraintMode, policyPassed: boolean, policyViolations: Array<string>, status: string, createdAt: string, };

export type PortfolioPlanComparison = { plan: PortfolioPlan, asOf: string, previousPlanRevision?: number | null, rows: Array<PlanDiffRow>, scenarioBridge: ScenarioBridge, };

export type PortfolioPlanProposal = { title: string, accountScope: string, broker?: Broker | null, accountId?: string | null, baseAsOf: string, contextFingerprint: string, cashTargetWeightPct: number, allocations: Array<PlanAllocation>, rationale: string, rows: Array<PlanDiffRow>, previousPlanId?: string | null, previousPlanRevision?: number | null, currentVolatilityPct?: number | null, proposedVolatilityPct?: number | null, volatilityDeltaPp?: number | null, riskIssues: Array<string>, policyMode: ConstraintMode, policyPassed: boolean, policyViolations: Array<string>, scenarioBridge: ScenarioBridge, };

export type PortfolioDiffAdded = { symbol: string, name: string, assetClass: string, currency: string, quantity: number, marketValue?: number | null, weightPct?: number | null, };

export type PortfolioDiffRemoved = { symbol: string, name: string, assetClass: string, currency: string, previousQuantity: number, previousMarketValue?: number | null, };

export type PortfolioDiffChanged = { symbol: string, name: string, assetClass: string, currency: string, previousQuantity: number, quantity: number, quantityDelta: number, marketValue?: number | null, };

export type PortfolioHoldingSummary = { symbol: string, name: string, assetClass: string, market: string, currency: string, quantity: number, avgCost?: number | null, marketPrice?: number | null, marketValue?: number | null, unrealizedPnl?: number | null, unrealizedPnlPct?: number | null, weightPct?: number | null, };

export type PortfolioCashSummary = { currency: string, amount: number, baseEquivalent?: number | null, };

export type PortfolioSummary = { netLiquidation?: number | null, totalCash?: number | null, marketValue?: number | null, unrealizedPnl?: number | null, realizedPnl?: number | null, dayPnl?: number | null, buyingPower?: number | null, twrPct?: number | null, positionsCount: number, netLiquidationDelta?: number | null, totalCashDelta?: number | null, };

export type PortfolioDiff = { addedCount: number, removedCount: number, changedCount: number, unchangedCount: number, added: Array<PortfolioDiffAdded>, removed: Array<PortfolioDiffRemoved>, changed: Array<PortfolioDiffChanged>, };

export type PortfolioReceipt = { saved: boolean, batchId: string, accountKey: string, broker: string, accountId: string, accountName: string, accountType: string, baseCurrency: string, asOf: string, observedAt: string, isInitialSync: boolean, summary: PortfolioSummary, diff: PortfolioDiff, cashBalances: Array<PortfolioCashSummary>, topHoldings: Array<PortfolioHoldingSummary>, };
