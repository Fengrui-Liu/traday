//! Brokerage portfolio warehouse: normalized account snapshots, latest multi-asset
//! holdings (equities, ETFs, options, funds, etc.), multi-currency cash balances,
//! automatic diff calculation against the previous sync, and atomic LIFO batch undo.
//!
//! Host security boundary: Traday never stores brokerage credentials, cookies, or OAuth
//! tokens. The user's local AI CLI reads balances/positions via its own authorized
//! brokerage MCP/Connector and calls `sync_portfolio` with structured snapshot data.
pub mod brokerages;
mod plan;
pub mod risk;

pub use plan::{
    build_portfolio_plan_proposal, compare_portfolio_plan, list_portfolio_plans,
    portfolio_context_fingerprint, save_portfolio_plan, PortfolioPlan, PortfolioPlanComparison,
    PortfolioPlanProposal,
};
pub(crate) use plan::{
    evaluate_target_portfolio, query_plan_diff, validate_rebalance_current,
    ProposePortfolioPlanArgs, PLAN_DIFF_COLUMNS,
};
#[cfg(test)]
pub use plan::{PlanAllocation, PlanDiffRow, ScenarioBridge};

use crate::{
    model::Result,
    tools::{
        i18n_err,
        portfolio::{QueryHoldingsArgs, QuerySnapshotsArgs},
        Caller,
    },
    warehouse::{mapped::mapped_row, Warehouse},
};
use chrono::{NaiveDate, Utc};
use risk::PositionWeight;
use rusqlite::{params, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Public columns exposed by `portfolio_holdings_history` view (excludes `batch_id`).
pub(crate) const PUBLIC_HOLDING_HISTORY_COLUMNS: &[&str] = &[
    "account_key",
    "as_of",
    "position_key",
    "broker",
    "account_id",
    "symbol",
    "asset_class",
    "market",
    "currency",
    "quantity",
    "market_value",
    "weight_pct",
    "unrealized_pnl",
    "unrealized_pnl_pct",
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
    pub twr_pct: Option<f64>,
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
    #[schemars(range(min = -100.0, max = 10000.0))]
    pub twr_pct: Option<f64>,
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
    #[serde(default)]
    twr_pct: Option<f64>,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredHoldingHistory {
    account_key: String,
    as_of: String,
    position_key: String,
    broker: String,
    account_id: String,
    symbol: String,
    asset_class: String,
    market: String,
    currency: String,
    quantity: f64,
    market_value: Option<f64>,
    weight_pct: Option<f64>,
    unrealized_pnl: Option<f64>,
    unrealized_pnl_pct: Option<f64>,
    batch_id: String,
    observed_at: String,
}

#[derive(Serialize, Deserialize)]
struct PortfolioBatchSnapshot {
    written_as_of: String,
    prior_snapshot: Option<StoredSnapshot>,
    prior_holdings: Vec<StoredHolding>,
    prior_cash: Vec<StoredCash>,
    #[serde(default)]
    has_history_snapshot: bool,
    #[serde(default)]
    prior_day_history: Vec<StoredHoldingHistory>,
    #[serde(default)]
    prior_day_captured: Option<(String, String)>,
}

pub(crate) async fn load_risk_closes(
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

/// Resolves point-in-time historical holding state (`held` / `cleared` / `not_held`) at each
/// journal entry's `session_date` strictly from captured dates in `_portfolio_holdings_history_days`
/// joined with `_portfolio_snapshots` and `_portfolio_holdings_history`, plus all non-option symbols
/// ever held in synced history. Multi-account weights are normalized using compatible-currency NAVs
/// rather than summing per-account percentages.
pub(crate) fn journal_historical_holdings(
    warehouse: &Warehouse,
    entries: &[crate::journal::JournalEntry],
) -> Result<(
    BTreeMap<String, crate::journal::HistoricalHolding>,
    Vec<String>,
)> {
    warehouse.with(|db| {
        struct AccountSnap {
            as_of: String,
            base_currency: String,
            net_liquidation: Option<f64>,
            captured: bool,
        }
        let mut snap_stmt = db.prepare(
            "SELECT s.account_key, s.as_of, s.base_currency, s.net_liquidation,
                    CASE WHEN d.as_of IS NOT NULL THEN 1 ELSE 0 END AS captured
             FROM _portfolio_snapshots s
             LEFT JOIN _portfolio_holdings_history_days d
               ON d.account_key = s.account_key AND d.as_of = s.as_of
             ORDER BY s.as_of ASC",
        )?;
        let mut snaps_by_acct: BTreeMap<String, Vec<AccountSnap>> = BTreeMap::new();
        for row in snap_stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                AccountSnap {
                    as_of: r.get(1)?,
                    base_currency: r.get(2)?,
                    net_liquidation: r.get(3)?,
                    captured: r.get::<_, i64>(4)? != 0,
                },
            ))
        })? {
            let (acct, snap) = row?;
            snaps_by_acct.entry(acct).or_default().push(snap);
        }
        if snaps_by_acct.is_empty() {
            return Ok((BTreeMap::new(), Vec::new()));
        }

        struct HistHoldingItem {
            broker: String,
            currency: String,
            quantity: f64,
            market_value: Option<f64>,
            weight_pct: Option<f64>,
            unrealized_pnl: Option<f64>,
            unrealized_pnl_pct: Option<f64>,
        }
        let mut hist_stmt = db.prepare(
            "SELECT h.account_key, h.as_of, h.broker, h.symbol, h.currency,
                    h.quantity, h.market_value, h.weight_pct, h.unrealized_pnl, h.unrealized_pnl_pct
             FROM _portfolio_holdings_history h
             INNER JOIN _portfolio_holdings_history_days d
               ON d.account_key = h.account_key AND d.as_of = h.as_of
             WHERE h.asset_class != 'option' AND ABS(h.quantity) > ?1
             ORDER BY h.as_of ASC",
        )?;
        let mut ever_held: BTreeSet<String> = BTreeSet::new();
        let mut by_acct_date_sym: BTreeMap<(String, String, String), Vec<HistHoldingItem>> =
            BTreeMap::new();
        let mut first_held_date: BTreeMap<String, String> = BTreeMap::new();

        for row in hist_stmt.query_map([QTY_EPSILON], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(3)?,
                HistHoldingItem {
                    broker: r.get(2)?,
                    currency: r.get(4)?,
                    quantity: r.get(5)?,
                    market_value: r.get(6)?,
                    weight_pct: r.get(7)?,
                    unrealized_pnl: r.get(8)?,
                    unrealized_pnl_pct: r.get(9)?,
                },
            ))
        })? {
            let (acct, as_of, sym, item) = row?;
            let canonical = crate::sources::Sources::canonical_symbol(&sym);
            if canonical.is_empty() {
                continue;
            }
            ever_held.insert(canonical.clone());
            first_held_date
                .entry(canonical.clone())
                .and_modify(|d| {
                    if as_of < *d {
                        *d = as_of.clone();
                    }
                })
                .or_insert_with(|| as_of.clone());
            by_acct_date_sym
                .entry((acct, as_of, canonical))
                .or_default()
                .push(item);
        }

        let mut out = BTreeMap::new();
        for entry in entries {
            let sym = crate::sources::Sources::canonical_symbol(&entry.symbol);
            let mut total_accounts = 0usize;
            let mut covered_snaps: Vec<(&str, &AccountSnap)> = Vec::new();
            for (acct, snaps) in &snaps_by_acct {
                if let Some(latest_any) = snaps
                    .iter()
                    .rfind(|s| s.as_of.as_str() <= entry.session_date.as_str())
                {
                    total_accounts += 1;
                    if latest_any.captured {
                        covered_snaps.push((acct.as_str(), latest_any));
                    }
                }
            }
            let covered_accounts = covered_snaps.len();
            if covered_accounts == 0 {
                continue;
            }
            let is_partial = covered_accounts < total_accounts;
            let coverage = if is_partial {
                crate::journal::HistoricalHoldingCoverage::Partial
            } else {
                crate::journal::HistoricalHoldingCoverage::Full
            };

            let as_of = covered_snaps
                .iter()
                .map(|(_, s)| s.as_of.as_str())
                .max()
                .unwrap_or("")
                .to_owned();
            let earliest_as_of = covered_snaps
                .iter()
                .map(|(_, s)| s.as_of.as_str())
                .min()
                .unwrap_or("")
                .to_owned();

            let single_currency_total_nav: Option<(&str, f64)> = (!is_partial)
                .then(|| {
                    covered_snaps
                        .first()
                        .filter(|(_, first)| {
                            !first.base_currency.is_empty()
                                && covered_snaps.iter().all(|(_, s)| {
                                    s.base_currency == first.base_currency
                                        && s.net_liquidation.is_some_and(|v| v > 0.0)
                                })
                        })
                        .map(|(_, first)| {
                            (
                                first.base_currency.as_str(),
                                covered_snaps
                                    .iter()
                                    .filter_map(|(_, s)| s.net_liquidation)
                                    .sum(),
                            )
                        })
                })
                .flatten();

            let mut matched_rows: Vec<&HistHoldingItem> = Vec::new();
            for (acct, snap) in &covered_snaps {
                if let Some(items) =
                    by_acct_date_sym.get(&((*acct).to_owned(), snap.as_of.clone(), sym.clone()))
                {
                    matched_rows.extend(items.iter());
                }
            }

            if !matched_rows.is_empty() {
                let brokers: BTreeSet<&str> =
                    matched_rows.iter().map(|r| r.broker.as_str()).collect();
                let total_qty: f64 = matched_rows.iter().map(|r| r.quantity).sum();
                let first_cur = matched_rows[0].currency.as_str();
                let same_cur = matched_rows.iter().all(|r| r.currency == first_cur);

                let nav_weight = |cur: &str, mv: Option<f64>| -> Option<f64> {
                    match (single_currency_total_nav, mv) {
                        (Some((nav_cur, total_nav)), Some(m))
                            if nav_cur == cur && total_nav > 0.0 =>
                        {
                            Some(round2((m / total_nav) * 100.0))
                        }
                        _ => None,
                    }
                };

                let total_mv = if same_cur && matched_rows.iter().all(|r| r.market_value.is_some())
                {
                    Some(matched_rows.iter().filter_map(|r| r.market_value).sum())
                } else {
                    None
                };

                // Never report a full-portfolio weight when some active accounts lack holdings history.
                let weight_pct = if is_partial {
                    None
                } else if covered_snaps.len() == 1 {
                    if matched_rows.len() == 1 {
                        matched_rows[0]
                            .weight_pct
                            .or_else(|| nav_weight(first_cur, matched_rows[0].market_value))
                    } else if let Some(w) = nav_weight(first_cur, total_mv) {
                        Some(w)
                    } else if matched_rows.iter().all(|r| r.weight_pct.is_some()) {
                        Some(round2(
                            matched_rows.iter().filter_map(|r| r.weight_pct).sum(),
                        ))
                    } else {
                        None
                    }
                } else if same_cur {
                    nav_weight(first_cur, total_mv)
                } else {
                    None
                };

                let unrealized_pnl_pct = if matched_rows.len() == 1 {
                    matched_rows[0].unrealized_pnl_pct
                } else if same_cur
                    && matched_rows
                        .iter()
                        .all(|r| r.market_value.is_some() && r.unrealized_pnl.is_some())
                {
                    let mv: f64 = matched_rows.iter().filter_map(|r| r.market_value).sum();
                    let pnl: f64 = matched_rows.iter().filter_map(|r| r.unrealized_pnl).sum();
                    let cost_basis = mv - pnl;
                    if cost_basis.abs() > 1e-6 {
                        Some(round2((pnl / cost_basis.abs()) * 100.0))
                    } else {
                        None
                    }
                } else {
                    None
                };

                out.insert(
                    entry.id.clone(),
                    crate::journal::HistoricalHolding {
                        status: crate::journal::HistoricalHoldingStatus::Held,
                        as_of,
                        earliest_as_of,
                        coverage,
                        covered_accounts,
                        total_accounts,
                        broker: brokers.into_iter().collect::<Vec<_>>().join("+"),
                        quantity: Some(round4(total_qty)),
                        weight_pct,
                        unrealized_pnl_pct,
                    },
                );
            } else if !is_partial {
                // Only assert Cleared / NotHeld when ALL active accounts at session_date have captured holdings history.
                let status = if first_held_date
                    .get(&sym)
                    .is_some_and(|first| first.as_str() < as_of.as_str())
                {
                    crate::journal::HistoricalHoldingStatus::Cleared
                } else {
                    crate::journal::HistoricalHoldingStatus::NotHeld
                };
                out.insert(
                    entry.id.clone(),
                    crate::journal::HistoricalHolding {
                        status,
                        as_of,
                        earliest_as_of,
                        coverage,
                        covered_accounts,
                        total_accounts,
                        broker: String::new(),
                        quantity: None,
                        weight_pct: None,
                        unrealized_pnl_pct: None,
                    },
                );
            }
        }

        Ok((out, ever_held.into_iter().collect()))
    })
}

