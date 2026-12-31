// AUTO-GENERATED from Rust IPC types via `ts-rs` — DO NOT EDIT MANUALLY.
// Regenerate with:
// UPDATE_IPC_TYPES=1 cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml ipc_generated_types_are_up_to_date

export type TableInput = { name: string, url: string, path: string, };

export type McpInput = { name: string, url: string, authHeader: string, };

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

export type Kind = "profile" | "rule" | "experience";

export type ConstraintMode = "none" | "guidance" | "strict";

export type PortfolioConstraints = { mode: ConstraintMode, minPositionWeightPct?: number | null, maxPositionWeightPct?: number | null, maxHoldings?: number | null, maxNewPositions?: number | null, maxAdjustedPositions?: number | null, maxOneWayTurnoverPct?: number | null, maxWeightChangePctPoints?: number | null, };

export type Suggestion = { kind: Kind, title: string, body: string, quote: string, scope: string, };

export type Method = { id: string, revision: number, kind: Kind, title: string, body: string, group: string, tags: Array<string>, scope: string, quote: string, enabled: boolean, constraints?: PortfolioConstraints | null, updatedAt: string, };

export type Stance = "holding" | "focused" | "watching" | "abandoned";

export type Conviction = "high" | "medium" | "low";

export type ReviewVerdict = "keep" | "revise" | "reopen" | "defer";

export type CatalystKind = "upcoming" | "past";

export type EvidenceStatus = "support" | "mixed" | "against";

export type JournalCatalyst = { title: string, date: string, kind: CatalystKind, note: string, };

export type JournalEntry = { id: string, revision: number, symbol: string, companyName: string, sessionDate: string, stance: Stance, previousStance?: Stance | null, conviction: Conviction, anchorPrice?: number | null, anchorChangePct?: number | null, targetBear?: number | null, targetBase?: number | null, targetBull?: number | null, targetHorizonDays?: number | null, targetDate: string, summary: string, analysis: string, invalidation: string, reviewDate: string, reviewNote: string, catalysts: Array<JournalCatalyst>, tags: Array<string>, reviewVerdict?: ReviewVerdict | null, sourceQuote: string, updatedAt: string, };

export type SharedEvent = { category: string, title: string, date: string, impact: string, };

export type MacroJudgment = { title: string, rationale: string, evidence: EvidenceStatus, };

export type JournalDay = { sessionDate: string, headline: string, marketNote: string, sharedEvents: Array<SharedEvent>, macroJudgments: Array<MacroJudgment>, updatedAt: string, };

export type JournalTicker = { symbol: string, companyName: string, pe?: number | null, forwardPe?: number | null, weightPct?: number | null, nextCatalyst: string, updatedAt: string, };

export type JournalHolding = { symbol: string, broker: string, accountCount: number, quantity: number, currency: string, marketValue?: number | null, weightPct?: number | null, unrealizedPnl?: number | null, unrealizedPnlPct?: number | null, asOf: string, };

export type RealizationStatus = "pending" | "matured" | "missing_price";

export type RealizationTier = "bear" | "base" | "bull";

export type JournalRealization = { status: RealizationStatus, targetDate: string, horizonDays?: number | null, daysRemaining?: number | null, anchorPrice?: number | null, realizedDate?: string | null, realizedPrice?: number | null, realizedReturnPct?: number | null, nearestTier?: RealizationTier | null, };

export type JournalBundle = { entries: Array<JournalEntry>, days: Array<JournalDay>, tickers: Array<JournalTicker>, holdings: Array<JournalHolding>, realizations: { [key in string]: JournalRealization }, };

export type JournalProposal = { symbol: string, companyName?: string, sessionDate: string, stance: Stance, conviction?: Conviction, anchorPrice?: number | null, anchorChangePct?: number | null, targetBear?: number | null, targetBase?: number | null, targetBull?: number | null, targetHorizonDays?: number | null, targetDate?: string, summary: string, analysis?: string, invalidation?: string, reviewDate?: string, reviewNote?: string, quote?: string, };

export type CustomFeed = { id: string, name: string, url: string, enabled: boolean, };

export type NewsStory = { id: string, title: string, summary: string, publisher: string, link: string, publishedAt: string, symbols: Array<string>, provider: string, saved: boolean, };

export type NewsStatus = { finnhubConfigured: boolean, feeds: Array<CustomFeed>, saved: Array<NewsStory>, };

export type NewsBatch = { stories: Array<NewsStory>, fetchedAt: string, sourcesUsed: Array<string>, warning?: string | null, };

export type NewsTranslationEntry = { id: string, title: string, summary: string, };

export type NewsTranslateOutput = { locale: string, engine: string, translations: Array<NewsTranslationEntry>, warning?: string | null, };

export type PortfolioDiffAdded = { symbol: string, name: string, assetClass: string, currency: string, quantity: number, marketValue?: number | null, weightPct?: number | null, };

export type PortfolioDiffRemoved = { symbol: string, name: string, assetClass: string, currency: string, previousQuantity: number, previousMarketValue?: number | null, };

export type PortfolioDiffChanged = { symbol: string, name: string, assetClass: string, currency: string, previousQuantity: number, quantity: number, quantityDelta: number, marketValue?: number | null, };

export type PortfolioHoldingSummary = { symbol: string, name: string, assetClass: string, market: string, currency: string, quantity: number, avgCost?: number | null, marketPrice?: number | null, marketValue?: number | null, unrealizedPnl?: number | null, unrealizedPnlPct?: number | null, weightPct?: number | null, };

export type PortfolioCashSummary = { currency: string, amount: number, baseEquivalent?: number | null, };

export type PortfolioSummary = { netLiquidation?: number | null, totalCash?: number | null, marketValue?: number | null, unrealizedPnl?: number | null, realizedPnl?: number | null, dayPnl?: number | null, buyingPower?: number | null, positionsCount: number, netLiquidationDelta?: number | null, totalCashDelta?: number | null, };

export type PortfolioDiff = { addedCount: number, removedCount: number, changedCount: number, unchangedCount: number, added: Array<PortfolioDiffAdded>, removed: Array<PortfolioDiffRemoved>, changed: Array<PortfolioDiffChanged>, };

export type PortfolioReceipt = { saved: boolean, batchId: string, accountKey: string, broker: string, accountId: string, accountName: string, accountType: string, baseCurrency: string, asOf: string, observedAt: string, isInitialSync: boolean, summary: PortfolioSummary, diff: PortfolioDiff, cashBalances: Array<PortfolioCashSummary>, topHoldings: Array<PortfolioHoldingSummary>, };
