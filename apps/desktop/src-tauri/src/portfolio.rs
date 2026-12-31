//! Brokerage portfolio warehouse: normalized account snapshots, latest multi-asset
//! holdings (equities, ETFs, options, funds, etc.), multi-currency cash balances,
//! automatic diff calculation against the previous sync, and atomic LIFO batch undo.
//!
//! Host security boundary: Traday never stores brokerage credentials, cookies, or OAuth
//! tokens. The user's local AI CLI reads balances/positions via its own authorized
//! brokerage MCP/Connector and calls `sync_portfolio` with structured snapshot data.
use crate::{
    calendar::{fingerprint_hex, us_eastern_today},
    links::{CreateEntityLinkInput, EntityKind, LinkRelation},
    methods::ConstraintMode,
    model::Result,
    portfolio_risk::{
        calculate_portfolio_risk, evaluate_constraints, evaluate_policy_clauses,
        PortfolioRiskReport, PositionWeight, ANNUALIZATION_FACTOR, DECAY_FACTOR, MIN_OBSERVATIONS,
        REBALANCE_COLUMNS, RISK_COLUMNS,
    },
    tools::{i18n_err, parse_validated, Caller, ConnectionSource, SourceTool, ToolSpec, SHARED},
    warehouse::Warehouse,
};
use chrono::{NaiveDate, Utc};
use rusqlite::{params, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Public columns exposed by `portfolio_holdings` view (excludes internal `batch_id`).
pub(crate) const PUBLIC_HOLDING_COLUMNS: &[&str] = &[
    "account_key",
    "position_key",
    "broker",
    "account_id",
    "symbol",
    "underlying",
    "name",
    "asset_class",
    "market",
    "currency",
    "quantity",
    "avg_cost",
    "market_price",
    "cost_basis",
    "market_value",
    "unrealized_pnl",
    "unrealized_pnl_pct",
    "day_pnl",
    "weight_pct",
    "expiry",
    "strike",
    "put_call",
    "as_of",
    "observed_at",
];

/// Public columns exposed by `portfolio_cash` view (excludes internal `batch_id`).
pub(crate) const PUBLIC_CASH_COLUMNS: &[&str] = &[
    "account_key",
    "currency",
    "broker",
    "account_id",
    "amount",
    "base_equivalent",
    "as_of",
    "observed_at",
];

/// Public columns exposed by `portfolio_snapshots` view (excludes internal `batch_id`).
pub(crate) const PUBLIC_SNAPSHOT_COLUMNS: &[&str] = &[
    "account_key",
    "as_of",
    "broker",
    "account_id",
    "account_name",
    "account_type",
    "base_currency",
    "net_liquidation",
    "total_cash",
    "market_value",
    "unrealized_pnl",
    "realized_pnl",
    "day_pnl",
    "buying_power",
    "positions_count",
    "source_provider",
    "notes",
    "observed_at",
];

/// Public columns exposed by `portfolio_plans` view.
pub(crate) const PUBLIC_PLAN_COLUMNS: &[&str] = &[
    "id",
    "revision",
    "account_scope",
    "title",
    "base_as_of",
    "context_fingerprint",
    "cash_target_weight_pct",
    "allocations_json",
    "rationale",
    "risk_snapshot_json",
    "policy_eval_json",
    "status",
    "created_at",
];

pub(crate) const PLAN_DIFF_COLUMNS: &[&str] = &[
    "symbol",
    "previous_target_weight_pct",
    "current_weight_pct",
    "target_weight_pct",
    "target_delta_pp",
    "allocation_gap_pp",
    "action",
    "rationale",
    "base_scenario_return_pct",
    "current_contribution_pct",
    "proposed_contribution_pct",
];

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub struct PlanAllocation {
    #[schemars(length(min = 1, max = 36))]
    pub symbol: String,
    #[schemars(range(min = 0.0, max = 100.0))]
    pub target_weight_pct: f64,
    #[serde(default)]
    #[schemars(length(max = 600))]
    pub rationale: String,
    #[serde(default)]
    #[schemars(length(max = 64))]
    pub entry_id: Option<String>,
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub entry_revision: Option<i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PlanDiffRow {
    pub symbol: String,
    pub previous_target_weight_pct: Option<f64>,
    pub current_weight_pct: f64,
    pub target_weight_pct: f64,
    pub target_delta_pp: Option<f64>,
    pub allocation_gap_pp: f64,
    pub action: String,
    pub rationale: String,
    pub base_scenario_return_pct: Option<f64>,
    pub current_contribution_pct: Option<f64>,
    pub proposed_contribution_pct: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct ScenarioBridge {
    pub comparable: bool,
    pub comparability_key: Option<String>,
    pub current_base_return_pct: Option<f64>,
    pub proposed_base_return_pct: Option<f64>,
    pub delta_pp: Option<f64>,
    pub missing_symbols: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PortfolioPlan {
    pub id: String,
    pub revision: i64,
    pub account_scope: String,
    pub title: String,
    pub base_as_of: String,
    pub context_fingerprint: String,
    pub cash_target_weight_pct: f64,
    pub allocations: Vec<PlanAllocation>,
    pub rationale: String,
    pub current_volatility_pct: Option<f64>,
    pub proposed_volatility_pct: Option<f64>,
    pub volatility_delta_pp: Option<f64>,
    pub policy_mode: ConstraintMode,
    pub policy_passed: bool,
    pub policy_violations: Vec<String>,
    pub status: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PortfolioPlanProposal {
    pub title: String,
    pub account_scope: String,
    pub broker: Option<Broker>,
    pub account_id: Option<String>,
    pub base_as_of: String,
    pub context_fingerprint: String,
    pub cash_target_weight_pct: f64,
    pub allocations: Vec<PlanAllocation>,
    pub rationale: String,
    pub rows: Vec<PlanDiffRow>,
    pub previous_plan_id: Option<String>,
    pub previous_plan_revision: Option<i64>,
    pub current_volatility_pct: Option<f64>,
    pub proposed_volatility_pct: Option<f64>,
    pub volatility_delta_pp: Option<f64>,
    pub risk_issues: Vec<String>,
    pub policy_mode: ConstraintMode,
    pub policy_passed: bool,
    pub policy_violations: Vec<String>,
    pub scenario_bridge: ScenarioBridge,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProposePortfolioPlanArgs {
    #[schemars(length(min = 1, max = 80))]
    title: String,
    #[serde(default)]
    broker: Option<Broker>,
    #[serde(default)]
    account_id: Option<String>,
    #[schemars(length(min = 8, max = 64))]
    context_fingerprint: String,
    #[schemars(range(min = 0.0, max = 100.0))]
    cash_target_weight_pct: f64,
    #[schemars(length(max = 100))]
    target_allocations: Vec<PlanAllocation>,
    #[schemars(length(min = 1, max = 1600))]
    rationale: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanDiffQueryArgs {
    #[serde(default)]
    broker: Option<Broker>,
    #[serde(default)]
    account_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum Broker {
    Ibkr,
    Futu,
    Robinhood,
    Longbridge,
    Alpaca,
    Schwab,
    Tiger,
    Public,
    Other,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AccountType {
    Cash,
    Margin,
    Ira,
    Paper,
    #[default]
    Other,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AssetClass {
    #[default]
    Equity,
    Etf,
    Option,
    Bond,
    Cash,
    Crypto,
    Fund,
    Other,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum MarketRegion {
    US,
    HK,
    CN,
    SG,
    JP,
    EU,
    #[serde(rename = "GLOBAL")]
    Global,
    #[default]
    #[serde(rename = "OTHER")]
    Other,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum PutCall {
    C,
    P,
}

fn enum_str<T: Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PortfolioDiffAdded {
    pub symbol: String,
    pub name: String,
    pub asset_class: String,
    pub currency: String,
    pub quantity: f64,
    pub market_value: Option<f64>,
    pub weight_pct: Option<f64>,
}

#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PortfolioDiffRemoved {
    pub symbol: String,
    pub name: String,
    pub asset_class: String,
    pub currency: String,
    pub previous_quantity: f64,
    pub previous_market_value: Option<f64>,
}

#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PortfolioDiffChanged {
    pub symbol: String,
    pub name: String,
    pub asset_class: String,
    pub currency: String,
    pub previous_quantity: f64,
    pub quantity: f64,
    pub quantity_delta: f64,
    pub market_value: Option<f64>,
}

#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PortfolioHoldingSummary {
    pub symbol: String,
    pub name: String,
    pub asset_class: String,
    pub market: String,
    pub currency: String,
    pub quantity: f64,
    pub avg_cost: Option<f64>,
    pub market_price: Option<f64>,
    pub market_value: Option<f64>,
    pub unrealized_pnl: Option<f64>,
    pub unrealized_pnl_pct: Option<f64>,
    pub weight_pct: Option<f64>,
}

#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PortfolioCashSummary {
    pub currency: String,
    pub amount: f64,
    pub base_equivalent: Option<f64>,
}

#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PortfolioSummary {
    pub net_liquidation: Option<f64>,
    pub total_cash: Option<f64>,
    pub market_value: Option<f64>,
    pub unrealized_pnl: Option<f64>,
    pub realized_pnl: Option<f64>,
    pub day_pnl: Option<f64>,
    pub buying_power: Option<f64>,
    pub positions_count: i64,
    pub net_liquidation_delta: Option<f64>,
    pub total_cash_delta: Option<f64>,
}

#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct PortfolioDiff {
    pub added_count: usize,
    pub removed_count: usize,
    pub changed_count: usize,
    pub unchanged_count: usize,
    pub added: Vec<PortfolioDiffAdded>,
    pub removed: Vec<PortfolioDiffRemoved>,
    pub changed: Vec<PortfolioDiffChanged>,
}

#[derive(Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct PortfolioReceipt {
    pub saved: bool,
    pub batch_id: String,
    pub account_key: String,
    pub broker: String,
    pub account_id: String,
    pub account_name: String,
    pub account_type: String,
    pub base_currency: String,
    pub as_of: String,
    pub observed_at: String,
    pub is_initial_sync: bool,
    pub summary: PortfolioSummary,
    pub diff: PortfolioDiff,
    pub cash_balances: Vec<PortfolioCashSummary>,
    pub top_holdings: Vec<PortfolioHoldingSummary>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CashBalanceInput {
    #[schemars(length(min = 3, max = 3), regex(pattern = r"^[A-Za-z]{3}$"))]
    pub currency: String,
    pub amount: f64,
    #[serde(default)]
    pub base_equivalent: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HoldingInput {
    #[schemars(length(min = 1, max = 36))]
    pub symbol: String,
    #[serde(default)]
    #[schemars(length(max = 36))]
    pub underlying: Option<String>,
    #[serde(default)]
    #[schemars(length(max = 120))]
    pub name: String,
    #[serde(default)]
    pub asset_class: AssetClass,
    #[serde(default)]
    pub market: MarketRegion,
    #[serde(default)]
    #[schemars(length(min = 3, max = 3), regex(pattern = r"^[A-Za-z]{3}$"))]
    pub currency: Option<String>,
    pub quantity: f64,
    #[serde(default)]
    pub avg_cost: Option<f64>,
    #[serde(default)]
    pub market_price: Option<f64>,
    #[serde(default)]
    pub cost_basis: Option<f64>,
    #[serde(default)]
    pub market_value: Option<f64>,
    #[serde(default)]
    pub unrealized_pnl: Option<f64>,
    #[serde(default)]
    pub unrealized_pnl_pct: Option<f64>,
    #[serde(default)]
    pub day_pnl: Option<f64>,
    #[serde(default)]
    pub weight_pct: Option<f64>,
    #[serde(default)]
    #[schemars(regex(pattern = r"^\d{4}-\d{2}-\d{2}"))]
    pub expiry: Option<String>,
    #[serde(default)]
    #[schemars(extend("exclusiveMinimum" = 0.0))]
    pub strike: Option<f64>,
    #[serde(default)]
    pub put_call: Option<PutCall>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SyncPortfolioInput {
    pub broker: Broker,
    #[serde(default)]
    #[schemars(length(max = 48))]
    pub account_id: String,
    #[serde(default)]
    #[schemars(length(max = 80))]
    pub account_name: String,
    #[serde(default)]
    pub account_type: AccountType,
    #[serde(default = "default_currency")]
    #[schemars(length(min = 3, max = 3), regex(pattern = r"^[A-Za-z]{3}$"))]
    pub base_currency: String,
    #[serde(default)]
    #[schemars(regex(pattern = r"^\d{4}-\d{2}-\d{2}"))]
    pub as_of: Option<String>,
    #[serde(default)]
    pub net_liquidation: Option<f64>,
    #[serde(default)]
    pub total_cash: Option<f64>,
    #[serde(default)]
    pub market_value: Option<f64>,
    #[serde(default)]
    pub unrealized_pnl: Option<f64>,
    #[serde(default)]
    pub realized_pnl: Option<f64>,
    #[serde(default)]
    pub day_pnl: Option<f64>,
    #[serde(default)]
    pub buying_power: Option<f64>,
    #[serde(default)]
    #[schemars(length(max = 24))]
    pub cash_balances: Vec<CashBalanceInput>,
    #[schemars(length(max = 500))]
    pub positions: Vec<HoldingInput>,
    #[serde(default)]
    #[schemars(length(max = 600))]
    pub notes: String,
}

fn default_currency() -> String {
    "USD".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredSnapshot {
    account_key: String,
    as_of: String,
    broker: String,
    account_id: String,
    account_name: String,
    account_type: String,
    base_currency: String,
    net_liquidation: Option<f64>,
    total_cash: Option<f64>,
    market_value: Option<f64>,
    unrealized_pnl: Option<f64>,
    realized_pnl: Option<f64>,
    day_pnl: Option<f64>,
    buying_power: Option<f64>,
    positions_count: i64,
    source_provider: String,
    notes: String,
    batch_id: String,
    observed_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredHolding {
    account_key: String,
    position_key: String,
    broker: String,
    account_id: String,
    symbol: String,
    underlying: String,
    name: String,
    asset_class: String,
    market: String,
    currency: String,
    quantity: f64,
    avg_cost: Option<f64>,
    market_price: Option<f64>,
    cost_basis: Option<f64>,
    market_value: Option<f64>,
    unrealized_pnl: Option<f64>,
    unrealized_pnl_pct: Option<f64>,
    day_pnl: Option<f64>,
    weight_pct: Option<f64>,
    expiry: Option<String>,
    strike: Option<f64>,
    put_call: Option<String>,
    as_of: String,
    batch_id: String,
    observed_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredCash {
    account_key: String,
    currency: String,
    broker: String,
    account_id: String,
    amount: f64,
    base_equivalent: Option<f64>,
    as_of: String,
    batch_id: String,
    observed_at: String,
}

#[derive(Serialize, Deserialize)]
struct PortfolioBatchSnapshot {
    written_as_of: String,
    prior_snapshot: Option<StoredSnapshot>,
    prior_holdings: Vec<StoredHolding>,
    prior_cash: Vec<StoredCash>,
}

pub fn propose_plan_tool_definition() -> ToolSpec {
    ToolSpec::agent::<ProposePortfolioPlanArgs>(
        "propose_portfolio_plan",
        "提交一份可持久化版本化的目标组合配置方案供用户确认（包含上期目标 vs 当前实盘 vs 本期目标三方对照、EWMA 波动率变化、可比口径 BASE 情景收益桥）。必须传入从 portfolio_holdings 或 portfolio_rebalance_check 读取到的最新 contextFingerprint（持仓或策略变动将拒收防陈旧），必须显式覆盖所有当前非零股票持仓（清仓写 0），股票目标权重 + 现金目标权重必须合计 100%，且严禁违反已启用的 strict 组合约束或 PolicyClause。仅供确认，不会直接落库或下单。",
    )
}

pub fn save_tool_definition() -> ToolSpec {
    ToolSpec::agent::<SyncPortfolioInput>(
        "sync_portfolio",
        "将从用户券商 MCP 或 Connector 只读获取的真实账户净值、多币种现金和当前持仓（股票/ETF/期权/基金等）标准化写入 Traday 本地持仓仓（portfolio_holdings、portfolio_cash、portfolio_snapshots），自动与上次同步对比新增/清仓/调仓差异，并生成可一键撤销的同步回执。请务必只传入券商返回的真实持仓数据，绝不编造数字，也不传递密码、Cookie 或 Token；必须显式传入 positions 数组，若某账号当前全部清仓请显式传空数组 []，数量为 0 的已平仓行会被自动忽略。",
    )
}

fn default_holdings_limit() -> usize {
    200
}
fn default_snapshots_limit() -> usize {
    90
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QueryHoldingsArgs {
    #[serde(default)]
    broker: Option<Broker>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    asset_class: Option<AssetClass>,
    #[serde(default = "default_holdings_limit")]
    #[schemars(range(min = 1, max = 500))]
    limit: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QuerySnapshotsArgs {
    #[serde(default)]
    broker: Option<Broker>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default = "default_snapshots_limit")]
    #[schemars(range(min = 1, max = 365))]
    limit: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PortfolioRiskArgs {
    #[serde(default)]
    broker: Option<Broker>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    #[schemars(length(max = 80))]
    positions: Vec<PositionWeight>,
    #[serde(default)]
    #[schemars(length(max = 80))]
    previous_positions: Vec<PositionWeight>,
    #[serde(default)]
    previous_volatility_pct: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TargetAllocationInput {
    #[schemars(length(min = 1, max = 36))]
    symbol: String,
    #[schemars(range(min = 0.0, max = 100.0))]
    target_weight_pct: f64,
    #[serde(default)]
    #[schemars(length(max = 600))]
    rationale: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RebalanceCheckArgs {
    #[serde(default)]
    broker: Option<Broker>,
    #[serde(default)]
    account_id: Option<String>,
    #[schemars(range(min = 0.0, max = 100.0))]
    cash_target_weight_pct: f64,
    #[schemars(length(max = 100))]
    target_allocations: Vec<TargetAllocationInput>,
    #[serde(default)]
    constraints: Option<crate::methods::PortfolioConstraints>,
}

pub fn source() -> ConnectionSource {
    ConnectionSource {
        id: "portfolio".into(),
        name: "持仓组合".into(),
        kind: "portfolio",
        external: true,
        summary: "本地券商持仓仓 · 多账户持仓、多币种现金与历史净值快照",
        probe: Value::Null,
        tools: vec![
            SourceTool::new(
                "portfolio_holdings",
                "读取本地已同步的券商最新持仓明细、账户净值汇总与多币种现金余额，支持按券商 broker、账号 accountId、标的 symbol 或资产类别 assetClass 筛选。",
                SHARED,
                json!({
                    "asOf": "date",
                    "accounts": [{
                        "account_key": "string", "broker": "string", "account_id": "string",
                        "account_name": "string", "base_currency": "string", "as_of": "date",
                        "net_liquidation": "number | null", "total_cash": "number | null",
                        "market_value": "number | null", "unrealized_pnl": "number | null",
                        "day_pnl": "number | null", "positions_count": "integer"
                    }],
                    "cashBalances": [{
                        "account_key": "string", "broker": "string", "currency": "string",
                        "amount": "number", "base_equivalent": "number | null"
                    }],
                    "columns": ["string"],
                    "rows": [{
                        "account_key": "string", "broker": "string", "account_id": "string",
                        "symbol": "string", "underlying": "string", "name": "string",
                        "asset_class": "string", "market": "string", "currency": "string",
                        "quantity": "number", "avg_cost": "number | null",
                        "market_price": "number | null", "cost_basis": "number | null",
                        "market_value": "number | null", "unrealized_pnl": "number | null",
                        "unrealized_pnl_pct": "number | null", "day_pnl": "number | null",
                        "weight_pct": "number | null", "expiry": "string | null",
                        "strike": "number | null", "put_call": "string | null",
                        "as_of": "date"
                    }],
                    "truncated": false
                }),
                |ctx, args: QueryHoldingsArgs| {
                    Box::pin(async move {
                        let broker = args.broker;
                        let account_id = args.account_id.clone();
                        let mut out = query_holdings(&ctx.sources.warehouse, args, ctx.caller)?;
                        if let Ok(fp) = portfolio_context_fingerprint(
                            &ctx.sources.warehouse,
                            ctx.sources.store.as_ref(),
                            broker,
                            account_id.as_deref(),
                        ) {
                            out["contextFingerprint"] = json!(fp);
                        }
                        Ok(out)
                    })
                },
            ),
            SourceTool::new(
                "portfolio_snapshots",
                "读取本地已同步的账户历史净值、现金与浮盈快照曲线（按日期升序排列），支持按 broker、accountId 筛选，适用于组合净值走势图与仓位变化复盘。",
                SHARED,
                json!({
                    "asOf": "date",
                    "columns": ["string"],
                    "rows": [{
                        "account_key": "string", "as_of": "date", "broker": "string",
                        "account_id": "string", "account_name": "string", "account_type": "string",
                        "base_currency": "string", "net_liquidation": "number | null",
                        "total_cash": "number | null", "market_value": "number | null",
                        "unrealized_pnl": "number | null", "realized_pnl": "number | null",
                        "day_pnl": "number | null", "buying_power": "number | null",
                        "positions_count": "integer"
                    }],
                    "truncated": false
                }),
                |ctx, args: QuerySnapshotsArgs| {
                    Box::pin(async move {
                        query_snapshots(&ctx.sources.warehouse, args, ctx.caller)
                    })
                },
            ),
            SourceTool::new(
                "portfolio_risk",
                "基于 EWMA 对数收益协方差矩阵（λ=0.94，至少 120 个共同交易日且 80% 仓位覆盖）计算当前持仓（或传入 positions）的组合年化波动率、单股边际风险贡献占比、两两相关性，并支持对照 previousPositions 拆解市场效应与调仓效应。数据不足时诚实返回 insufficient_data 与缺口说明，绝不编造数字。",
                SHARED,
                json!({
                    "asOf": "date",
                    "status": "available | insufficient_data",
                    "annualizedVolatilityPct": "number | null",
                    "observationCount": "integer",
                    "coveragePct": "number",
                    "dominantSymbol": "string | null",
                    "changePctPoint": "number | null",
                    "marketEffectPctPoint": "number | null",
                    "allocationEffectPctPoint": "number | null",
                    "correlations": [{"left": "string", "right": "string", "correlation": "number", "observations": "integer"}],
                    "issues": ["string"],
                    "columns": RISK_COLUMNS,
                    "rows": [{
                        "symbol": "string", "weight_pct": "number",
                        "annualized_contribution_pct": "number", "share_pct": "number",
                        "share_change_pct_point": "number | null"
                    }],
                    "truncated": false
                }),
                |ctx, args: PortfolioRiskArgs| {
                    Box::pin(async move {
                        let positions = if !args.positions.is_empty() {
                            args.positions
                        } else {
                            let current = current_position_weights(
                                &ctx.sources.warehouse,
                                args.broker,
                                args.account_id.as_deref(),
                            )?;
                            if !current.unweighted_symbols.is_empty()
                                || !current.unsupported_option_symbols.is_empty()
                            {
                                let risky_weight_pct = round2(
                                    current
                                        .weights
                                        .iter()
                                        .map(|p| p.weight_pct.abs())
                                        .sum::<f64>(),
                                );
                                let mut issues = Vec::new();
                                if !current.unweighted_symbols.is_empty() {
                                    issues.push(format!(
                                        "Portfolio weights are unavailable for active holding(s): {} (for example, multi-currency accounts without a common base NAV or missing market value). Filter by broker/accountId or pass explicit positions.",
                                        current.unweighted_symbols.join(", ")
                                    ));
                                }
                                if !current.unsupported_option_symbols.is_empty() {
                                    issues.push(format!(
                                        "Option position(s) are not supported by linear EWMA equity covariance: {}. Filter to an equity-only account or pass explicit positions.",
                                        current.unsupported_option_symbols.join(", ")
                                    ));
                                }
                                let report = PortfolioRiskReport {
                                    as_of_date: current
                                        .latest_as_of
                                        .unwrap_or_else(|| Utc::now().date_naive().to_string()),
                                    status: "insufficient_data",
                                    model: "EWMA_LOG_RETURN",
                                    decay_factor: DECAY_FACTOR,
                                    annualization_factor: ANNUALIZATION_FACTOR,
                                    minimum_observations: MIN_OBSERVATIONS,
                                    risky_weight_pct,
                                    coverage_pct: 0.0,
                                    issues,
                                    ..Default::default()
                                };
                                return Ok(report.into_tool_value());
                            }
                            current.weights
                        };
                        let prev = (!args.previous_positions.is_empty())
                            .then_some(args.previous_positions.as_slice());
                        let (closes, as_of) = load_risk_closes(
                            ctx.sources,
                            ctx.epoch,
                            positions
                                .iter()
                                .chain(prev.into_iter().flatten())
                                .map(|p| p.symbol.clone()),
                        )
                        .await;
                        let report = calculate_portfolio_risk(
                            &as_of,
                            &positions,
                            &closes,
                            prev,
                            args.previous_volatility_pct,
                        );
                        Ok(report.into_tool_value())
                    })
                },
            ),
            SourceTool::new(
                "portfolio_rebalance_check",
                "对照当前已同步持仓与用户投资画像中的结构化组合约束（最小/最大单股权重、持仓数、新建/调整数、单边换手上限、单股变化上限），评估目标配置方案（股票目标权重 + 现金目标权重 = 100%）的合规性、调仓明细，并对比调仓前后的 EWMA 组合年化波动率。严格限制（strict）下超限必须返回 passed=false 且不可自行豁免。",
                SHARED,
                json!({
                    "asOf": "date",
                    "mode": "none | guidance | strict",
                    "passed": "boolean",
                    "metrics": {
                        "holdings": "integer", "newPositions": "integer",
                        "adjustedPositions": "integer", "oneWayTurnoverPct": "number",
                        "largestWeightChangePctPoints": "number", "cashTargetWeightPct": "number"
                    },
                    "violations": ["string"],
                    "currentVolatilityPct": "number | null",
                    "proposedVolatilityPct": "number | null",
                    "volatilityDeltaPp": "number | null",
                    "riskIssues": ["string"],
                    "columns": REBALANCE_COLUMNS,
                    "rows": [{
                        "symbol": "string", "current_weight_pct": "number",
                        "target_weight_pct": "number", "weight_delta_pp": "number",
                        "action": "string", "rationale": "string"
                    }],
                    "truncated": false
                }),
                |ctx, args: RebalanceCheckArgs| {
                    Box::pin(async move {
                        let current = current_position_weights(
                            &ctx.sources.warehouse,
                            args.broker,
                            args.account_id.as_deref(),
                        )?;
                        if !current.unsupported_option_symbols.is_empty() {
                            return Err(i18n_err(
                                "error.portfolioUnsupportedOptionPositions",
                                json!({"symbols": current.unsupported_option_symbols.join(", ")}),
                            ));
                        }
                        if !current.unweighted_symbols.is_empty() {
                            return Err(i18n_err(
                                "error.portfolioWeightsUnavailable",
                                json!({"symbols": current.unweighted_symbols.join(", ")}),
                            ));
                        }
                        let policy_bundle = if let Some(store) = ctx.sources.store.as_ref() {
                            store.enabled_policy_bundle()?
                        } else {
                            Default::default()
                        };
                        let saved_constraints = if let Some(store) = ctx.sources.store.as_ref() {
                            store.profile_constraints()?
                        } else {
                            None
                        };
                        let saved_strict_list: Vec<&crate::methods::PortfolioConstraints> =
                            policy_bundle
                                .constraints
                                .iter()
                                .filter(|c| c.mode == ConstraintMode::Strict)
                                .collect();
                        let (constraints, had_override) = match args.constraints {
                            Some(override_c) => {
                                override_c.validate()?;
                                (override_c, true)
                            }
                            None => (saved_constraints.clone().unwrap_or_default(), false),
                        };
                        let targets: Vec<(String, f64, String)> = args
                            .target_allocations
                            .into_iter()
                            .map(|t| (t.symbol, t.target_weight_pct, t.rationale))
                            .collect();
                        let mut eval = evaluate_constraints(
                            &constraints,
                            &current.weights,
                            &targets,
                            args.cash_target_weight_pct,
                        )?;
                        // All saved enabled profile constraints (strict & guidance) apply and strict can never be waived.
                        for extra_c in &policy_bundle.constraints {
                            if !had_override && Some(extra_c) == saved_constraints.as_ref() {
                                continue;
                            }
                            if had_override && extra_c.mode != ConstraintMode::Strict {
                                continue;
                            }
                            let extra_eval = evaluate_constraints(
                                extra_c,
                                &current.weights,
                                &targets,
                                args.cash_target_weight_pct,
                            )?;
                            if extra_c.mode == ConstraintMode::Strict {
                                eval.mode = ConstraintMode::Strict;
                                eval.passed = eval.passed && extra_eval.passed;
                            }
                            for v in extra_eval.violations {
                                if !eval.violations.contains(&v) {
                                    eval.violations.push(v);
                                }
                            }
                        }
                        let proposed_weights: Vec<PositionWeight> = eval
                            .rows
                            .iter()
                            .filter(|r| r.target_weight_pct > 0.0)
                            .map(|r| PositionWeight {
                                symbol: r.symbol.clone(),
                                weight_pct: r.target_weight_pct,
                            })
                            .collect();
                        let (closes, as_of) = load_risk_closes(
                            ctx.sources,
                            ctx.epoch,
                            eval.rows.iter().map(|r| r.symbol.clone()),
                        )
                        .await;
                        let proposed_risk = calculate_portfolio_risk(
                            &as_of,
                            &proposed_weights,
                            &closes,
                            (!current.weights.is_empty()).then_some(current.weights.as_slice()),
                            None,
                        );
                        let symbol_attrs =
                            holding_attributes(&ctx.sources.warehouse, args.broker, args.account_id.as_deref())
                                .unwrap_or_default();
                        evaluate_policy_clauses(
                            &policy_bundle.clauses,
                            &mut eval,
                            &symbol_attrs,
                            proposed_risk.annualized_volatility_pct,
                        );
                        let fp = portfolio_context_fingerprint(
                            &ctx.sources.warehouse,
                            ctx.sources.store.as_ref(),
                            args.broker,
                            args.account_id.as_deref(),
                        )
                        .unwrap_or_default();
                        let mut out = json!({
                            "asOf": as_of,
                            "contextFingerprint": fp,
                            "mode": eval.mode,
                            "passed": eval.passed,
                            "constraints": constraints,
                            "metrics": eval.metrics,
                            "violations": eval.violations,
                            "currentVolatilityPct": proposed_risk.previous_annualized_volatility_pct,
                            "proposedVolatilityPct": proposed_risk.annualized_volatility_pct,
                            "volatilityDeltaPp": proposed_risk.allocation_effect_pct_point,
                            "riskStatus": proposed_risk.status,
                            "riskIssues": proposed_risk.issues,
                            "columns": REBALANCE_COLUMNS,
                            "rows": eval.rows,
                            "truncated": false
                        });
                        if had_override && !saved_strict_list.is_empty() {
                            out["savedStrictConstraints"] = json!(saved_strict_list[0]);
                        }
                        Ok(out)
                    })
                },
            ),
            SourceTool::new(
                "portfolio_plan_diff",
                "读取最新已保存的目标组合方案，与当前已同步实盘持仓及上一版目标进行三方对照（区分目标变动 target_delta_pp 与实盘配置差额 allocation_gap_pp），并按可比日记口径计算 BASE 情景收益桥。适用于 OpenUI 组合看板。",
                SHARED,
                json!({
                    "asOf": "date",
                    "hasPlan": "boolean",
                    "planId": "string | null",
                    "planRevision": "integer | null",
                    "title": "string | null",
                    "cashTargetWeightPct": "number | null",
                    "columns": PLAN_DIFF_COLUMNS,
                    "rows": [{
                        "symbol": "string",
                        "previous_target_weight_pct": "number | null",
                        "current_weight_pct": "number",
                        "target_weight_pct": "number",
                        "target_delta_pp": "number | null",
                        "allocation_gap_pp": "number",
                        "action": "string",
                        "rationale": "string",
                        "base_scenario_return_pct": "number | null",
                        "current_contribution_pct": "number | null",
                        "proposed_contribution_pct": "number | null"
                    }],
                    "truncated": false
                }),
                |ctx, args: PlanDiffQueryArgs| {
                    Box::pin(async move {
                        query_plan_diff(
                            &ctx.sources.warehouse,
                            ctx.sources.store.as_ref(),
                            args.broker,
                            args.account_id.as_deref(),
                        )
                    })
                },
            ),
        ],
    }
}

async fn load_risk_closes(
    sources: &crate::sources::Sources,
    epoch: u64,
    symbols: impl IntoIterator<Item = String>,
) -> (BTreeMap<String, BTreeMap<String, f64>>, String) {
    let syms: Vec<String> = symbols
        .into_iter()
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let closes = sources.closes_for_risk(&syms, epoch).await;
    let as_of = closes
        .values()
        .filter_map(|m| m.keys().last())
        .max()
        .cloned()
        .unwrap_or_else(|| Utc::now().date_naive().to_string());
    (closes, as_of)
}

/// Aggregates synced non-option holdings by symbol for read-only display in Investment Journal.
pub(crate) fn journal_holdings_summary(
    warehouse: &Warehouse,
) -> Result<Vec<crate::journal::JournalHolding>> {
    holdings_summary(warehouse, None, None)
}

fn holdings_summary(
    warehouse: &Warehouse,
    broker: Option<Broker>,
    account_id: Option<&str>,
) -> Result<Vec<crate::journal::JournalHolding>> {
    let broker_filter = broker.map(enum_str);
    let account_filter = trim_opt(account_id).map(str::to_owned);
    warehouse.with(|db| {
        let mut stmt = db.prepare(&format!(
            "SELECT {HOLDING_COLS}
             FROM _portfolio_holdings
             WHERE asset_class != 'option'
               AND (?1 IS NULL OR broker = ?1)
               AND (?2 IS NULL OR account_id = ?2)
             ORDER BY symbol ASC, account_key ASC"
        ))?;
        let holdings: Vec<StoredHolding> = stmt
            .query_map(params![broker_filter, account_filter], holding_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        if holdings.is_empty() {
            return Ok(Vec::new());
        }

        // Gather latest NAV per matching account (for multi-account weight aggregation).
        let mut s_stmt = db.prepare(
            "SELECT account_key, base_currency, net_liquidation
             FROM (
               SELECT account_key, base_currency, net_liquidation,
                      ROW_NUMBER() OVER (PARTITION BY account_key ORDER BY as_of DESC, observed_at DESC) AS rn
               FROM _portfolio_snapshots
               WHERE (?1 IS NULL OR broker = ?1)
                 AND (?2 IS NULL OR account_id = ?2)
             ) WHERE rn = 1",
        )?;
        let acct_navs: Vec<(String, String, Option<f64>)> = s_stmt
            .query_map(params![broker_filter, account_filter], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let single_currency_total_nav: Option<(String, f64)> = acct_navs
            .first()
            .filter(|(_, first_cur, _)| {
                acct_navs
                    .iter()
                    .all(|(_, c, nav)| c == first_cur && nav.is_some_and(|v| v > 0.0))
            })
            .map(|(_, first_cur, _)| {
                (
                    first_cur.clone(),
                    acct_navs.iter().filter_map(|(_, _, nav)| *nav).sum(),
                )
            });

        let mut by_sym: BTreeMap<String, Vec<StoredHolding>> = BTreeMap::new();
        for h in holdings {
            by_sym.entry(h.symbol.clone()).or_default().push(h);
        }

        let nav_weight = |cur: &str, mv: Option<f64>| -> Option<f64> {
            match (&single_currency_total_nav, mv) {
                (Some((nav_cur, total_nav)), Some(m)) if nav_cur == cur && *total_nav > 0.0 => {
                    Some(round2((m / total_nav) * 100.0))
                }
                _ => None,
            }
        };

        let mut out = Vec::with_capacity(by_sym.len());
        for (symbol, rows) in by_sym {
            let accounts: BTreeSet<&str> = rows.iter().map(|r| r.account_key.as_str()).collect();
            let brokers: BTreeSet<&str> = rows.iter().map(|r| r.broker.as_str()).collect();
            let broker = brokers.into_iter().collect::<Vec<_>>().join("+");
            let quantity: f64 = rows.iter().map(|r| r.quantity).sum();
            let as_of = rows
                .iter()
                .map(|r| r.as_of.as_str())
                .max()
                .unwrap_or("")
                .to_owned();
            let first_cur = rows[0].currency.clone();
            let same_cur = rows.iter().all(|r| r.currency == first_cur);

            let (market_value, unrealized_pnl, unrealized_pnl_pct, weight_pct) = if rows.len() == 1 {
                let r = &rows[0];
                let w = if acct_navs.len() <= 1 {
                    r.weight_pct
                } else {
                    nav_weight(&r.currency, r.market_value)
                };
                (r.market_value, r.unrealized_pnl, r.unrealized_pnl_pct, w)
            } else if same_cur {
                let mv = sum_if_complete(&rows, |r| r.market_value);
                let pnl = sum_if_complete(&rows, |r| r.unrealized_pnl);
                let cb = sum_if_complete(&rows, |r| r.cost_basis);
                let pnl_pct = match (pnl, cb) {
                    (Some(p), Some(c)) if c.abs() > 1e-6 => Some(round2((p / c.abs()) * 100.0)),
                    _ => None,
                };
                (mv, pnl, pnl_pct, nav_weight(&first_cur, mv))
            } else {
                (None, None, None, None)
            };

            out.push(crate::journal::JournalHolding {
                symbol,
                broker,
                account_count: accounts.len() as u32,
                quantity,
                currency: if same_cur { first_cur } else { "MULTI".into() },
                market_value,
                weight_pct,
                unrealized_pnl,
                unrealized_pnl_pct,
                as_of,
            });
        }
        Ok(out)
    })
}

struct CurrentWeights {
    weights: Vec<PositionWeight>,
    unweighted_symbols: Vec<String>,
    unsupported_option_symbols: Vec<String>,
    latest_as_of: Option<String>,
}

fn current_position_weights(
    warehouse: &Warehouse,
    broker: Option<Broker>,
    account_id: Option<&str>,
) -> Result<CurrentWeights> {
    let mut weights = Vec::new();
    let mut unweighted_symbols = Vec::new();
    let mut latest_as_of: Option<String> = None;
    for h in holdings_summary(warehouse, broker, account_id)? {
        if h.quantity.abs() <= QTY_EPSILON {
            continue;
        }
        if !h.as_of.is_empty()
            && latest_as_of
                .as_deref()
                .is_none_or(|cur| h.as_of.as_str() > cur)
        {
            latest_as_of = Some(h.as_of.clone());
        }
        match h.weight_pct {
            Some(w) if w.is_finite() && w.abs() > 0.0 => weights.push(PositionWeight {
                symbol: h.symbol,
                weight_pct: round2(w),
            }),
            _ => unweighted_symbols.push(h.symbol),
        }
    }
    let broker_filter = broker.map(enum_str);
    let account_filter = trim_opt(account_id).map(str::to_owned);
    let option_rows: Vec<(String, String)> = warehouse.with(|db| {
        let mut stmt = db.prepare(
            "SELECT symbol, MAX(as_of)
             FROM _portfolio_holdings
             WHERE asset_class = 'option'
               AND ABS(quantity) > ?1
               AND (?2 IS NULL OR broker = ?2)
               AND (?3 IS NULL OR account_id = ?3)
             GROUP BY symbol
             ORDER BY symbol ASC",
        )?;
        let rows = stmt
            .query_map(params![QTY_EPSILON, broker_filter, account_filter], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    })?;
    let mut unsupported_option_symbols = Vec::with_capacity(option_rows.len());
    for (sym, as_of) in option_rows {
        if !as_of.is_empty()
            && latest_as_of
                .as_deref()
                .is_none_or(|cur| as_of.as_str() > cur)
        {
            latest_as_of = Some(as_of);
        }
        unsupported_option_symbols.push(sym);
    }
    Ok(CurrentWeights {
        weights,
        unweighted_symbols,
        unsupported_option_symbols,
        latest_as_of,
    })
}

const HOLDING_COLS: &str = "account_key, position_key, broker, account_id, symbol, underlying, name, asset_class, market, currency, quantity, avg_cost, market_price, cost_basis, market_value, unrealized_pnl, unrealized_pnl_pct, day_pnl, weight_pct, expiry, strike, put_call, as_of, batch_id, observed_at";
const SNAPSHOT_COLS: &str = "account_key, as_of, broker, account_id, account_name, account_type, base_currency, net_liquidation, total_cash, market_value, unrealized_pnl, realized_pnl, day_pnl, buying_power, positions_count, source_provider, notes, batch_id, observed_at";
const CASH_COLS: &str = "account_key, currency, broker, account_id, amount, base_equivalent, as_of, batch_id, observed_at";

const QTY_EPSILON: f64 = 1e-9;

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn trim_opt(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|s| !s.is_empty())
}

fn finite_opt(v: Option<f64>, field: &str) -> Result<Option<f64>> {
    match v {
        None => Ok(None),
        Some(n) if n.is_finite() => Ok(Some(n)),
        Some(_) => Err(i18n_err(
            "error.portfolioInvalidNumber",
            json!({"field": field}),
        )),
    }
}

fn sum_if_complete<T>(items: &[T], get: impl Fn(&T) -> Option<f64>) -> Option<f64> {
    if items.is_empty() {
        return None;
    }
    items.iter().map(get).sum::<Option<f64>>().map(round2)
}

fn delta_opt(curr: Option<f64>, prev: Option<f64>) -> Option<f64> {
    Some(round2(curr? - prev?))
}

fn public_json<T: Serialize>(v: &T, omit: &[&str]) -> Value {
    let mut obj = serde_json::to_value(v).unwrap_or_else(|_| json!({}));
    if let Some(map) = obj.as_object_mut() {
        for key in omit {
            map.remove(*key);
        }
    }
    obj
}

fn normalize_account_id(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok("default".into());
    }
    if trimmed.chars().any(char::is_control) || trimmed.to_ascii_lowercase().contains("bearer ") {
        return Err("error.portfolioInvalidAccountId".into());
    }
    Ok(trimmed.to_owned())
}

fn normalize_date(raw: Option<&str>, field: &str) -> Result<String> {
    let today = Utc::now().date_naive();
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(today.to_string());
    };
    let prefix = s.get(..10).unwrap_or(s);
    let parsed = NaiveDate::parse_from_str(prefix, "%Y-%m-%d").map_err(|_| {
        i18n_err(
            "error.portfolioInvalidDate",
            json!({"field": field, "value": s}),
        )
    })?;
    if parsed > today + chrono::Days::new(2) {
        return Err(i18n_err(
            "error.portfolioFutureDate",
            json!({"field": field, "date": parsed.to_string()}),
        ));
    }
    Ok(parsed.to_string())
}

fn normalize_symbol(raw: &str) -> Result<String> {
    let sym = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    if sym.is_empty() || sym.chars().any(char::is_control) {
        return Err(i18n_err(
            "error.portfolioInvalidSymbol",
            json!({"value": raw}),
        ));
    }
    Ok(sym)
}

fn build_position_key(
    symbol: &str,
    asset_class: AssetClass,
    market: MarketRegion,
    currency: &str,
    expiry: Option<&str>,
    strike: Option<f64>,
    put_call: Option<PutCall>,
) -> String {
    let class = enum_str(asset_class);
    let market_str = enum_str(market);
    if asset_class == AssetClass::Option {
        let strike_str = strike
            .map(|s| format!("{:.4}", round4(s)))
            .unwrap_or_default();
        format!(
            "{}|{}|{}|{}|{}|{}|{}",
            symbol,
            class,
            market_str,
            currency,
            expiry.unwrap_or(""),
            strike_str,
            put_call.map(enum_str).unwrap_or_default(),
        )
    } else {
        format!("{symbol}|{class}|{market_str}|{currency}")
    }
}

pub fn sync_batch(warehouse: &Warehouse, args: Value, reported_by: &str) -> Result<Value> {
    let input: SyncPortfolioInput = crate::tools::parse_validated(args)?;
    let broker = enum_str(input.broker);
    let account_id = normalize_account_id(&input.account_id)?;
    let account_key = format!("{broker}:{account_id}");
    let account_name = if input.account_name.trim().is_empty() {
        if account_id == "default" {
            broker.to_ascii_uppercase()
        } else {
            format!("{} ({account_id})", broker.to_ascii_uppercase())
        }
    } else {
        input.account_name.trim().to_owned()
    };
    let base_currency = input.base_currency.to_ascii_uppercase();
    let as_of = normalize_date(input.as_of.as_deref(), "asOf")?;
    let observed_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let batch_id = uuid::Uuid::new_v4().to_string();

    let net_liquidation = finite_opt(input.net_liquidation, "netLiquidation")?;
    let mut total_cash = finite_opt(input.total_cash, "totalCash")?;
    let mut market_value = finite_opt(input.market_value, "marketValue")?;
    let mut unrealized_pnl = finite_opt(input.unrealized_pnl, "unrealizedPnl")?;
    let realized_pnl = finite_opt(input.realized_pnl, "realizedPnl")?;
    let mut day_pnl = finite_opt(input.day_pnl, "dayPnl")?;
    let buying_power = finite_opt(input.buying_power, "buyingPower")?;

    // Normalize multi-currency cash balances.
    let mut cash_by_cur: BTreeMap<String, StoredCash> = BTreeMap::new();
    for entry in input.cash_balances {
        let currency = entry.currency.to_ascii_uppercase();
        if !entry.amount.is_finite() {
            return Err(i18n_err(
                "error.portfolioInvalidCash",
                json!({"currency": currency}),
            ));
        }
        let base_equivalent = finite_opt(entry.base_equivalent, "cashBalances.baseEquivalent")?
            .or_else(|| (currency == base_currency).then_some(entry.amount));
        cash_by_cur.insert(
            currency.clone(),
            StoredCash {
                account_key: account_key.clone(),
                currency,
                broker: broker.clone(),
                account_id: account_id.clone(),
                amount: round2(entry.amount),
                base_equivalent: base_equivalent.map(round2),
                as_of: as_of.clone(),
                batch_id: batch_id.clone(),
                observed_at: observed_at.clone(),
            },
        );
    }
    let prepared_cash: Vec<StoredCash> = cash_by_cur.into_values().collect();
    if total_cash.is_none() {
        total_cash = sum_if_complete(&prepared_cash, |c| c.base_equivalent);
    }
    let prepared_cash = if prepared_cash.is_empty() {
        total_cash
            .map(|cash| {
                vec![StoredCash {
                    account_key: account_key.clone(),
                    currency: base_currency.clone(),
                    broker: broker.clone(),
                    account_id: account_id.clone(),
                    amount: round2(cash),
                    base_equivalent: Some(round2(cash)),
                    as_of: as_of.clone(),
                    batch_id: batch_id.clone(),
                    observed_at: observed_at.clone(),
                }]
            })
            .unwrap_or_default()
    } else {
        prepared_cash
    };

    // Normalize holdings (skip closed exact-zero positions cleanly).
    let mut prepared_holdings: Vec<StoredHolding> = Vec::with_capacity(input.positions.len());
    let mut seen_keys = BTreeSet::new();
    for pos in input.positions {
        if !pos.quantity.is_finite() {
            return Err(i18n_err(
                "error.portfolioInvalidQuantity",
                json!({"symbol": pos.symbol}),
            ));
        }
        if pos.quantity.abs() < QTY_EPSILON {
            continue;
        }
        let symbol = normalize_symbol(&pos.symbol)?;
        let underlying = match trim_opt(pos.underlying.as_deref()) {
            Some(u) => normalize_symbol(u)?,
            None => symbol.clone(),
        };
        let currency = pos
            .currency
            .as_deref()
            .map(str::to_ascii_uppercase)
            .unwrap_or_else(|| base_currency.clone());
        let market = pos.market;
        let expiry = match trim_opt(pos.expiry.as_deref()) {
            Some(e) => {
                let prefix = e.get(..10).unwrap_or(e);
                let parsed = NaiveDate::parse_from_str(prefix, "%Y-%m-%d").map_err(|_| {
                    i18n_err("error.portfolioInvalidExpiry", json!({"symbol": symbol}))
                })?;
                Some(parsed.to_string())
            }
            None => None,
        };
        let strike = finite_opt(pos.strike, "positions.strike")?;
        if pos.asset_class != AssetClass::Option
            && (expiry.is_some() || strike.is_some() || pos.put_call.is_some())
        {
            return Err(i18n_err(
                "error.portfolioOptionClassRequired",
                json!({"symbol": symbol}),
            ));
        }

        let position_key = build_position_key(
            &symbol,
            pos.asset_class,
            market,
            &currency,
            expiry.as_deref(),
            strike,
            pos.put_call,
        );
        if !seen_keys.insert(position_key.clone()) {
            return Err(i18n_err(
                "error.portfolioDuplicatePosition",
                json!({"symbol": symbol, "key": position_key}),
            ));
        }

        let avg_cost = finite_opt(pos.avg_cost, "positions.avgCost")?;
        let market_price = finite_opt(pos.market_price, "positions.marketPrice")?;
        let is_option = pos.asset_class == AssetClass::Option;

        let cost_basis = finite_opt(pos.cost_basis, "positions.costBasis")?.or_else(|| {
            if !is_option {
                avg_cost.map(|c| round2(pos.quantity * c))
            } else {
                None
            }
        });
        let h_market_value = finite_opt(pos.market_value, "positions.marketValue")?.or_else(|| {
            if !is_option {
                market_price.map(|p| round2(pos.quantity * p))
            } else {
                None
            }
        });
        let h_unrealized_pnl =
            finite_opt(pos.unrealized_pnl, "positions.unrealizedPnl")?.or_else(|| {
                match (h_market_value, cost_basis) {
                    (Some(mv), Some(cb)) => Some(round2(mv - cb)),
                    _ => None,
                }
            });
        let h_unrealized_pnl_pct =
            finite_opt(pos.unrealized_pnl_pct, "positions.unrealizedPnlPct")?.or_else(|| {
                match (h_unrealized_pnl, cost_basis) {
                    (Some(pnl), Some(cb)) if cb.abs() > 1e-6 => {
                        Some(round2((pnl / cb.abs()) * 100.0))
                    }
                    _ => None,
                }
            });
        let h_day_pnl = finite_opt(pos.day_pnl, "positions.dayPnl")?;
        let h_weight_pct = finite_opt(pos.weight_pct, "positions.weightPct")?;

        prepared_holdings.push(StoredHolding {
            account_key: account_key.clone(),
            position_key,
            broker: broker.clone(),
            account_id: account_id.clone(),
            symbol,
            underlying,
            name: pos.name.trim().to_owned(),
            asset_class: enum_str(pos.asset_class),
            market: enum_str(market),
            currency,
            quantity: pos.quantity,
            avg_cost,
            market_price,
            cost_basis: cost_basis.map(round2),
            market_value: h_market_value.map(round2),
            unrealized_pnl: h_unrealized_pnl.map(round2),
            unrealized_pnl_pct: h_unrealized_pnl_pct.map(round2),
            day_pnl: h_day_pnl.map(round2),
            weight_pct: h_weight_pct.map(round2),
            expiry,
            strike: strike.map(round4),
            put_call: pos.put_call.map(enum_str),
            as_of: as_of.clone(),
            batch_id: batch_id.clone(),
            observed_at: observed_at.clone(),
        });
    }

    // Derive aggregate account metrics from same-currency holdings when omitted.
    let all_base_currency = !prepared_holdings.is_empty()
        && prepared_holdings
            .iter()
            .all(|h| h.currency == base_currency);
    if all_base_currency {
        market_value =
            market_value.or_else(|| sum_if_complete(&prepared_holdings, |h| h.market_value));
        unrealized_pnl =
            unrealized_pnl.or_else(|| sum_if_complete(&prepared_holdings, |h| h.unrealized_pnl));
        day_pnl = day_pnl.or_else(|| sum_if_complete(&prepared_holdings, |h| h.day_pnl));
    }
    let derived_nav = net_liquidation.or_else(|| match (market_value, total_cash) {
        (Some(mv), Some(c)) => Some(round2(mv + c)),
        (Some(mv), None) if prepared_cash.is_empty() => Some(round2(mv)),
        (None, Some(c)) if prepared_holdings.is_empty() => Some(round2(c)),
        _ => None,
    });

    // Auto-fill missing position weight_pct for positions denominated in base_currency.
    let weight_denom = derived_nav
        .filter(|v| *v > 0.0)
        .or_else(|| market_value.filter(|v| *v > 0.0));
    if let Some(denom) = weight_denom {
        for h in &mut prepared_holdings {
            if h.weight_pct.is_none() && h.currency == base_currency {
                if let Some(mv) = h.market_value {
                    h.weight_pct = Some(round2((mv / denom) * 100.0));
                }
            }
        }
    }

    // Sort holdings deterministically by absolute market value descending, then symbol.
    prepared_holdings.sort_by(|a, b| {
        let am = a.market_value.map(f64::abs).unwrap_or(-1.0);
        let bm = b.market_value.map(f64::abs).unwrap_or(-1.0);
        bm.total_cmp(&am)
            .then_with(|| a.symbol.cmp(&b.symbol))
            .then_with(|| a.position_key.cmp(&b.position_key))
    });

    let snapshot_row = StoredSnapshot {
        account_key: account_key.clone(),
        as_of: as_of.clone(),
        broker: broker.clone(),
        account_id: account_id.clone(),
        account_name: account_name.clone(),
        account_type: enum_str(input.account_type),
        base_currency: base_currency.clone(),
        net_liquidation: derived_nav.map(round2),
        total_cash: total_cash.map(round2),
        market_value: market_value.map(round2),
        unrealized_pnl: unrealized_pnl.map(round2),
        realized_pnl: realized_pnl.map(round2),
        day_pnl: day_pnl.map(round2),
        buying_power: buying_power.map(round2),
        positions_count: prepared_holdings.len() as i64,
        source_provider: reported_by.to_owned(),
        notes: input.notes.trim().to_owned(),
        batch_id: batch_id.clone(),
        observed_at: observed_at.clone(),
    };

    // Execute atomic DB update while computing diff against prior account state.
    let (prior_holdings, previous_latest_snapshot) = warehouse.with(
        |db| -> rusqlite::Result<Result<(Vec<StoredHolding>, Option<StoredSnapshot>)>> {
            let tx = db.transaction()?;
            let previous_latest = read_latest_snapshot(&tx, &account_key)?;
            if let Some(latest) = &previous_latest {
                if as_of < latest.as_of {
                    return Ok(Err(json!({
                        "key": "error.portfolioStaleSnapshot",
                        "params": {
                            "account": account_key,
                            "asOf": as_of,
                            "latest": latest.as_of
                        }
                    })
                    .to_string()));
                }
            }
            let prior_holdings = read_account_holdings(&tx, &account_key)?;
            let prior_cash = read_account_cash(&tx, &account_key)?;
            let prior_same_day = read_snapshot(&tx, &account_key, &as_of)?;

            replace_account_state(&tx, &account_key, &prepared_holdings, &prepared_cash)?;
            upsert_snapshot(&tx, &snapshot_row)?;

            let summary = format!(
                "{account_name} · {as_of} ({} 项持仓)",
                prepared_holdings.len()
            );
            let rollback = serde_json::to_string(&PortfolioBatchSnapshot {
                written_as_of: as_of.clone(),
                prior_snapshot: prior_same_day,
                prior_holdings: prior_holdings.clone(),
                prior_cash,
            })
            .unwrap_or_else(|_| "{}".into());
            tx.execute(
                "INSERT INTO _portfolio_batches(batch_id,created_at,account_key,broker,reported_by,summary,snapshot,undone)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,0)",
                params![
                    batch_id,
                    observed_at,
                    account_key,
                    broker,
                    reported_by,
                    summary,
                    rollback
                ],
            )?;
            tx.commit()?;
            Ok(Ok((prior_holdings, previous_latest)))
        },
    )??;

    let is_initial_sync = prior_holdings.is_empty() && previous_latest_snapshot.is_none();

    let prev_map: BTreeMap<&str, &StoredHolding> = prior_holdings
        .iter()
        .map(|h| (h.position_key.as_str(), h))
        .collect();
    let curr_map: BTreeMap<&str, &StoredHolding> = prepared_holdings
        .iter()
        .map(|h| (h.position_key.as_str(), h))
        .collect();

    let mut added = Vec::new();
    let mut changed = Vec::new();
    let mut unchanged_count = 0usize;
    for h in &prepared_holdings {
        match prev_map.get(h.position_key.as_str()) {
            None => added.push(PortfolioDiffAdded {
                symbol: h.symbol.clone(),
                name: h.name.clone(),
                asset_class: h.asset_class.clone(),
                currency: h.currency.clone(),
                quantity: h.quantity,
                market_value: h.market_value,
                weight_pct: h.weight_pct,
            }),
            Some(prev) => {
                let delta = h.quantity - prev.quantity;
                if delta.abs() > QTY_EPSILON {
                    changed.push(PortfolioDiffChanged {
                        symbol: h.symbol.clone(),
                        name: h.name.clone(),
                        asset_class: h.asset_class.clone(),
                        currency: h.currency.clone(),
                        previous_quantity: prev.quantity,
                        quantity: h.quantity,
                        quantity_delta: delta,
                        market_value: h.market_value,
                    });
                } else {
                    unchanged_count += 1;
                }
            }
        }
    }
    let removed: Vec<PortfolioDiffRemoved> = prior_holdings
        .iter()
        .filter(|prev| !curr_map.contains_key(prev.position_key.as_str()))
        .map(|prev| PortfolioDiffRemoved {
            symbol: prev.symbol.clone(),
            name: prev.name.clone(),
            asset_class: prev.asset_class.clone(),
            currency: prev.currency.clone(),
            previous_quantity: prev.quantity,
            previous_market_value: prev.market_value,
        })
        .collect();

    let prev_same_cur = previous_latest_snapshot
        .as_ref()
        .filter(|p| p.base_currency == base_currency);
    let receipt = PortfolioReceipt {
        saved: true,
        batch_id,
        account_key,
        broker,
        account_id,
        account_name,
        account_type: snapshot_row.account_type,
        base_currency,
        as_of,
        observed_at,
        is_initial_sync,
        summary: PortfolioSummary {
            net_liquidation: snapshot_row.net_liquidation,
            total_cash: snapshot_row.total_cash,
            market_value: snapshot_row.market_value,
            unrealized_pnl: snapshot_row.unrealized_pnl,
            realized_pnl: snapshot_row.realized_pnl,
            day_pnl: snapshot_row.day_pnl,
            buying_power: snapshot_row.buying_power,
            positions_count: snapshot_row.positions_count,
            net_liquidation_delta: delta_opt(
                snapshot_row.net_liquidation,
                prev_same_cur.and_then(|p| p.net_liquidation),
            ),
            total_cash_delta: delta_opt(
                snapshot_row.total_cash,
                prev_same_cur.and_then(|p| p.total_cash),
            ),
        },
        diff: PortfolioDiff {
            added_count: added.len(),
            removed_count: removed.len(),
            changed_count: changed.len(),
            unchanged_count,
            added: added.into_iter().take(20).collect(),
            removed: removed.into_iter().take(20).collect(),
            changed: changed.into_iter().take(20).collect(),
        },
        cash_balances: prepared_cash
            .into_iter()
            .map(|c| PortfolioCashSummary {
                currency: c.currency,
                amount: c.amount,
                base_equivalent: c.base_equivalent,
            })
            .collect(),
        top_holdings: prepared_holdings
            .into_iter()
            .take(20)
            .map(|h| PortfolioHoldingSummary {
                symbol: h.symbol,
                name: h.name,
                asset_class: h.asset_class,
                market: h.market,
                currency: h.currency,
                quantity: h.quantity,
                avg_cost: h.avg_cost,
                market_price: h.market_price,
                market_value: h.market_value,
                unrealized_pnl: h.unrealized_pnl,
                unrealized_pnl_pct: h.unrealized_pnl_pct,
                weight_pct: h.weight_pct,
            })
            .collect(),
    };
    serde_json::to_value(receipt).map_err(|e| {
        i18n_err(
            "error.portfolioSerializeFailed",
            json!({"detail": e.to_string()}),
        )
    })
}

pub fn undo_batch(warehouse: &Warehouse, batch_id: &str) -> Result<Value> {
    let id = batch_id.trim();
    if id.is_empty() {
        return Err("error.portfolioBatchRequired".into());
    }
    warehouse.with(|db| -> rusqlite::Result<Result<Value>> {
        let tx = db.transaction()?;
        let row: Option<(String, String, String, i64)> = tx
            .query_row(
                "SELECT account_key, broker, snapshot, undone FROM _portfolio_batches WHERE batch_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((account_key, broker, snap_str, undone)) = row else {
            return Ok(Err("error.portfolioBatchNotFound".into()));
        };
        if undone != 0 {
            return Ok(Err("error.portfolioBatchAlreadyUndone".into()));
        }

        // Enforce LIFO undo per account so an older sync never clobbers a newer snapshot.
        let latest_active: Option<String> = tx
            .query_row(
                "SELECT batch_id FROM _portfolio_batches
                 WHERE account_key=?1 AND undone=0
                 ORDER BY rowid DESC LIMIT 1",
                [&account_key],
                |r| r.get(0),
            )
            .optional()?;
        if latest_active.as_deref() != Some(id) {
            return Ok(Err("error.portfolioBatchSuperseded".into()));
        }

        let rollback: PortfolioBatchSnapshot = match serde_json::from_str(&snap_str) {
            Ok(s) => s,
            Err(e) => {
                return Ok(Err(json!({
                    "key": "error.portfolioBatchSnapshotCorrupt",
                    "params": {"detail": e.to_string()}
                })
                .to_string()));
            }
        };

        replace_account_state(
            &tx,
            &account_key,
            &rollback.prior_holdings,
            &rollback.prior_cash,
        )?;

        tx.execute(
            "DELETE FROM _portfolio_snapshots WHERE account_key=?1 AND as_of=?2",
            params![account_key, rollback.written_as_of],
        )?;
        let restored_snapshot = if let Some(prior) = &rollback.prior_snapshot {
            upsert_snapshot(&tx, prior)?;
            true
        } else {
            false
        };

        tx.execute(
            "UPDATE _portfolio_batches SET undone=1 WHERE batch_id=?1",
            [id],
        )?;
        tx.commit()?;

        Ok(Ok(json!({
            "undone": true,
            "batchId": id,
            "accountKey": account_key,
            "broker": broker,
            "restoredHoldings": rollback.prior_holdings.len(),
            "restoredCash": rollback.prior_cash.len(),
            "restoredSnapshot": restored_snapshot,
        })))
    })?
}

const AGENT_ROW_BYTE_BUDGET: usize = 44 * 1024;

fn query_holdings(warehouse: &Warehouse, args: QueryHoldingsArgs, caller: Caller) -> Result<Value> {
    let broker_filter = args.broker.map(enum_str);
    let account_filter = trim_opt(args.account_id.as_deref()).map(str::to_owned);
    let symbol_filter = trim_opt(args.symbol.as_deref()).map(str::to_ascii_uppercase);
    let asset_filter = args.asset_class.map(enum_str);
    let limit = args.limit.clamp(1, 500);

    warehouse.with(|db| {
        let mut h_stmt = db.prepare(&format!(
            "SELECT {HOLDING_COLS}
             FROM _portfolio_holdings
             WHERE (?1 IS NULL OR broker = ?1)
               AND (?2 IS NULL OR account_id = ?2)
               AND (?3 IS NULL OR symbol = ?3 OR underlying = ?3)
               AND (?4 IS NULL OR asset_class = ?4)
             ORDER BY ABS(COALESCE(market_value, 0)) DESC, symbol ASC, position_key ASC
             LIMIT ?5"
        ))?;
        let rows_raw: Vec<StoredHolding> = h_stmt
            .query_map(
                params![
                    broker_filter,
                    account_filter,
                    symbol_filter,
                    asset_filter,
                    (limit + 1) as i64
                ],
                holding_from_row,
            )?
            .collect::<rusqlite::Result<_>>()?;
        let mut truncated = rows_raw.len() > limit;
        let mut rows = Vec::with_capacity(rows_raw.len().min(limit));
        let mut bytes = 0usize;
        for h in rows_raw.into_iter().take(limit) {
            let item = public_json(&h, &["batch_id"]);
            if caller == Caller::Agent {
                bytes += item.to_string().len();
                if bytes > AGENT_ROW_BYTE_BUDGET && !rows.is_empty() {
                    truncated = true;
                    break;
                }
            }
            rows.push(item);
        }

        // Latest snapshot per matching account.
        let mut s_stmt = db.prepare(&format!(
            "SELECT {SNAPSHOT_COLS}
             FROM (
               SELECT *, ROW_NUMBER() OVER (PARTITION BY account_key ORDER BY as_of DESC, observed_at DESC) AS rn
               FROM _portfolio_snapshots
               WHERE (?1 IS NULL OR broker = ?1)
                 AND (?2 IS NULL OR account_id = ?2)
             )
             WHERE rn = 1
             ORDER BY broker ASC, account_id ASC"
        ))?;
        let snapshots: Vec<StoredSnapshot> = s_stmt
            .query_map(params![broker_filter, account_filter], snapshot_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        let latest_as_of = snapshots
            .iter()
            .map(|s| s.as_of.as_str())
            .max()
            .unwrap_or("")
            .to_owned();
        let accounts: Vec<Value> = snapshots
            .iter()
            .map(|s| public_json(s, &["source_provider", "notes", "batch_id"]))
            .collect();

        let mut c_stmt = db.prepare(&format!(
            "SELECT {CASH_COLS}
             FROM _portfolio_cash
             WHERE (?1 IS NULL OR broker = ?1)
               AND (?2 IS NULL OR account_id = ?2)
             ORDER BY account_key ASC, currency ASC"
        ))?;
        let cash_balances: Vec<Value> = c_stmt
            .query_map(params![broker_filter, account_filter], cash_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .iter()
            .map(|c| public_json(c, &["batch_id", "observed_at"]))
            .collect();

        Ok(json!({
            "asOf": latest_as_of,
            "accounts": accounts,
            "cashBalances": cash_balances,
            "columns": PUBLIC_HOLDING_COLUMNS,
            "rows": rows,
            "truncated": truncated,
        }))
    })
}

fn query_snapshots(
    warehouse: &Warehouse,
    args: QuerySnapshotsArgs,
    caller: Caller,
) -> Result<Value> {
    let broker_filter = args.broker.map(enum_str);
    let account_filter = trim_opt(args.account_id.as_deref()).map(str::to_owned);
    let limit = args.limit.clamp(1, 365);

    warehouse.with(|db| {
        let mut stmt = db.prepare(&format!(
            "SELECT {SNAPSHOT_COLS}
             FROM _portfolio_snapshots
             WHERE (?1 IS NULL OR broker = ?1)
               AND (?2 IS NULL OR account_id = ?2)
             ORDER BY as_of DESC, account_key ASC
             LIMIT ?3"
        ))?;
        let mut raw: Vec<StoredSnapshot> = stmt
            .query_map(
                params![broker_filter, account_filter, (limit + 1) as i64],
                snapshot_from_row,
            )?
            .collect::<rusqlite::Result<_>>()?;
        let mut truncated = raw.len() > limit;
        raw.truncate(limit);
        let latest_as_of = raw.first().map(|s| s.as_of.clone()).unwrap_or_default();
        if caller == Caller::Agent {
            let mut kept = Vec::with_capacity(raw.len());
            let mut bytes = 0usize;
            for s in raw {
                let est = 280 + s.notes.len() + s.account_name.len();
                if bytes + est > AGENT_ROW_BYTE_BUDGET && !kept.is_empty() {
                    truncated = true;
                    break;
                }
                bytes += est;
                kept.push(s);
            }
            raw = kept;
        }
        // Return chronologically ascending for line/area NAV charts.
        raw.reverse();
        let rows: Vec<Value> = raw.iter().map(|s| public_json(s, &["batch_id"])).collect();

        Ok(json!({
            "asOf": latest_as_of,
            "columns": PUBLIC_SNAPSHOT_COLUMNS,
            "rows": rows,
            "truncated": truncated,
        }))
    })
}

fn snapshot_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredSnapshot> {
    Ok(StoredSnapshot {
        account_key: r.get(0)?,
        as_of: r.get(1)?,
        broker: r.get(2)?,
        account_id: r.get(3)?,
        account_name: r.get(4)?,
        account_type: r.get(5)?,
        base_currency: r.get(6)?,
        net_liquidation: r.get(7)?,
        total_cash: r.get(8)?,
        market_value: r.get(9)?,
        unrealized_pnl: r.get(10)?,
        realized_pnl: r.get(11)?,
        day_pnl: r.get(12)?,
        buying_power: r.get(13)?,
        positions_count: r.get(14)?,
        source_provider: r.get(15)?,
        notes: r.get(16)?,
        batch_id: r.get(17)?,
        observed_at: r.get(18)?,
    })
}

fn holding_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredHolding> {
    Ok(StoredHolding {
        account_key: r.get(0)?,
        position_key: r.get(1)?,
        broker: r.get(2)?,
        account_id: r.get(3)?,
        symbol: r.get(4)?,
        underlying: r.get(5)?,
        name: r.get(6)?,
        asset_class: r.get(7)?,
        market: r.get(8)?,
        currency: r.get(9)?,
        quantity: r.get(10)?,
        avg_cost: r.get(11)?,
        market_price: r.get(12)?,
        cost_basis: r.get(13)?,
        market_value: r.get(14)?,
        unrealized_pnl: r.get(15)?,
        unrealized_pnl_pct: r.get(16)?,
        day_pnl: r.get(17)?,
        weight_pct: r.get(18)?,
        expiry: r.get(19)?,
        strike: r.get(20)?,
        put_call: r.get(21)?,
        as_of: r.get(22)?,
        batch_id: r.get(23)?,
        observed_at: r.get(24)?,
    })
}

fn cash_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredCash> {
    Ok(StoredCash {
        account_key: r.get(0)?,
        currency: r.get(1)?,
        broker: r.get(2)?,
        account_id: r.get(3)?,
        amount: r.get(4)?,
        base_equivalent: r.get(5)?,
        as_of: r.get(6)?,
        batch_id: r.get(7)?,
        observed_at: r.get(8)?,
    })
}

fn read_account_holdings(
    c: &rusqlite::Connection,
    account_key: &str,
) -> rusqlite::Result<Vec<StoredHolding>> {
    let mut stmt = c.prepare(&format!(
        "SELECT {HOLDING_COLS} FROM _portfolio_holdings WHERE account_key=?1 ORDER BY position_key ASC"
    ))?;
    let rows = stmt
        .query_map([account_key], holding_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn read_account_cash(
    c: &rusqlite::Connection,
    account_key: &str,
) -> rusqlite::Result<Vec<StoredCash>> {
    let mut stmt = c.prepare(&format!(
        "SELECT {CASH_COLS} FROM _portfolio_cash WHERE account_key=?1 ORDER BY currency ASC"
    ))?;
    let rows = stmt
        .query_map([account_key], cash_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn read_snapshot(
    c: &rusqlite::Connection,
    account_key: &str,
    as_of: &str,
) -> rusqlite::Result<Option<StoredSnapshot>> {
    c.query_row(
        &format!(
            "SELECT {SNAPSHOT_COLS} FROM _portfolio_snapshots WHERE account_key=?1 AND as_of=?2"
        ),
        params![account_key, as_of],
        snapshot_from_row,
    )
    .optional()
}

fn read_latest_snapshot(
    c: &rusqlite::Connection,
    account_key: &str,
) -> rusqlite::Result<Option<StoredSnapshot>> {
    c.query_row(
        &format!("SELECT {SNAPSHOT_COLS} FROM _portfolio_snapshots WHERE account_key=?1 ORDER BY as_of DESC, observed_at DESC LIMIT 1"),
        [account_key],
        snapshot_from_row,
    )
    .optional()
}

fn replace_account_state(
    tx: &rusqlite::Connection,
    account_key: &str,
    holdings: &[StoredHolding],
    cash: &[StoredCash],
) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM _portfolio_holdings WHERE account_key=?1",
        [account_key],
    )?;
    for h in holdings {
        insert_holding(tx, h)?;
    }
    tx.execute(
        "DELETE FROM _portfolio_cash WHERE account_key=?1",
        [account_key],
    )?;
    for c in cash {
        insert_cash(tx, c)?;
    }
    Ok(())
}

fn upsert_snapshot(c: &rusqlite::Connection, s: &StoredSnapshot) -> rusqlite::Result<()> {
    c.execute(
        &format!(
            "INSERT INTO _portfolio_snapshots({SNAPSHOT_COLS})
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
             ON CONFLICT(account_key, as_of) DO UPDATE SET
               broker=excluded.broker, account_id=excluded.account_id, account_name=excluded.account_name,
               account_type=excluded.account_type, base_currency=excluded.base_currency,
               net_liquidation=excluded.net_liquidation, total_cash=excluded.total_cash,
               market_value=excluded.market_value, unrealized_pnl=excluded.unrealized_pnl,
               realized_pnl=excluded.realized_pnl, day_pnl=excluded.day_pnl,
               buying_power=excluded.buying_power, positions_count=excluded.positions_count,
               source_provider=excluded.source_provider, notes=excluded.notes,
               batch_id=excluded.batch_id, observed_at=excluded.observed_at"
        ),
        params![
            s.account_key,
            s.as_of,
            s.broker,
            s.account_id,
            s.account_name,
            s.account_type,
            s.base_currency,
            s.net_liquidation,
            s.total_cash,
            s.market_value,
            s.unrealized_pnl,
            s.realized_pnl,
            s.day_pnl,
            s.buying_power,
            s.positions_count,
            s.source_provider,
            s.notes,
            s.batch_id,
            s.observed_at,
        ],
    )?;
    Ok(())
}

fn insert_holding(c: &rusqlite::Connection, h: &StoredHolding) -> rusqlite::Result<()> {
    c.execute(
        &format!(
            "INSERT INTO _portfolio_holdings({HOLDING_COLS})
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25)"
        ),
        params![
            h.account_key,
            h.position_key,
            h.broker,
            h.account_id,
            h.symbol,
            h.underlying,
            h.name,
            h.asset_class,
            h.market,
            h.currency,
            h.quantity,
            h.avg_cost,
            h.market_price,
            h.cost_basis,
            h.market_value,
            h.unrealized_pnl,
            h.unrealized_pnl_pct,
            h.day_pnl,
            h.weight_pct,
            h.expiry,
            h.strike,
            h.put_call,
            h.as_of,
            h.batch_id,
            h.observed_at,
        ],
    )?;
    Ok(())
}

fn insert_cash(c: &rusqlite::Connection, cash: &StoredCash) -> rusqlite::Result<()> {
    c.execute(
        &format!("INSERT INTO _portfolio_cash({CASH_COLS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)"),
        params![
            cash.account_key,
            cash.currency,
            cash.broker,
            cash.account_id,
            cash.amount,
            cash.base_equivalent,
            cash.as_of,
            cash.batch_id,
            cash.observed_at,
        ],
    )?;
    Ok(())
}

// =========================================================================
// Versioned Portfolio Plans, Context Fingerprint & 3-Way Allocation Diff
// =========================================================================

pub fn account_scope_key(broker: Option<Broker>, account_id: Option<&str>) -> String {
    match (broker, trim_opt(account_id)) {
        (Some(b), Some(id)) => format!("{}:{}", enum_str(b), id),
        (Some(b), None) => format!("{}:all", enum_str(b)),
        (None, Some(id)) => format!("all:{id}"),
        (None, None) => "all".into(),
    }
}

fn holding_attributes(
    warehouse: &Warehouse,
    broker: Option<Broker>,
    account_id: Option<&str>,
) -> Result<BTreeMap<String, BTreeMap<String, String>>> {
    let broker_filter = broker.map(enum_str);
    let account_filter = trim_opt(account_id).map(str::to_owned);
    warehouse.with(|db| {
        let mut stmt = db.prepare(
            "SELECT symbol, market, asset_class, currency
             FROM _portfolio_holdings
             WHERE (?1 IS NULL OR broker = ?1)
               AND (?2 IS NULL OR account_id = ?2)",
        )?;
        let rows = stmt.query_map(params![broker_filter, account_filter], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for row in rows {
            let (sym, market, asset_class, currency) = row?;
            let canonical = crate::sources::Sources::canonical_symbol(&sym);
            let entry = out.entry(canonical).or_default();
            entry.insert("market".into(), market);
            entry.insert("asset_class".into(), asset_class);
            entry.insert("currency".into(), currency);
        }
        Ok(out)
    })
}

/// Deterministic staleness fingerprint combining current holdings, cash, and enabled policies.
pub fn portfolio_context_fingerprint(
    warehouse: &Warehouse,
    store: Option<&crate::store::Store>,
    broker: Option<Broker>,
    account_id: Option<&str>,
) -> Result<String> {
    let scope = account_scope_key(broker, account_id);
    let broker_filter = broker.map(enum_str);
    let account_filter = trim_opt(account_id).map(str::to_owned);
    let mut parts: Vec<String> = vec![format!("scope:{scope}")];

    let holdings = holdings_summary(warehouse, broker, account_id)?;
    for h in &holdings {
        parts.push(format!(
            "h:{}:{:.4}:{:.2}:{}",
            crate::sources::Sources::canonical_symbol(&h.symbol),
            h.quantity,
            h.weight_pct.unwrap_or(-1.0),
            h.as_of
        ));
    }

    let cash_parts: Vec<String> = warehouse.with(|db| {
        let mut stmt = db.prepare(
            "SELECT account_key, currency, amount, as_of
             FROM _portfolio_cash
             WHERE (?1 IS NULL OR broker = ?1)
               AND (?2 IS NULL OR account_id = ?2)
             ORDER BY account_key ASC, currency ASC",
        )?;
        let rows = stmt.query_map(params![broker_filter, account_filter], |r| {
            Ok(format!(
                "c:{}:{}:{:.2}:{}",
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, String>(3)?
            ))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    parts.extend(cash_parts);

    if let Some(db) = store {
        let bundle = db.enabled_policy_bundle()?;
        for (id, rev) in bundle.revisions {
            parts.push(format!("p:{id}:{rev}"));
        }
    }

    let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    Ok(fingerprint_hex(&refs))
}

fn decode_plan_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PortfolioPlan> {
    let alloc_raw: String = r.get(7)?;
    let risk_raw: String = r.get(9)?;
    let eval_raw: String = r.get(10)?;
    let allocations: Vec<PlanAllocation> = serde_json::from_str(&alloc_raw).unwrap_or_default();
    let risk_val: Value = serde_json::from_str(&risk_raw).unwrap_or(Value::Null);
    let eval_val: Value = serde_json::from_str(&eval_raw).unwrap_or(Value::Null);
    let policy_mode: ConstraintMode = eval_val
        .get("mode")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or(ConstraintMode::None);
    let policy_passed = eval_val
        .get("passed")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let policy_violations = eval_val
        .get("violations")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Ok(PortfolioPlan {
        id: r.get(0)?,
        revision: r.get(1)?,
        account_scope: r.get(2)?,
        title: r.get(3)?,
        base_as_of: r.get(4)?,
        context_fingerprint: r.get(5)?,
        cash_target_weight_pct: r.get(6)?,
        allocations,
        rationale: r.get(8)?,
        current_volatility_pct: risk_val.get("currentVolatilityPct").and_then(Value::as_f64),
        proposed_volatility_pct: risk_val
            .get("proposedVolatilityPct")
            .and_then(Value::as_f64),
        volatility_delta_pp: risk_val.get("volatilityDeltaPp").and_then(Value::as_f64),
        policy_mode,
        policy_passed,
        policy_violations,
        status: r.get(11)?,
        created_at: r.get(12)?,
    })
}

pub fn list_portfolio_plans(
    warehouse: &Warehouse,
    account_scope: Option<&str>,
) -> Result<Vec<PortfolioPlan>> {
    let scope_filter = trim_opt(account_scope).map(str::to_owned);
    warehouse.with(|db| {
        let mut stmt = db.prepare(
            "SELECT id, revision, account_scope, title, base_as_of, context_fingerprint,
                    cash_target_weight_pct, allocations_json, rationale,
                    risk_snapshot_json, policy_eval_json, status, created_at
             FROM _portfolio_plans
             WHERE (?1 IS NULL OR account_scope = ?1)
             ORDER BY created_at DESC, revision DESC
             LIMIT 100",
        )?;
        let rows = stmt
            .query_map(params![scope_filter], decode_plan_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

fn latest_active_plans(
    warehouse: &Warehouse,
    account_scope: &str,
    limit: usize,
) -> Result<Vec<PortfolioPlan>> {
    warehouse.with(|db| {
        let mut stmt = db.prepare(
            "SELECT id, revision, account_scope, title, base_as_of, context_fingerprint,
                    cash_target_weight_pct, allocations_json, rationale,
                    risk_snapshot_json, policy_eval_json, status, created_at
             FROM _portfolio_plans
             WHERE account_scope = ?1 AND status = 'active'
             ORDER BY created_at DESC, revision DESC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![account_scope, limit as i64], decode_plan_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

fn compute_diff_and_bridge(
    warehouse: &Warehouse,
    store: Option<&crate::store::Store>,
    current_weights: &[PositionWeight],
    previous_plan: Option<&PortfolioPlan>,
    targets: &[PlanAllocation],
) -> (Vec<PlanDiffRow>, ScenarioBridge) {
    let curr_map: BTreeMap<String, f64> = current_weights
        .iter()
        .map(|p| {
            (
                crate::sources::Sources::canonical_symbol(&p.symbol),
                p.weight_pct,
            )
        })
        .collect();
    let prev_map: BTreeMap<String, f64> = previous_plan
        .map(|plan| {
            plan.allocations
                .iter()
                .map(|a| {
                    (
                        crate::sources::Sources::canonical_symbol(&a.symbol),
                        a.target_weight_pct,
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let targ_map: BTreeMap<String, &PlanAllocation> = targets
        .iter()
        .map(|a| (crate::sources::Sources::canonical_symbol(&a.symbol), a))
        .collect();

    // Load latest journal entry per canonical symbol + latest stock_daily close for comparable BASE bridge.
    let mut latest_journal: BTreeMap<String, crate::journal::JournalEntry> = BTreeMap::new();
    if let Some(db) = store {
        if let Ok(bundle) = db.journal_bundle() {
            let mut sorted = bundle.entries;
            sorted.sort_by(|a, b| {
                b.session_date
                    .cmp(&a.session_date)
                    .then_with(|| b.revision.cmp(&a.revision))
            });
            for entry in sorted {
                let sym = crate::sources::Sources::canonical_symbol(&entry.symbol);
                latest_journal.entry(sym).or_insert(entry);
            }
        }
    }

    let all_syms: BTreeSet<String> = curr_map
        .keys()
        .chain(prev_map.keys())
        .chain(targ_map.keys())
        .cloned()
        .collect();

    let latest_closes: BTreeMap<String, f64> = warehouse
        .with(|db| {
            let mut out = BTreeMap::new();
            let mut stmt = db.prepare(
                "SELECT close FROM stock_daily WHERE symbol=?1 ORDER BY trade_date DESC LIMIT 1",
            )?;
            for sym in &all_syms {
                if let Some(c) = stmt.query_row([sym], |r| r.get::<_, f64>(0)).optional()? {
                    out.insert(sym.clone(), c);
                }
            }
            Ok(out)
        })
        .unwrap_or_default();

    // Check comparability across active target/held symbols with journal entries.
    let mut comp_keys = BTreeSet::new();
    let mut missing_symbols = Vec::new();
    let mut base_returns: BTreeMap<String, f64> = BTreeMap::new();
    for sym in &all_syms {
        let curr = curr_map.get(sym).copied().unwrap_or(0.0);
        let targ = targ_map
            .get(sym)
            .map(|a| a.target_weight_pct)
            .unwrap_or(0.0);
        if curr <= 1e-6 && targ <= 1e-6 {
            continue;
        }
        let Some(entry) = latest_journal.get(sym) else {
            missing_symbols.push(sym.clone());
            continue;
        };
        let key = crate::journal::primary_comparability_key(entry);
        let ref_price = latest_closes.get(sym).copied().or(entry.anchor_price);
        match (entry.target_base, ref_price) {
            (Some(base), Some(px)) if !key.is_empty() && px > 0.0 => {
                comp_keys.insert(key);
                base_returns.insert(sym.clone(), round2(((base / px) - 1.0) * 100.0));
            }
            _ => {
                missing_symbols.push(sym.clone());
            }
        }
    }
    let comparable = comp_keys.len() == 1 && missing_symbols.is_empty() && !base_returns.is_empty();
    let comparability_key = (comp_keys.len() == 1)
        .then(|| comp_keys.iter().next().cloned())
        .flatten();

    let mut rows = Vec::with_capacity(all_syms.len());
    let mut curr_bridge = 0.0_f64;
    let mut prop_bridge = 0.0_f64;
    for sym in all_syms {
        let curr = curr_map.get(&sym).copied().unwrap_or(0.0);
        let prev = previous_plan.map(|_| prev_map.get(&sym).copied().unwrap_or(0.0));
        let targ_entry = targ_map.get(&sym).copied();
        let targ = targ_entry.map(|a| a.target_weight_pct).unwrap_or(0.0);
        let gap = round2(targ - curr);
        let target_delta = prev.map(|p| round2(targ - p));
        let action = if curr <= 1e-6 && targ > 1e-6 {
            "new"
        } else if curr > 1e-6 && targ <= 1e-6 {
            "exit"
        } else if gap > 0.01 {
            "increase"
        } else if gap < -0.01 {
            "decrease"
        } else {
            "hold"
        };
        let base_ret = comparable
            .then(|| base_returns.get(&sym).copied())
            .flatten();
        let curr_contrib = base_ret.map(|r| round2((curr / 100.0) * r));
        let prop_contrib = base_ret.map(|r| round2((targ / 100.0) * r));
        if let (Some(cc), Some(pc)) = (curr_contrib, prop_contrib) {
            curr_bridge += cc;
            prop_bridge += pc;
        }
        rows.push(PlanDiffRow {
            symbol: sym,
            previous_target_weight_pct: prev.map(round2),
            current_weight_pct: round2(curr),
            target_weight_pct: round2(targ),
            target_delta_pp: target_delta,
            allocation_gap_pp: gap,
            action: action.into(),
            rationale: targ_entry.map(|a| a.rationale.clone()).unwrap_or_default(),
            base_scenario_return_pct: base_ret,
            current_contribution_pct: curr_contrib,
            proposed_contribution_pct: prop_contrib,
        });
    }
    rows.sort_by(|a, b| {
        b.allocation_gap_pp
            .abs()
            .total_cmp(&a.allocation_gap_pp.abs())
            .then_with(|| b.target_weight_pct.total_cmp(&a.target_weight_pct))
            .then_with(|| a.symbol.cmp(&b.symbol))
    });

    let bridge = if comparable {
        let cb = round2(curr_bridge);
        let pb = round2(prop_bridge);
        ScenarioBridge {
            comparable: true,
            comparability_key,
            current_base_return_pct: Some(cb),
            proposed_base_return_pct: Some(pb),
            delta_pp: Some(round2(pb - cb)),
            missing_symbols,
        }
    } else {
        ScenarioBridge {
            comparable: false,
            comparability_key,
            current_base_return_pct: None,
            proposed_base_return_pct: None,
            delta_pp: None,
            missing_symbols,
        }
    };
    (rows, bridge)
}

/// Validates and builds a confirmation-ready `PortfolioPlanProposal` from agent tool arguments.
/// Enforces staleness fingerprint, full active-holding coverage, 100% sum, and non-waivable strict policies.
pub async fn build_portfolio_plan_proposal(
    sources: &crate::sources::Sources,
    epoch: u64,
    args: Value,
) -> Result<PortfolioPlanProposal> {
    let parsed: ProposePortfolioPlanArgs = parse_validated(args)?;
    let title = parsed.title.trim().to_owned();
    let rationale = parsed.rationale.trim().to_owned();
    if title.is_empty() || rationale.is_empty() {
        return Err("error.portfolioPlanBlankFields".into());
    }
    let current = current_position_weights(
        &sources.warehouse,
        parsed.broker,
        parsed.account_id.as_deref(),
    )?;
    if !current.unsupported_option_symbols.is_empty() {
        return Err(i18n_err(
            "error.portfolioUnsupportedOptionPositions",
            json!({"symbols": current.unsupported_option_symbols.join(", ")}),
        ));
    }
    if !current.unweighted_symbols.is_empty() {
        return Err(i18n_err(
            "error.portfolioWeightsUnavailable",
            json!({"symbols": current.unweighted_symbols.join(", ")}),
        ));
    }
    // Hard invariant 1: Context fingerprint staleness guard
    let live_fp = portfolio_context_fingerprint(
        &sources.warehouse,
        sources.store.as_ref(),
        parsed.broker,
        parsed.account_id.as_deref(),
    )?;
    if parsed.context_fingerprint.trim() != live_fp {
        return Err("error.portfolioContextStale".into());
    }

    // Hard invariant 2: Full coverage of all active non-zero holdings (exits must be explicit 0%)
    let mut normalized_allocs = Vec::with_capacity(parsed.target_allocations.len());
    let mut target_syms = BTreeSet::new();
    for mut alloc in parsed.target_allocations {
        alloc.symbol = crate::sources::Sources::canonical_symbol(&alloc.symbol);
        if alloc.symbol.is_empty() {
            return Err("error.portfolioConstraintInvalidWeights".into());
        }
        alloc.rationale = alloc.rationale.trim().to_owned();
        if !target_syms.insert(alloc.symbol.clone()) {
            return Err(i18n_err(
                "error.portfolioConstraintDuplicateSymbol",
                json!({"symbol": alloc.symbol}),
            ));
        }
        normalized_allocs.push(alloc);
    }
    let missing_held: Vec<String> = current
        .weights
        .iter()
        .map(|p| crate::sources::Sources::canonical_symbol(&p.symbol))
        .filter(|sym| !target_syms.contains(sym))
        .collect();
    if !missing_held.is_empty() {
        return Err(i18n_err(
            "error.portfolioPlanMissingHoldings",
            json!({"symbols": missing_held.join(", ")}),
        ));
    }

    // Hard invariant 3: Evaluate all enabled profile constraints + PolicyClauses + EWMA risk
    let policy_bundle = if let Some(store) = sources.store.as_ref() {
        store.enabled_policy_bundle()?
    } else {
        Default::default()
    };
    let targets_tuples: Vec<(String, f64, String)> = normalized_allocs
        .iter()
        .map(|a| (a.symbol.clone(), a.target_weight_pct, a.rationale.clone()))
        .collect();
    let base_constraint = policy_bundle
        .constraints
        .first()
        .cloned()
        .unwrap_or_default();
    let mut eval = evaluate_constraints(
        &base_constraint,
        &current.weights,
        &targets_tuples,
        parsed.cash_target_weight_pct,
    )?;
    for extra_c in policy_bundle.constraints.iter().skip(1) {
        let extra_eval = evaluate_constraints(
            extra_c,
            &current.weights,
            &targets_tuples,
            parsed.cash_target_weight_pct,
        )?;
        if extra_c.mode == ConstraintMode::Strict {
            eval.mode = ConstraintMode::Strict;
            eval.passed = eval.passed && extra_eval.passed;
        }
        for v in extra_eval.violations {
            if !eval.violations.contains(&v) {
                eval.violations.push(v);
            }
        }
    }

    let proposed_weights: Vec<PositionWeight> = normalized_allocs
        .iter()
        .filter(|a| a.target_weight_pct > 0.0)
        .map(|a| PositionWeight {
            symbol: a.symbol.clone(),
            weight_pct: a.target_weight_pct,
        })
        .collect();
    let (closes, as_of) =
        load_risk_closes(sources, epoch, eval.rows.iter().map(|r| r.symbol.clone())).await;
    let proposed_risk = calculate_portfolio_risk(
        &as_of,
        &proposed_weights,
        &closes,
        (!current.weights.is_empty()).then_some(current.weights.as_slice()),
        None,
    );
    let symbol_attrs = holding_attributes(
        &sources.warehouse,
        parsed.broker,
        parsed.account_id.as_deref(),
    )
    .unwrap_or_default();
    evaluate_policy_clauses(
        &policy_bundle.clauses,
        &mut eval,
        &symbol_attrs,
        proposed_risk.annualized_volatility_pct,
    );

    if eval.mode == ConstraintMode::Strict && !eval.passed {
        return Err(i18n_err(
            "error.portfolioStrictPolicyViolation",
            json!({"violations": eval.violations.join("; ")}),
        ));
    }

    let scope = account_scope_key(parsed.broker, parsed.account_id.as_deref());
    let prev_plan = latest_active_plans(&sources.warehouse, &scope, 1)?
        .into_iter()
        .next();
    let (diff_rows, scenario_bridge) = compute_diff_and_bridge(
        &sources.warehouse,
        sources.store.as_ref(),
        &current.weights,
        prev_plan.as_ref(),
        &normalized_allocs,
    );

    Ok(PortfolioPlanProposal {
        title,
        account_scope: scope,
        broker: parsed.broker,
        account_id: parsed.account_id,
        base_as_of: current.latest_as_of.unwrap_or(as_of),
        context_fingerprint: live_fp,
        cash_target_weight_pct: round2(parsed.cash_target_weight_pct),
        allocations: normalized_allocs,
        rationale,
        rows: diff_rows,
        previous_plan_id: prev_plan.as_ref().map(|p| p.id.clone()),
        previous_plan_revision: prev_plan.as_ref().map(|p| p.revision),
        current_volatility_pct: proposed_risk.previous_annualized_volatility_pct,
        proposed_volatility_pct: proposed_risk.annualized_volatility_pct,
        volatility_delta_pp: proposed_risk.allocation_effect_pct_point,
        risk_issues: proposed_risk.issues,
        policy_mode: eval.mode,
        policy_passed: eval.passed,
        policy_violations: eval.violations,
        scenario_bridge,
    })
}

/// Persists a user-confirmed `PortfolioPlanProposal` as an immutable append-only revision in
/// `_portfolio_plans` after re-verifying context freshness and non-waivable strict policies.
pub fn save_portfolio_plan(
    warehouse: &Warehouse,
    store: &crate::store::Store,
    proposal: PortfolioPlanProposal,
) -> Result<PortfolioPlan> {
    let title = proposal.title.trim().to_owned();
    let rationale = proposal.rationale.trim().to_owned();
    if title.is_empty() || rationale.is_empty() {
        return Err("error.portfolioPlanBlankFields".into());
    }
    let live_fp = portfolio_context_fingerprint(
        warehouse,
        Some(store),
        proposal.broker,
        proposal.account_id.as_deref(),
    )?;
    if proposal.context_fingerprint.trim() != live_fp {
        return Err("error.portfolioContextStale".into());
    }
    if proposal.policy_mode == ConstraintMode::Strict && !proposal.policy_passed {
        return Err(i18n_err(
            "error.portfolioStrictPolicyViolation",
            json!({"violations": proposal.policy_violations.join("; ")}),
        ));
    }

    let scope = account_scope_key(proposal.broker, proposal.account_id.as_deref());
    let created_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let alloc_json =
        serde_json::to_string(&proposal.allocations).map_err(|_| "error.portfolioSerialize")?;
    let risk_json = serde_json::to_string(&json!({
        "currentVolatilityPct": proposal.current_volatility_pct,
        "proposedVolatilityPct": proposal.proposed_volatility_pct,
        "volatilityDeltaPp": proposal.volatility_delta_pp,
        "issues": proposal.risk_issues,
    }))
    .map_err(|_| "error.portfolioSerialize")?;
    let eval_json = serde_json::to_string(&json!({
        "mode": proposal.policy_mode,
        "passed": proposal.policy_passed,
        "violations": proposal.policy_violations,
    }))
    .map_err(|_| "error.portfolioSerialize")?;

    let (id, revision) = warehouse.with(|db| {
        let tx = db.transaction()?;
        let latest: Option<(String, i64)> = tx
            .query_row(
                "SELECT id, revision FROM _portfolio_plans
                 WHERE account_scope = ?1
                 ORDER BY created_at DESC, revision DESC LIMIT 1",
                [&scope],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (plan_id, next_rev) = match latest {
            Some((existing_id, rev)) => (existing_id, rev + 1),
            None => (uuid::Uuid::new_v4().to_string(), 1),
        };
        tx.execute(
            "INSERT INTO _portfolio_plans(
                id, revision, account_scope, title, base_as_of, context_fingerprint,
                cash_target_weight_pct, allocations_json, rationale,
                risk_snapshot_json, policy_eval_json, status, created_at
             ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'active',?12)",
            params![
                &plan_id,
                next_rev,
                &scope,
                &title,
                &proposal.base_as_of,
                &live_fp,
                round2(proposal.cash_target_weight_pct),
                &alloc_json,
                &rationale,
                &risk_json,
                &eval_json,
                &created_at,
            ],
        )?;
        tx.commit()?;
        Ok((plan_id, next_rev))
    })?;

    // Record provenance edges from the persisted plan to any cited journal entries.
    for alloc in &proposal.allocations {
        if let (Some(entry_id), Some(entry_rev)) = (alloc.entry_id.as_deref(), alloc.entry_revision)
        {
            let _ = store.create_entity_link(CreateEntityLinkInput {
                from_kind: EntityKind::PortfolioPlan,
                from_id: id.clone(),
                from_rev: revision,
                to_kind: EntityKind::JournalEntry,
                to_id: entry_id.to_owned(),
                to_rev: entry_rev,
                relation: LinkRelation::BacksAllocation,
                note: format!("{} -> {:.2}%", alloc.symbol, alloc.target_weight_pct),
            });
        }
    }

    Ok(PortfolioPlan {
        id,
        revision,
        account_scope: scope,
        title,
        base_as_of: proposal.base_as_of,
        context_fingerprint: live_fp,
        cash_target_weight_pct: round2(proposal.cash_target_weight_pct),
        allocations: proposal.allocations,
        rationale,
        current_volatility_pct: proposal.current_volatility_pct,
        proposed_volatility_pct: proposal.proposed_volatility_pct,
        volatility_delta_pp: proposal.volatility_delta_pp,
        policy_mode: proposal.policy_mode,
        policy_passed: proposal.policy_passed,
        policy_violations: proposal.policy_violations,
        status: "active".into(),
        created_at,
    })
}

fn parse_account_scope(scope: &str) -> (Option<Broker>, Option<String>) {
    if scope == "all" {
        return (None, None);
    }
    let Some((b_raw, a_raw)) = scope.split_once(':') else {
        return (None, None);
    };
    let broker = if b_raw == "all" {
        None
    } else {
        serde_json::from_value::<Broker>(json!(b_raw)).ok()
    };
    let account_id = if a_raw == "all" || a_raw.is_empty() {
        None
    } else {
        Some(a_raw.to_owned())
    };
    (broker, account_id)
}

fn latest_active_scope(warehouse: &Warehouse) -> Result<Option<String>> {
    warehouse.with(|db| {
        db.query_row(
            "SELECT account_scope FROM _portfolio_plans
             WHERE status = 'active'
             ORDER BY created_at DESC, revision DESC
             LIMIT 1",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()
    })
}

fn query_plan_diff(
    warehouse: &Warehouse,
    store: Option<&crate::store::Store>,
    broker: Option<Broker>,
    account_id: Option<&str>,
) -> Result<Value> {
    let mut eff_broker = broker;
    let mut eff_account = trim_opt(account_id).map(str::to_owned);
    let mut scope = account_scope_key(eff_broker, eff_account.as_deref());
    let mut plans = latest_active_plans(warehouse, &scope, 2)?;
    if plans.is_empty() && eff_broker.is_none() && eff_account.is_none() {
        if let Some(fallback_scope) = latest_active_scope(warehouse)? {
            let (b, a) = parse_account_scope(&fallback_scope);
            eff_broker = b;
            eff_account = a;
            scope = fallback_scope;
            plans = latest_active_plans(warehouse, &scope, 2)?;
        }
    }
    let Some(latest) = plans.first() else {
        return Ok(json!({
            "asOf": us_eastern_today(),
            "hasPlan": false,
            "accountScope": scope,
            "planId": Value::Null,
            "planRevision": Value::Null,
            "title": Value::Null,
            "cashTargetWeightPct": Value::Null,
            "columns": PLAN_DIFF_COLUMNS,
            "rows": [],
            "truncated": false
        }));
    };
    let prev = plans.get(1);
    let current = current_position_weights(warehouse, eff_broker, eff_account.as_deref())?;
    let (diff_rows, bridge) = compute_diff_and_bridge(
        warehouse,
        store,
        &current.weights,
        prev,
        &latest.allocations,
    );
    let rows: Vec<Value> = diff_rows
        .iter()
        .map(|r| {
            json!({
                "symbol": r.symbol,
                "previous_target_weight_pct": r.previous_target_weight_pct,
                "current_weight_pct": r.current_weight_pct,
                "target_weight_pct": r.target_weight_pct,
                "target_delta_pp": r.target_delta_pp,
                "allocation_gap_pp": r.allocation_gap_pp,
                "action": r.action,
                "rationale": r.rationale,
                "base_scenario_return_pct": r.base_scenario_return_pct,
                "current_contribution_pct": r.current_contribution_pct,
                "proposed_contribution_pct": r.proposed_contribution_pct,
            })
        })
        .collect();
    Ok(json!({
        "asOf": latest.base_as_of,
        "hasPlan": true,
        "accountScope": latest.account_scope,
        "planId": latest.id,
        "planRevision": latest.revision,
        "title": latest.title,
        "cashTargetWeightPct": latest.cash_target_weight_pct,
        "rationale": latest.rationale,
        "policyMode": latest.policy_mode,
        "policyPassed": latest.policy_passed,
        "policyViolations": latest.policy_violations,
        "currentVolatilityPct": latest.current_volatility_pct,
        "proposedVolatilityPct": latest.proposed_volatility_pct,
        "volatilityDeltaPp": latest.volatility_delta_pp,
        "scenarioBridge": bridge,
        "columns": PLAN_DIFF_COLUMNS,
        "rows": rows,
        "truncated": false
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sources::Sources, tools::Caller};

    fn query_all_holdings(
        w: &Warehouse,
        broker: Option<Broker>,
        account_id: Option<&str>,
    ) -> Value {
        query_holdings(
            w,
            QueryHoldingsArgs {
                broker,
                account_id: account_id.map(str::to_owned),
                symbol: None,
                asset_class: None,
                limit: 50,
            },
            Caller::Agent,
        )
        .unwrap()
    }

    fn sync_account(
        w: &Warehouse,
        broker: &str,
        account_id: &str,
        as_of: &str,
        nav: f64,
        cash: f64,
        positions: Value,
    ) -> Value {
        sync_batch(
            w,
            json!({
                "broker": broker,
                "accountId": account_id,
                "asOf": as_of,
                "netLiquidation": nav,
                "totalCash": cash,
                "positions": positions,
            }),
            "codex",
        )
        .unwrap()
    }

    #[test]
    fn sync_computes_derived_metrics_diffs_and_lifo_undo_atomically() {
        let w = Warehouse::temporary();

        // 1. Initial sync (strict enum schema, auto-derived cost/mv/pnl/weight, zero-qty skipped).
        let first = sync_batch(
            &w,
            json!({
                "broker": "ibkr",
                "accountId": "U***1234",
                "accountName": "IBKR Margin",
                "accountType": "margin",
                "baseCurrency": "USD",
                "asOf": "2026-03-01",
                "totalCash": 20000,
                "positions": [
                    {"symbol": "nvda", "name": "NVIDIA", "market": "US", "quantity": 100, "avgCost": 120.0, "marketPrice": 150.0},
                    {"symbol": "SPY", "assetClass": "etf", "market": "US", "quantity": 50, "avgCost": 500.0, "marketPrice": 520.0},
                    {"symbol": "CLOSED", "quantity": 0, "avgCost": 10.0, "marketPrice": 12.0}
                ]
            }),
            "codex",
        )
        .unwrap();

        assert_eq!(first["broker"], "ibkr");
        assert_eq!(first["accountKey"], "ibkr:U***1234");
        assert_eq!(first["isInitialSync"], true);
        // Market value = 15000 + 26000 = 41000; NAV = 41000 + 20000 = 61000.
        assert_eq!(first["summary"]["marketValue"], 41000.0);
        assert_eq!(first["summary"]["netLiquidation"], 61000.0);
        assert_eq!(first["summary"]["unrealizedPnl"], 4000.0);
        assert_eq!(first["summary"]["positionsCount"], 2);
        assert_eq!(first["diff"]["addedCount"], 2);
        let batch1 = first["batchId"].as_str().unwrap().to_owned();

        // 2. Second sync on next day: NVDA increased, SPY closed, HK stock & option added.
        let second = sync_batch(
            &w,
            json!({
                "broker": "ibkr",
                "accountId": "U***1234",
                "accountType": "margin",
                "baseCurrency": "USD",
                "asOf": "2026-03-02",
                "netLiquidation": 68000,
                "cashBalances": [
                    {"currency": "USD", "amount": 12000, "baseEquivalent": 12000},
                    {"currency": "HKD", "amount": 7800, "baseEquivalent": 1000}
                ],
                "positions": [
                    {"symbol": "NVDA", "name": "NVIDIA", "market": "US", "quantity": 120, "avgCost": 125.0, "marketPrice": 160.0},
                    {"symbol": "0700.HK", "name": "Tencent", "market": "HK", "currency": "HKD", "quantity": 100, "avgCost": 380.0, "marketPrice": 420.0},
                    {
                        "symbol": "NVDA 20260619 180 C",
                        "underlying": "NVDA",
                        "assetClass": "option",
                        "market": "US",
                        "quantity": 2,
                        "costBasis": 1400.0,
                        "marketValue": 1800.0,
                        "expiry": "2026-06-19",
                        "strike": 180.0,
                        "putCall": "C"
                    }
                ]
            }),
            "codex",
        )
        .unwrap();

        assert_eq!(second["isInitialSync"], false);
        assert_eq!(second["summary"]["totalCash"], 13000.0);
        assert_eq!(second["summary"]["netLiquidationDelta"], 7000.0);
        assert_eq!(second["summary"]["totalCashDelta"], -7000.0);
        assert_eq!(second["diff"]["addedCount"], 2); // 0700.HK + NVDA option
        assert_eq!(second["diff"]["removedCount"], 1); // SPY
        assert_eq!(second["diff"]["changedCount"], 1); // NVDA +20
        assert_eq!(second["diff"]["changed"][0]["quantityDelta"], 20.0);
        let hk_row = query_all_holdings(&w, Some(Broker::Ibkr), None)["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["symbol"] == "0700.HK")
            .cloned()
            .unwrap();
        assert_eq!(hk_row["market"], "HK");
        let batch2 = second["batchId"].as_str().unwrap().to_owned();

        // Out-of-order undo of batch1 must fail closed.
        assert!(undo_batch(&w, &batch1)
            .unwrap_err()
            .contains("portfolioBatchSuperseded"));

        // Undo batch2 restores exact batch1 holdings, cash, and removes 2026-03-02 snapshot.
        let undone2 = undo_batch(&w, &batch2).unwrap();
        assert_eq!(undone2["undone"], true);
        assert_eq!(undone2["restoredHoldings"], 2);
        assert_eq!(undone2["restoredCash"], 1);
        assert_eq!(undone2["restoredSnapshot"], false);

        let after_undo2 = query_all_holdings(&w, Some(Broker::Ibkr), None);
        assert_eq!(after_undo2["rows"].as_array().unwrap().len(), 2);
        assert_eq!(after_undo2["cashBalances"][0]["amount"], 20000.0);

        // Now batch1 can be undone cleanly, leaving the account empty.
        assert_eq!(undo_batch(&w, &batch1).unwrap()["restoredHoldings"], 0);
        assert!(undo_batch(&w, &batch1)
            .unwrap_err()
            .contains("portfolioBatchAlreadyUndone"));

        let empty = query_snapshots(
            &w,
            QuerySnapshotsArgs {
                broker: None,
                account_id: None,
                limit: 30,
            },
            Caller::Agent,
        )
        .unwrap();
        assert!(empty["rows"].as_array().unwrap().is_empty());
    }

    #[test]
    fn rejects_invalid_inputs_and_option_mismatches() {
        let w = Warehouse::temporary();
        for bad in [
            json!({"broker": "Interactive Brokers", "positions": []}),
            json!({"broker": "ibkr", "positions": [{"symbol": "AAPL", "assetClass": "STK", "quantity": 10}]}),
            json!({"broker": "ibkr", "positions": [{"symbol": "AAPL", "quantity": 10, "expiry": "2026-06-19"}]}),
            json!({"broker": "ibkr", "baseCurrency": "US", "positions": []}),
            json!({"broker": "ibkr", "baseCurrency": "123", "positions": []}),
            json!({"broker": "ibkr", "positions": [{"symbol": "AAPL", "assetClass": "option", "quantity": 1, "strike": 0.0}]}),
            json!({"broker": "ibkr", "notes": "x".repeat(601), "positions": []}),
            json!({"broker": "ibkr", "accountId": "Bearer secret-token", "positions": []}),
            // Omitting `positions` must be rejected rather than silently liquidating holdings.
            json!({"broker": "ibkr", "totalCash": 50_000.0}),
        ] {
            assert!(sync_batch(&w, bad, "codex").is_err());
        }
        // Verify JSON Schema publishes strict enum + pattern + range constraints and requires `positions`.
        let schema = save_tool_definition().parameters;
        let text = schema.to_string();
        assert!(text.contains("\"ibkr\"") && text.contains("\"other\""));
        assert!(text.contains("exclusiveMinimum") && text.contains("^[A-Za-z]{3}$"));
        let required = schema["required"].as_array().unwrap();
        assert!(required.iter().any(|v| v == "broker"));
        assert!(required.iter().any(|v| v == "positions"));

        // Validation errors emit localized keys/payloads rather than raw language-specific text.
        let bad_date = sync_batch(
            &w,
            json!({"broker": "ibkr", "asOf": "2026-02-30", "positions": []}),
            "codex",
        )
        .unwrap_err();
        let bad_date_json: Value = serde_json::from_str(&bad_date).unwrap();
        assert_eq!(bad_date_json["key"], "error.portfolioInvalidDate");
        assert_eq!(bad_date_json["params"]["field"], "asOf");
        assert_eq!(bad_date_json["params"]["value"], "2026-02-30");

        let bad_account = sync_batch(
            &w,
            json!({"broker": "ibkr", "accountId": "Bearer secret", "positions": []}),
            "codex",
        )
        .unwrap_err();
        assert_eq!(bad_account, "error.portfolioInvalidAccountId");
    }

    #[test]
    fn multi_account_isolation_and_same_day_resync_undo() {
        let w = Warehouse::temporary();
        let a1_batch = sync_account(
            &w,
            "ibkr",
            "U***1111",
            "2026-03-15",
            100_000.0,
            20_000.0,
            json!([{"symbol": "NVDA", "quantity": 100, "avgCost": 120.0, "marketPrice": 150.0}]),
        )["batchId"]
            .as_str()
            .unwrap()
            .to_owned();
        sync_account(
            &w,
            "ibkr",
            "U***2222",
            "2026-03-15",
            50_000.0,
            10_000.0,
            json!([{"symbol": "AAPL", "quantity": 200, "avgCost": 190.0, "marketPrice": 200.0}]),
        );

        // Re-sync Account A on the same day with an extra position.
        let a2 = sync_account(
            &w,
            "ibkr",
            "U***1111",
            "2026-03-15",
            105_000.0,
            15_000.0,
            json!([
                {"symbol": "NVDA", "quantity": 100, "avgCost": 120.0, "marketPrice": 150.0},
                {"symbol": "GOOG", "quantity": 50, "avgCost": 170.0, "marketPrice": 180.0}
            ]),
        );
        assert_eq!(a2["summary"]["netLiquidationDelta"], 5000.0);
        assert_eq!(a2["diff"]["addedCount"], 1);
        assert_eq!(a2["diff"]["unchangedCount"], 1);
        let a2_batch = a2["batchId"].as_str().unwrap().to_owned();

        // Syncing another broker later must not block Account A's LIFO undo.
        sync_account(
            &w,
            "futu",
            "HK-88",
            "2026-03-16",
            300_000.0,
            100_000.0,
            json!([{"symbol": "0700.HK", "market": "HK", "quantity": 500, "avgCost": 360.0, "marketPrice": 400.0}]),
        );

        let undone = undo_batch(&w, &a2_batch).unwrap();
        assert_eq!(undone["restoredSnapshot"], true);
        assert_eq!(undone["restoredHoldings"], 1);

        let a_snaps = query_snapshots(
            &w,
            QuerySnapshotsArgs {
                broker: Some(Broker::Ibkr),
                account_id: Some("U***1111".into()),
                limit: 10,
            },
            Caller::Agent,
        )
        .unwrap();
        assert_eq!(a_snaps["rows"][0]["net_liquidation"], 100_000.0);
        assert_eq!(
            query_all_holdings(&w, Some(Broker::Ibkr), Some("U***2222"))["rows"][0]["symbol"],
            "AAPL"
        );
        assert_eq!(undo_batch(&w, &a1_batch).unwrap()["restoredHoldings"], 0);
    }

    #[test]
    fn short_positions_negative_margin_cash_and_full_liquidation() {
        let w = Warehouse::temporary();
        let synced = sync_batch(
            &w,
            json!({
                "broker": "ibkr",
                "accountId": "U***7777",
                "accountType": "margin",
                "baseCurrency": "USD",
                "asOf": "2026-03-20T14:30:00Z",
                "netLiquidation": 84_507.05,
                "totalCash": -5492.95,
                "notes": "x".repeat(600),
                "positions": [
                    {"symbol": "tsla", "assetClass": "equity", "market": "US", "quantity": -100, "avgCost": 250.0, "marketPrice": 225.0},
                    {
                        "symbol": "NVDA 20260619 120 P",
                        "underlying": "nvda",
                        "assetClass": "option",
                        "market": "US",
                        "quantity": -2,
                        "costBasis": -1200.0,
                        "marketValue": -800.0,
                        "expiry": "2026-06-19",
                        "strike": 120.0,
                        "putCall": "P"
                    }
                ]
            }),
            "codex",
        )
        .unwrap();

        assert_eq!(synced["broker"], "ibkr");
        assert_eq!(synced["accountType"], "margin");
        assert_eq!(synced["summary"]["totalCash"], -5492.95);

        let holdings = query_all_holdings(&w, Some(Broker::Ibkr), Some("U***7777"));
        let tsla = holdings["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["symbol"] == "TSLA")
            .unwrap();
        // Short 100 @ 250 -> now 225 => cost_basis=-25000, market_value=-22500, pnl=+2500 (+10%)
        assert_eq!(tsla["cost_basis"], -25_000.0);
        assert_eq!(tsla["market_value"], -22_500.0);
        assert_eq!(tsla["unrealized_pnl"], 2500.0);
        assert_eq!(tsla["unrealized_pnl_pct"], 10.0);

        // Full liquidation (positions: []) removes all open positions and can be undone cleanly.
        let liquidated = sync_account(
            &w,
            "ibkr",
            "U***7777",
            "2026-03-21",
            90_000.0,
            90_000.0,
            json!([]),
        );
        assert_eq!(liquidated["summary"]["positionsCount"], 0);
        assert_eq!(liquidated["diff"]["removedCount"], 2);
        let liq_batch = liquidated["batchId"].as_str().unwrap();
        assert_eq!(undo_batch(&w, liq_batch).unwrap()["restoredHoldings"], 2);
    }

    #[tokio::test]
    async fn sources_tools_enforce_agent_byte_budget_and_serve_full_dashboard_and_snapshots() {
        let s = Sources::default();
        let positions: Vec<Value> = (0..250)
            .map(|i| {
                json!({
                    "symbol": format!("SYM{i:03}"),
                    "name": format!("Example Holdings Corporation #{i:03}"),
                    "assetClass": "equity",
                    "quantity": (i + 1) as f64 * 10.0,
                    "avgCost": 50.0,
                    "marketPrice": 55.0 + (i % 10) as f64
                })
            })
            .collect();

        let receipt = sync_batch(
            &s.warehouse,
            json!({
                "broker": "ibkr",
                "accountId": "U***BIG",
                "asOf": "2026-03-25",
                "totalCash": 100_000,
                "positions": positions
            }),
            "codex",
        )
        .unwrap();
        assert_eq!(receipt["summary"]["positionsCount"], 250);
        assert!(receipt.to_string().len() < 32 * 1024);

        // Agent caller gets byte-budget truncated rows; Dashboard gets all 250 rows intact.
        let agent_out = s
            .run(
                Caller::Agent,
                "portfolio_holdings",
                json!({"connection": "portfolio", "limit": 500}),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(agent_out["truncated"], true);
        assert!(agent_out.to_string().len() < 60 * 1024);
        assert!(!agent_out["rows"].as_array().unwrap().is_empty());

        let dash_out = s
            .run(
                Caller::Dashboard,
                "portfolio_holdings",
                json!({"connection": "portfolio", "limit": 500}),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(dash_out["truncated"], false);
        assert_eq!(dash_out["rows"].as_array().unwrap().len(), 250);

        let snapshots = s
            .run(
                Caller::Agent,
                "portfolio_snapshots",
                json!({"connection": "portfolio"}),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(snapshots["rows"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn sync_preserves_high_precision_fractional_quantities_and_diffs() {
        let w = Warehouse::temporary();

        let first = sync_batch(
            &w,
            json!({
                "broker": "robinhood",
                "accountId": "crypto-1",
                "asOf": "2026-03-10",
                "positions": [
                    {
                        "symbol": "BTC",
                        "name": "Bitcoin",
                        "assetClass": "crypto",
                        "market": "GLOBAL",
                        "quantity": 0.00001,
                        "avgCost": 95000.0,
                        "marketPrice": 100000.0
                    }
                ]
            }),
            "codex",
        )
        .unwrap();

        assert_eq!(first["diff"]["added"][0]["quantity"], 0.00001);
        assert_eq!(first["topHoldings"][0]["quantity"], 0.00001);
        assert_eq!(first["topHoldings"][0]["marketValue"], 1.0);

        let stored_first = query_all_holdings(&w, Some(Broker::Robinhood), None);
        assert_eq!(stored_first["rows"][0]["quantity"], 0.00001);
        assert_eq!(stored_first["rows"][0]["market_value"], 1.0);

        let second = sync_batch(
            &w,
            json!({
                "broker": "robinhood",
                "accountId": "crypto-1",
                "asOf": "2026-03-11",
                "positions": [
                    {
                        "symbol": "BTC",
                        "name": "Bitcoin",
                        "assetClass": "crypto",
                        "market": "GLOBAL",
                        "quantity": 0.000025,
                        "avgCost": 96000.0,
                        "marketPrice": 100000.0
                    }
                ]
            }),
            "codex",
        )
        .unwrap();

        assert_eq!(second["diff"]["changedCount"], 1);
        assert_eq!(second["diff"]["unchangedCount"], 0);
        assert_eq!(second["diff"]["changed"][0]["previousQuantity"], 0.00001);
        assert_eq!(second["diff"]["changed"][0]["quantity"], 0.000025);
        let delta = second["diff"]["changed"][0]["quantityDelta"]
            .as_f64()
            .unwrap();
        assert!((delta - 0.000015).abs() < 1e-12);
        assert_eq!(second["topHoldings"][0]["quantity"], 0.000025);
        assert_eq!(second["topHoldings"][0]["marketValue"], 2.5);

        let third = sync_batch(
            &w,
            json!({
                "broker": "robinhood",
                "accountId": "crypto-1",
                "asOf": "2026-03-12",
                "positions": [
                    {
                        "symbol": "BTC",
                        "name": "Bitcoin",
                        "assetClass": "crypto",
                        "market": "GLOBAL",
                        "quantity": 0.000025,
                        "avgCost": 96000.0,
                        "marketPrice": 100000.0
                    }
                ]
            }),
            "codex",
        )
        .unwrap();

        assert_eq!(third["diff"]["changedCount"], 0);
        assert_eq!(third["diff"]["unchangedCount"], 1);

        // Low-priced crypto unit prices (< 0.0001) must also preserve full precision.
        let micro = sync_batch(
            &w,
            json!({
                "broker": "robinhood",
                "accountId": "crypto-micro",
                "asOf": "2026-03-12",
                "positions": [
                    {
                        "symbol": "PEPE",
                        "name": "Pepe",
                        "assetClass": "crypto",
                        "market": "GLOBAL",
                        "quantity": 1_000_000.0,
                        "avgCost": 0.000008,
                        "marketPrice": 0.00001
                    }
                ]
            }),
            "codex",
        )
        .unwrap();
        assert_eq!(micro["topHoldings"][0]["avgCost"], 0.000008);
        assert_eq!(micro["topHoldings"][0]["marketPrice"], 0.00001);
        assert_eq!(micro["topHoldings"][0]["marketValue"], 10.0);

        let stored_micro = query_all_holdings(&w, Some(Broker::Robinhood), Some("crypto-micro"));
        assert_eq!(stored_micro["rows"][0]["avg_cost"], 0.000008);
        assert_eq!(stored_micro["rows"][0]["market_price"], 0.00001);
        assert_eq!(stored_micro["rows"][0]["cost_basis"], 8.0);
        assert_eq!(stored_micro["rows"][0]["market_value"], 10.0);
    }

    #[test]
    fn rejects_stale_as_of_and_missing_positions_without_mutating_state() {
        let w = Warehouse::temporary();

        let latest = sync_account(
            &w,
            "ibkr",
            "U***5555",
            "2026-03-30",
            120_000.0,
            20_000.0,
            json!([{"symbol": "NVDA", "quantity": 100, "avgCost": 120.0, "marketPrice": 150.0}]),
        );
        let latest_batch = latest["batchId"].as_str().unwrap().to_owned();

        // Syncing an older asOf must fail atomically and leave 2026-03-30 holdings/cash intact.
        let stale_err = sync_batch(
            &w,
            json!({
                "broker": "ibkr",
                "accountId": "U***5555",
                "asOf": "2026-03-29",
                "netLiquidation": 110_000.0,
                "totalCash": 10_000.0,
                "positions": [
                    {"symbol": "AAPL", "quantity": 50, "avgCost": 190.0, "marketPrice": 200.0}
                ]
            }),
            "codex",
        )
        .unwrap_err();
        let err_json: Value = serde_json::from_str(&stale_err).unwrap();
        assert_eq!(err_json["key"], "error.portfolioStaleSnapshot");
        assert_eq!(err_json["params"]["asOf"], "2026-03-29");
        assert_eq!(err_json["params"]["latest"], "2026-03-30");

        // Omitting `positions` on an account with holdings must also fail without clearing holdings.
        assert!(sync_batch(
            &w,
            json!({
                "broker": "ibkr",
                "accountId": "U***5555",
                "asOf": "2026-03-31",
                "netLiquidation": 125_000.0,
                "totalCash": 25_000.0
            }),
            "codex",
        )
        .is_err());

        // Account holdings, cash, and snapshots remain untouched at 2026-03-30.
        let holdings = query_all_holdings(&w, Some(Broker::Ibkr), Some("U***5555"));
        assert_eq!(holdings["asOf"], "2026-03-30");
        assert_eq!(holdings["rows"].as_array().unwrap().len(), 1);
        assert_eq!(holdings["rows"][0]["symbol"], "NVDA");
        assert_eq!(holdings["cashBalances"][0]["amount"], 20_000.0);

        let snapshots = query_snapshots(
            &w,
            QuerySnapshotsArgs {
                broker: Some(Broker::Ibkr),
                account_id: Some("U***5555".into()),
                limit: 10,
            },
            Caller::Agent,
        )
        .unwrap();
        assert_eq!(snapshots["rows"].as_array().unwrap().len(), 1);
        assert_eq!(snapshots["rows"][0]["as_of"], "2026-03-30");

        // After undoing 2026-03-30, syncing 2026-03-29 succeeds cleanly.
        assert_eq!(undo_batch(&w, &latest_batch).unwrap()["undone"], true);
        let backfilled = sync_account(
            &w,
            "ibkr",
            "U***5555",
            "2026-03-29",
            110_000.0,
            10_000.0,
            json!([{"symbol": "AAPL", "quantity": 50, "avgCost": 190.0, "marketPrice": 200.0}]),
        );
        assert_eq!(backfilled["asOf"], "2026-03-29");
    }

    #[test]
    fn distinguishes_dual_listed_positions_by_market_and_currency() {
        let w = Warehouse::temporary();

        // One IBKR account holding both SAP US ADR (USD) and SAP German ordinary shares (EUR).
        let first = sync_batch(
            &w,
            json!({
                "broker": "ibkr",
                "accountId": "U***7777",
                "baseCurrency": "USD",
                "asOf": "2026-03-28",
                "netLiquidation": 50_000.0,
                "totalCash": 5_000.0,
                "positions": [
                    {
                        "symbol": "SAP",
                        "assetClass": "equity",
                        "market": "US",
                        "currency": "USD",
                        "quantity": 100.0,
                        "avgCost": 250.0,
                        "marketPrice": 260.0
                    },
                    {
                        "symbol": "SAP",
                        "assetClass": "equity",
                        "market": "GLOBAL",
                        "currency": "EUR",
                        "quantity": 80.0,
                        "avgCost": 220.0,
                        "marketPrice": 230.0
                    }
                ]
            }),
            "codex",
        )
        .unwrap();
        assert_eq!(first["summary"]["positionsCount"], 2);

        // Changing only the EUR ordinary shares must diff independently without conflating the US ADR.
        let second = sync_batch(
            &w,
            json!({
                "broker": "ibkr",
                "accountId": "U***7777",
                "baseCurrency": "USD",
                "asOf": "2026-03-29",
                "netLiquidation": 55_000.0,
                "totalCash": 5_000.0,
                "positions": [
                    {
                        "symbol": "SAP",
                        "assetClass": "equity",
                        "market": "US",
                        "currency": "USD",
                        "quantity": 100.0,
                        "avgCost": 250.0,
                        "marketPrice": 265.0
                    },
                    {
                        "symbol": "SAP",
                        "assetClass": "equity",
                        "market": "GLOBAL",
                        "currency": "EUR",
                        "quantity": 95.0,
                        "avgCost": 222.0,
                        "marketPrice": 235.0
                    }
                ]
            }),
            "codex",
        )
        .unwrap();
        assert_eq!(second["diff"]["changedCount"], 1);
        assert_eq!(second["diff"]["unchangedCount"], 1);
        assert_eq!(second["diff"]["changed"][0]["quantityDelta"], 15.0);

        // Duplicate entries for the exact same listing (same symbol, class, market, currency) still fail.
        let dup_err = sync_batch(
            &w,
            json!({
                "broker": "ibkr",
                "accountId": "U***7777",
                "baseCurrency": "USD",
                "asOf": "2026-03-30",
                "positions": [
                    {"symbol": "SAP", "assetClass": "equity", "market": "US", "currency": "USD", "quantity": 10.0},
                    {"symbol": "SAP", "assetClass": "equity", "market": "US", "currency": "USD", "quantity": 20.0}
                ]
            }),
            "codex",
        )
        .unwrap_err();
        let dup_json: Value = serde_json::from_str(&dup_err).unwrap();
        assert_eq!(dup_json["key"], "error.portfolioDuplicatePosition");
    }

    #[tokio::test]
    async fn portfolio_risk_and_rebalance_check_enforce_profile_constraints() {
        let db = crate::store::open(std::path::Path::new(":memory:")).unwrap();
        let wh = Warehouse::temporary();
        let dir = wh.test_directory().to_owned();

        // Save enabled Profile with STRICT constraints.
        let profile: crate::methods::Method = serde_json::from_value(json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "revision": 0,
            "kind": "profile",
            "title": "投资画像",
            "body": "控制单股集中度与换手",
            "group": "",
            "tags": [],
            "scope": "",
            "quote": "",
            "enabled": true,
            "constraints": {
                "mode": "strict",
                "maxPositionWeightPct": 40.0,
                "maxOneWayTurnoverPct": 25.0
            },
            "updatedAt": ""
        }))
        .unwrap();
        db.change_method(profile, false).unwrap();

        // Sync current portfolio: AAPL 60%, NVDA 40%.
        sync_batch(
            &wh,
            json!({
                "broker": "ibkr",
                "accountId": "U1",
                "baseCurrency": "USD",
                "asOf": "2026-06-01",
                "netLiquidation": 100_000.0,
                "positions": [
                    {"symbol": "AAPL", "assetClass": "equity", "market": "US", "quantity": 300.0, "marketPrice": 200.0, "marketValue": 60_000.0},
                    {"symbol": "NVDA", "assetClass": "equity", "market": "US", "quantity": 400.0, "marketPrice": 100.0, "marketValue": 40_000.0}
                ]
            }),
            "codex",
        )
        .unwrap();

        // Seed 140 days of synthetic stock_daily closes for AAPL and NVDA.
        let start = NaiveDate::from_ymd_opt(2025, 11, 1).unwrap();
        wh.with(|conn| {
            let mut stmt = conn.prepare(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source) VALUES(?1,?2,?3,'2026-06-01T21:00:00Z','yahoo')",
            )?;
            let (mut pa, mut pn) = (180.0_f64, 90.0_f64);
            for i in 0..145u64 {
                let d = (start + chrono::Days::new(i)).to_string();
                pa *= (0.0005 + 0.012 * ((i as f64) * 0.2).sin()).exp();
                pn *= (0.0008 + 0.025 * ((i as f64) * 0.25 + 1.0).sin()).exp();
                stmt.execute(params!["AAPL", d, pa])?;
                stmt.execute(params!["NVDA", d, pn])?;
            }
            Ok(())
        })
        .unwrap();

        let summary = journal_holdings_summary(&wh).unwrap();
        assert_eq!(summary.len(), 2);
        assert_eq!(summary[0].symbol, "AAPL");
        assert_eq!(summary[0].weight_pct, Some(60.0));

        let cfg: crate::sources::Config =
            serde_json::from_value(json!({"disabled": ["yahoo", "stooq"], "feeds": []})).unwrap();
        let sources = crate::sources::Sources::with_warehouse(true, cfg, wh, &dir)
            .unwrap()
            .with_store(db);

        let risk = sources
            .run(
                Caller::Dashboard,
                "portfolio_risk",
                json!({"connection": "portfolio"}),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(risk["status"], "available");
        assert!(risk["annualizedVolatilityPct"].as_f64().unwrap() > 0.0);
        assert_eq!(risk["rows"].as_array().unwrap().len(), 2);

        // Violates strict constraints: NVDA target 55% > 40%, turnover 30% > 25%.
        let bad_plan = sources
            .run(
                Caller::Agent,
                "portfolio_rebalance_check",
                json!({
                    "connection": "portfolio",
                    "cashTargetWeightPct": 15.0,
                    "targetAllocations": [
                        {"symbol": "AAPL", "targetWeightPct": 30.0, "rationale": "trim"},
                        {"symbol": "NVDA", "targetWeightPct": 55.0, "rationale": "add"}
                    ]
                }),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(bad_plan["mode"], "strict");
        assert_eq!(bad_plan["passed"], false);
        assert!(bad_plan["violations"].as_array().unwrap().len() >= 2);
        assert!(bad_plan["proposedVolatilityPct"].as_f64().is_some());

        // Caller overrides (`mode: none` or looser strict limits) must never waive saved strict limits.
        let waived_attempt = sources
            .run(
                Caller::Agent,
                "portfolio_rebalance_check",
                json!({
                    "connection": "portfolio",
                    "cashTargetWeightPct": 15.0,
                    "constraints": {"mode": "none"},
                    "targetAllocations": [
                        {"symbol": "AAPL", "targetWeightPct": 30.0, "rationale": "trim"},
                        {"symbol": "NVDA", "targetWeightPct": 55.0, "rationale": "add"}
                    ]
                }),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(waived_attempt["mode"], "strict");
        assert_eq!(waived_attempt["passed"], false);
        assert!(waived_attempt["violations"].as_array().unwrap().len() >= 2);
        assert_eq!(
            waived_attempt["savedStrictConstraints"]["maxPositionWeightPct"],
            40.0
        );

        let loosened_attempt = sources
            .run(
                Caller::Agent,
                "portfolio_rebalance_check",
                json!({
                    "connection": "portfolio",
                    "cashTargetWeightPct": 15.0,
                    "constraints": {"mode": "strict", "maxPositionWeightPct": 90.0},
                    "targetAllocations": [
                        {"symbol": "AAPL", "targetWeightPct": 30.0, "rationale": "trim"},
                        {"symbol": "NVDA", "targetWeightPct": 55.0, "rationale": "add"}
                    ]
                }),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(loosened_attempt["mode"], "strict");
        assert_eq!(loosened_attempt["passed"], false);
        assert!(loosened_attempt["violations"].as_array().unwrap().len() >= 2);

        // Compliant plan: AAPL 40%, NVDA 40%, Cash 20% (turnover 20% <= 25%, max 40% <= 40%).
        let ok_plan = sources
            .run(
                Caller::Agent,
                "portfolio_rebalance_check",
                json!({
                    "connection": "portfolio",
                    "cashTargetWeightPct": 20.0,
                    "targetAllocations": [
                        {"symbol": "AAPL", "targetWeightPct": 40.0, "rationale": "rebalance"},
                        {"symbol": "NVDA", "targetWeightPct": 40.0, "rationale": "hold"}
                    ]
                }),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(ok_plan["passed"], true);
        assert!(ok_plan["violations"].as_array().unwrap().is_empty());

        // Alias symbol inputs (`NVDA.US`) must match canonical `NVDA` history in `portfolio_risk`.
        let alias_risk = sources
            .run(
                Caller::Agent,
                "portfolio_risk",
                json!({
                    "connection": "portfolio",
                    "positions": [
                        {"symbol": "AAPL.US", "weightPct": 60.0},
                        {"symbol": "NVDA.US", "weightPct": 40.0}
                    ]
                }),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(alias_risk["status"], "available");
        assert_eq!(alias_risk["coveragePct"], 100.0);

        // Full liquidation to 100% cash preserves before/after volatility comparison.
        let cash_plan = sources
            .run(
                Caller::Agent,
                "portfolio_rebalance_check",
                json!({
                    "connection": "portfolio",
                    "cashTargetWeightPct": 100.0,
                    "targetAllocations": []
                }),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(cash_plan["proposedVolatilityPct"], 0.0);
        assert!(cash_plan["currentVolatilityPct"].as_f64().unwrap() > 0.0);
        assert!(cash_plan["volatilityDeltaPp"].as_f64().unwrap() < 0.0);

        // Add a second account in HKD so aggregate weights across accounts cannot be computed.
        sync_batch(
            &sources.warehouse,
            json!({
                "broker": "futu",
                "accountId": "HK1",
                "baseCurrency": "HKD",
                "asOf": "2026-06-01",
                "netLiquidation": 500_000.0,
                "positions": [
                    {"symbol": "0700.HK", "assetClass": "equity", "market": "HK", "currency": "HKD", "quantity": 1000.0, "marketPrice": 400.0, "marketValue": 400_000.0}
                ]
            }),
            "codex",
        )
        .unwrap();

        let multi_cur_risk = sources
            .run(
                Caller::Agent,
                "portfolio_risk",
                json!({"connection": "portfolio"}),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(multi_cur_risk["status"], "insufficient_data");
        assert!(multi_cur_risk["annualizedVolatilityPct"].is_null());
        assert_eq!(multi_cur_risk["coveragePct"], 0.0);
        assert!(!multi_cur_risk["issues"].as_array().unwrap().is_empty());

        let multi_cur_rebal = sources
            .run(
                Caller::Agent,
                "portfolio_rebalance_check",
                json!({
                    "connection": "portfolio",
                    "cashTargetWeightPct": 20.0,
                    "targetAllocations": [
                        {"symbol": "AAPL", "targetWeightPct": 40.0},
                        {"symbol": "NVDA", "targetWeightPct": 40.0}
                    ]
                }),
                "",
                0,
            )
            .await
            .unwrap_err();
        let err_json: Value = serde_json::from_str(&multi_cur_rebal).unwrap();
        assert_eq!(err_json["key"], "error.portfolioWeightsUnavailable");

        // An options-only account must report insufficient_data rather than 0% cash volatility.
        sync_batch(
            &sources.warehouse,
            json!({
                "broker": "robinhood",
                "accountId": "OPT1",
                "baseCurrency": "USD",
                "asOf": "2026-06-01",
                "netLiquidation": 25_000.0,
                "positions": [{
                    "symbol": "NVDA260918C00150000",
                    "underlying": "NVDA",
                    "assetClass": "option",
                    "market": "US",
                    "currency": "USD",
                    "quantity": 5.0,
                    "marketPrice": 12.0,
                    "marketValue": 6_000.0,
                    "expiry": "2026-09-18",
                    "strike": 150.0,
                    "putCall": "C"
                }]
            }),
            "codex",
        )
        .unwrap();

        let opt_risk = sources
            .run(
                Caller::Agent,
                "portfolio_risk",
                json!({"connection": "portfolio", "broker": "robinhood", "accountId": "OPT1"}),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(opt_risk["status"], "insufficient_data");
        assert!(opt_risk["annualizedVolatilityPct"].is_null());
        assert_eq!(opt_risk["coveragePct"], 0.0);
        assert!(!opt_risk["issues"].as_array().unwrap().is_empty());

        let opt_rebal = sources
            .run(
                Caller::Agent,
                "portfolio_rebalance_check",
                json!({
                    "connection": "portfolio",
                    "broker": "robinhood",
                    "accountId": "OPT1",
                    "cashTargetWeightPct": 100.0,
                    "targetAllocations": []
                }),
                "",
                0,
            )
            .await
            .unwrap_err();
        let opt_err: Value = serde_json::from_str(&opt_rebal).unwrap();
        assert_eq!(opt_err["key"], "error.portfolioUnsupportedOptionPositions");
    }

    #[tokio::test]
    async fn portfolio_plan_enforces_fingerprint_coverage_strict_policy_and_three_way_diff() {
        let store = crate::store::open(std::path::Path::new(":memory:")).unwrap();
        let wh = Warehouse::temporary();
        let dir = wh.test_directory().to_owned();

        sync_batch(
            &wh,
            json!({
                "broker": "ibkr",
                "accountId": "U99",
                "baseCurrency": "USD",
                "asOf": "2026-06-10",
                "netLiquidation": 100_000.0,
                "totalCash": 40_000.0,
                "positions": [
                    {"symbol": "AAPL", "assetClass": "equity", "market": "US", "currency": "USD", "quantity": 200.0, "marketPrice": 200.0, "marketValue": 40_000.0},
                    {"symbol": "NVDA", "assetClass": "equity", "market": "US", "currency": "USD", "quantity": 200.0, "marketPrice": 100.0, "marketValue": 20_000.0}
                ]
            }),
            "codex",
        )
        .unwrap();

        // Save strict profile enforcing min cash >= 15% and max single position <= 50%.
        store
            .change_method(
                crate::methods::Method {
                    id: uuid::Uuid::new_v4().to_string(),
                    revision: 0,
                    kind: crate::methods::Kind::Profile,
                    title: "核心组合".into(),
                    body: "稳健核心".into(),
                    group: String::new(),
                    tags: vec![],
                    scope: String::new(),
                    quote: String::new(),
                    enabled: true,
                    constraints: Some(crate::methods::PortfolioConstraints {
                        mode: ConstraintMode::Strict,
                        min_cash_weight_pct: Some(15.0),
                        max_position_weight_pct: Some(50.0),
                        ..Default::default()
                    }),
                    clauses: vec![],
                    updated_at: String::new(),
                },
                false,
            )
            .unwrap();

        let sources = Sources::with_warehouse(true, crate::sources::Config::default(), wh, &dir)
            .unwrap()
            .with_store(store.clone());

        let holdings_out = sources
            .run(
                Caller::Agent,
                "portfolio_holdings",
                json!({"connection": "portfolio", "broker": "ibkr", "accountId": "U99"}),
                "",
                0,
            )
            .await
            .unwrap();
        let fp = holdings_out["contextFingerprint"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(fp.len(), 32);

        // 1. Stale fingerprint rejected
        let stale_err = build_portfolio_plan_proposal(
            &sources,
            0,
            json!({
                "title": "Rebalance",
                "broker": "ibkr",
                "accountId": "U99",
                "contextFingerprint": "deadbeefdeadbeef",
                "cashTargetWeightPct": 20.0,
                "targetAllocations": [
                    {"symbol": "AAPL", "targetWeightPct": 40.0, "rationale": "hold"},
                    {"symbol": "NVDA", "targetWeightPct": 40.0, "rationale": "add"}
                ],
                "rationale": "Add NVDA"
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(stale_err, "error.portfolioContextStale");

        // 2. Omitting held symbol (NVDA) rejected (exits must be explicit 0%)
        let miss_err = build_portfolio_plan_proposal(
            &sources,
            0,
            json!({
                "title": "Rebalance",
                "broker": "ibkr",
                "accountId": "U99",
                "contextFingerprint": fp,
                "cashTargetWeightPct": 60.0,
                "targetAllocations": [
                    {"symbol": "AAPL", "targetWeightPct": 40.0, "rationale": "hold"}
                ],
                "rationale": "Forgot NVDA"
            }),
        )
        .await
        .unwrap_err();
        assert!(miss_err.contains("error.portfolioPlanMissingHoldings"));

        // 3. Strict cash violation (< 15%) rejected
        let strict_err = build_portfolio_plan_proposal(
            &sources,
            0,
            json!({
                "title": "Too aggressive",
                "broker": "ibkr",
                "accountId": "U99",
                "contextFingerprint": fp,
                "cashTargetWeightPct": 10.0,
                "targetAllocations": [
                    {"symbol": "AAPL", "targetWeightPct": 45.0, "rationale": "add"},
                    {"symbol": "NVDA", "targetWeightPct": 45.0, "rationale": "add"}
                ],
                "rationale": "Low cash"
            }),
        )
        .await
        .unwrap_err();
        assert!(strict_err.contains("error.portfolioStrictPolicyViolation"));

        // 4. Valid plan v1 saves cleanly & v2 shows 3-way diff (previous target vs current actual vs new target)
        let prop1 = build_portfolio_plan_proposal(
            &sources,
            0,
            json!({
                "title": "Q2 Target",
                "broker": "ibkr",
                "accountId": "U99",
                "contextFingerprint": fp,
                "cashTargetWeightPct": 30.0,
                "targetAllocations": [
                    {"symbol": "AAPL", "targetWeightPct": 40.0, "rationale": "core"},
                    {"symbol": "NVDA", "targetWeightPct": 30.0, "rationale": "add"}
                ],
                "rationale": "Increase NVDA from 20% to 30%"
            }),
        )
        .await
        .unwrap();
        let plan1 = save_portfolio_plan(&sources.warehouse, &store, prop1).unwrap();
        assert_eq!(plan1.revision, 1);

        // Revision 2 trims NVDA target from 30% back to 20% (same as current actual 20% -> target_delta=-10, allocation_gap=0!)
        let prop2 = build_portfolio_plan_proposal(
            &sources,
            0,
            json!({
                "title": "Q2 Revised",
                "broker": "ibkr",
                "accountId": "U99",
                "contextFingerprint": fp,
                "cashTargetWeightPct": 40.0,
                "targetAllocations": [
                    {"symbol": "AAPL", "targetWeightPct": 40.0, "rationale": "core"},
                    {"symbol": "NVDA", "targetWeightPct": 20.0, "rationale": "hold at actual"}
                ],
                "rationale": "Lower NVDA target back to live 20%"
            }),
        )
        .await
        .unwrap();
        let nvda_row = prop2.rows.iter().find(|r| r.symbol == "NVDA").unwrap();
        assert_eq!(nvda_row.previous_target_weight_pct, Some(30.0));
        assert_eq!(nvda_row.current_weight_pct, 20.0);
        assert_eq!(nvda_row.target_weight_pct, 20.0);
        assert_eq!(nvda_row.target_delta_pp, Some(-10.0));
        assert_eq!(nvda_row.allocation_gap_pp, 0.0);
        let plan2 = save_portfolio_plan(&sources.warehouse, &store, prop2).unwrap();
        assert_eq!(plan2.revision, 2);
        assert_eq!(plan2.id, plan1.id);

        // Dashboard tool portfolio_plan_diff returns the live 3-way diff (both explicit scope and default scope fallback)
        let diff_out = sources
            .run(
                Caller::Dashboard,
                "portfolio_plan_diff",
                json!({"connection": "portfolio", "broker": "ibkr", "accountId": "U99"}),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(diff_out["hasPlan"], true);
        assert_eq!(diff_out["planRevision"], 2);
        let default_diff = sources
            .run(
                Caller::Dashboard,
                "portfolio_plan_diff",
                json!({"connection": "portfolio"}),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(default_diff["hasPlan"], true);
        assert_eq!(default_diff["accountScope"], "ibkr:U99");
        assert_eq!(default_diff["rows"].as_array().unwrap().len(), 2);
    }
}