fn holdings_summary(
    warehouse: &Warehouse,
    broker: Option<Broker>,
    account_id: Option<&str>,
) -> Result<Vec<crate::journal::JournalHolding>> {
    warehouse.with(|db| holdings_summary_with_conn(db, broker, account_id))
}

fn holdings_summary_with_conn(
    db: &rusqlite::Connection,
    broker: Option<Broker>,
    account_id: Option<&str>,
) -> rusqlite::Result<Vec<crate::journal::JournalHolding>> {
    let broker_filter = broker.map(enum_str);
    let account_filter = trim_opt(account_id).map(str::to_owned);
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
        let canonical = crate::sources::Sources::canonical_symbol(&h.symbol);
        let key = if canonical.is_empty() {
            h.symbol.clone()
        } else {
            canonical
        };
        by_sym.entry(key).or_default().push(h);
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
}

pub(crate) struct CurrentWeights {
    pub(crate) weights: Vec<PositionWeight>,
    pub(crate) unweighted_symbols: Vec<String>,
    pub(crate) unsupported_option_symbols: Vec<String>,
    pub(crate) latest_as_of: Option<String>,
}

pub(crate) fn current_position_weights(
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

const QTY_EPSILON: f64 = 1e-9;

pub(crate) fn round2(v: f64) -> f64 {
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
    let twr_pct = finite_opt(input.twr_pct, "twrPct")?;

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
        twr_pct: twr_pct.map(round2),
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
            let prior_day_history = read_day_holdings_history(&tx, &account_key, &as_of)?;
            let prior_day_captured = read_day_history_captured(&tx, &account_key, &as_of)?;

            replace_account_state(&tx, &account_key, &prepared_holdings, &prepared_cash)?;
            replace_day_holdings_history(
                &tx,
                &account_key,
                &as_of,
                &prepared_holdings,
                &batch_id,
                &observed_at,
            )?;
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
                has_history_snapshot: true,
                prior_day_history,
                prior_day_captured,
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
            twr_pct: snapshot_row.twr_pct,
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
        if rollback.has_history_snapshot {
            restore_day_holdings_history(
                &tx,
                &account_key,
                &rollback.written_as_of,
                &rollback.prior_day_history,
                rollback.prior_day_captured.as_ref(),
            )?;
        } else if let Some(prior) = rollback
            .prior_snapshot
            .as_ref()
            .filter(|p| p.as_of == rollback.written_as_of)
        {
            // Legacy pre-v8 batch undone after upgrade: reconstruct same-day holdings history
            // from the preserved `prior_snapshot` + `prior_holdings` instead of dropping it.
            let same_day_holdings: Vec<StoredHolding> = rollback
                .prior_holdings
                .iter()
                .filter(|h| h.as_of == prior.as_of)
                .cloned()
                .collect();
            if same_day_holdings.len() as i64 == prior.positions_count {
                replace_day_holdings_history(
                    &tx,
                    &account_key,
                    &prior.as_of,
                    &same_day_holdings,
                    &prior.batch_id,
                    &prior.observed_at,
                )?;
            } else {
                restore_day_holdings_history(&tx, &account_key, &rollback.written_as_of, &[], None)?;
            }
        } else {
            restore_day_holdings_history(&tx, &account_key, &rollback.written_as_of, &[], None)?;
        }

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

pub(crate) fn query_holdings(
    warehouse: &Warehouse,
    args: QueryHoldingsArgs,
    caller: Caller,
) -> Result<Value> {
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

pub(crate) fn query_snapshots(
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

mapped_row!(
    StoredSnapshot,
    "_portfolio_snapshots",
    PUBLIC_SNAPSHOT_COLUMNS,
    SNAPSHOT_COLS,
    snapshot_from_row,
    upsert_snapshot,
    [account_key, as_of],
    {
        account_key,
        as_of,
        broker,
        account_id,
        account_name,
        account_type,
        base_currency,
        net_liquidation,
        total_cash,
        market_value,
        unrealized_pnl,
        realized_pnl,
        day_pnl,
        buying_power,
        twr_pct,
        positions_count,
        source_provider,
        notes,
    }
);

mapped_row!(
    StoredHolding,
    "_portfolio_holdings",
    PUBLIC_HOLDING_COLUMNS,
    HOLDING_COLS,
    holding_from_row,
    insert_holding,
    [],
    {
        account_key,
        position_key,
        broker,
        account_id,
        symbol,
        underlying,
        name,
        asset_class,
        market,
        currency,
        quantity,
        avg_cost,
        market_price,
        cost_basis,
        market_value,
        unrealized_pnl,
        unrealized_pnl_pct,
        day_pnl,
        weight_pct,
        expiry,
        strike,
        put_call,
        as_of,
    }
);

mapped_row!(
    StoredCash,
    "_portfolio_cash",
    PUBLIC_CASH_COLUMNS,
    CASH_COLS,
    cash_from_row,
    insert_cash,
    [],
    {
        account_key,
        currency,
        broker,
        account_id,
        amount,
        base_equivalent,
        as_of,
    }
);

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

fn read_day_holdings_history(
    c: &rusqlite::Connection,
    account_key: &str,
    as_of: &str,
) -> rusqlite::Result<Vec<StoredHoldingHistory>> {
    let mut stmt = c.prepare(
        "SELECT account_key, as_of, position_key, broker, account_id, symbol,
                asset_class, market, currency, quantity, market_value, weight_pct,
                unrealized_pnl, unrealized_pnl_pct, batch_id, observed_at
         FROM _portfolio_holdings_history
         WHERE account_key=?1 AND as_of=?2",
    )?;
    let rows = stmt.query_map(params![account_key, as_of], |r| {
        Ok(StoredHoldingHistory {
            account_key: r.get(0)?,
            as_of: r.get(1)?,
            position_key: r.get(2)?,
            broker: r.get(3)?,
            account_id: r.get(4)?,
            symbol: r.get(5)?,
            asset_class: r.get(6)?,
            market: r.get(7)?,
            currency: r.get(8)?,
            quantity: r.get(9)?,
            market_value: r.get(10)?,
            weight_pct: r.get(11)?,
            unrealized_pnl: r.get(12)?,
            unrealized_pnl_pct: r.get(13)?,
            batch_id: r.get(14)?,
            observed_at: r.get(15)?,
        })
    })?;
    rows.collect()
}

fn insert_holding_history(
    tx: &rusqlite::Connection,
    h: &StoredHoldingHistory,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO _portfolio_holdings_history(
            account_key, as_of, position_key, broker, account_id, symbol,
            asset_class, market, currency, quantity, market_value, weight_pct,
            unrealized_pnl, unrealized_pnl_pct, batch_id, observed_at
         ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        params![
            h.account_key,
            h.as_of,
            h.position_key,
            h.broker,
            h.account_id,
            h.symbol,
            h.asset_class,
            h.market,
            h.currency,
            h.quantity,
            h.market_value,
            h.weight_pct,
            h.unrealized_pnl,
            h.unrealized_pnl_pct,
            h.batch_id,
            h.observed_at,
        ],
    )?;
    Ok(())
}

fn read_day_history_captured(
    tx: &rusqlite::Connection,
    account_key: &str,
    as_of: &str,
) -> rusqlite::Result<Option<(String, String)>> {
    tx.query_row(
        "SELECT batch_id, observed_at FROM _portfolio_holdings_history_days
         WHERE account_key=?1 AND as_of=?2",
        params![account_key, as_of],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

fn replace_day_holdings_history(
    tx: &rusqlite::Connection,
    account_key: &str,
    as_of: &str,
    holdings: &[StoredHolding],
    batch_id: &str,
    observed_at: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM _portfolio_holdings_history WHERE account_key=?1 AND as_of=?2",
        params![account_key, as_of],
    )?;
    for h in holdings {
        insert_holding_history(
            tx,
            &StoredHoldingHistory {
                account_key: h.account_key.clone(),
                as_of: as_of.to_owned(),
                position_key: h.position_key.clone(),
                broker: h.broker.clone(),
                account_id: h.account_id.clone(),
                symbol: h.symbol.clone(),
                asset_class: h.asset_class.clone(),
                market: h.market.clone(),
                currency: h.currency.clone(),
                quantity: h.quantity,
                market_value: h.market_value,
                weight_pct: h.weight_pct,
                unrealized_pnl: h.unrealized_pnl,
                unrealized_pnl_pct: h.unrealized_pnl_pct,
                batch_id: h.batch_id.clone(),
                observed_at: h.observed_at.clone(),
            },
        )?;
    }
    tx.execute(
        "INSERT INTO _portfolio_holdings_history_days(account_key, as_of, batch_id, observed_at)
         VALUES(?1, ?2, ?3, ?4)
         ON CONFLICT(account_key, as_of) DO UPDATE SET
           batch_id=excluded.batch_id, observed_at=excluded.observed_at",
        params![account_key, as_of, batch_id, observed_at],
    )?;
    Ok(())
}

fn restore_day_holdings_history(
    tx: &rusqlite::Connection,
    account_key: &str,
    as_of: &str,
    prior: &[StoredHoldingHistory],
    prior_captured: Option<&(String, String)>,
) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM _portfolio_holdings_history WHERE account_key=?1 AND as_of=?2",
        params![account_key, as_of],
    )?;
    for h in prior {
        insert_holding_history(tx, h)?;
    }
    match prior_captured {
        Some((batch_id, observed_at)) => {
            tx.execute(
                "INSERT INTO _portfolio_holdings_history_days(account_key, as_of, batch_id, observed_at)
                 VALUES(?1, ?2, ?3, ?4)
                 ON CONFLICT(account_key, as_of) DO UPDATE SET
                   batch_id=excluded.batch_id, observed_at=excluded.observed_at",
                params![account_key, as_of, batch_id, observed_at],
            )?;
        }
        None => {
            tx.execute(
                "DELETE FROM _portfolio_holdings_history_days WHERE account_key=?1 AND as_of=?2",
                params![account_key, as_of],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
