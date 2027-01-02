//! Versioned target portfolio plans, context staleness fingerprinting,
//! shared policy + EWMA risk evaluation, and 3-way allocation diff with comparable scenario bridge.
use super::{
    current_position_weights, enum_str, holdings_summary_with_conn, load_risk_closes,
    risk::{
        calculate_portfolio_risk, evaluate_constraints, evaluate_policy_clauses,
        ConstraintEvaluation, PortfolioRiskReport, PositionWeight,
    },
    round2, trim_opt, Broker, CurrentWeights,
};
use crate::{
    calendar::{fingerprint_hex, us_eastern_today},
    journal::JournalEntry,
    links::{CreateEntityLinkInput, EntityKind, LinkRelation},
    methods::{enabled_policy_bundle_with_conn, ConstraintMode, PolicyScope, PortfolioConstraints},
    model::Result,
    tools::{i18n_err, parse_validated},
    warehouse::Warehouse,
};
use chrono::Utc;
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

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
    pub funding_source_base_return_pct: Option<f64>,
    pub funded_target_base_return_pct: Option<f64>,
    pub funding_spread_pp: Option<f64>,
    pub missing_symbols: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PortfolioPlanComparison {
    pub plan: PortfolioPlan,
    pub as_of: String,
    pub previous_plan_revision: Option<i64>,
    pub rows: Vec<PlanDiffRow>,
    pub scenario_bridge: ScenarioBridge,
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
pub(crate) struct ProposePortfolioPlanArgs {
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

pub fn account_scope_key(broker: Option<Broker>, account_id: Option<&str>) -> String {
    match (broker, trim_opt(account_id)) {
        (Some(b), Some(id)) => format!("{}:{}", enum_str(b), id),
        (Some(b), None) => format!("{}:all", enum_str(b)),
        (None, Some(id)) => format!("all:{id}"),
        (None, None) => "all".into(),
    }
}

pub(crate) fn validate_rebalance_current(current: &CurrentWeights) -> Result<()> {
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
    Ok(())
}

fn merge_holding_attr(entry: &mut BTreeMap<String, String>, key: &str, value: String) {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return;
    }
    let replace = match entry.get(key) {
        None => true,
        Some(existing) if existing.trim().is_empty() => true,
        Some(existing) if key == "market" && existing.eq_ignore_ascii_case("OTHER") => {
            !trimmed.eq_ignore_ascii_case("OTHER")
        }
        _ => false,
    };
    if replace {
        entry.insert(key.into(), trimmed.to_owned());
    }
}

fn resolve_symbol_attributes<'a>(
    warehouse: &Warehouse,
    broker: Option<Broker>,
    account_id: Option<&str>,
    target_symbols: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeMap<String, BTreeMap<String, String>>> {
    let broker_filter = broker.map(enum_str);
    let account_filter = trim_opt(account_id).map(str::to_owned);
    let targets: BTreeSet<String> = target_symbols
        .into_iter()
        .map(crate::sources::Sources::canonical_symbol)
        .filter(|s| !s.is_empty())
        .collect();
    let mut out: BTreeMap<String, BTreeMap<String, String>> = warehouse.with(|db| {
        let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut load =
            |b: Option<&str>, a: Option<&str>, only_targets: bool| -> rusqlite::Result<()> {
                let mut stmt = db.prepare(
                    "SELECT symbol, market, asset_class, currency
                 FROM _portfolio_holdings
                 WHERE (?1 IS NULL OR broker = ?1)
                   AND (?2 IS NULL OR account_id = ?2)
                 ORDER BY as_of DESC",
                )?;
                let rows = stmt.query_map(params![b, a], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?;
                for row in rows {
                    let (sym, market, asset_class, currency) = row?;
                    let canonical = crate::sources::Sources::canonical_symbol(&sym);
                    if only_targets && !targets.contains(&canonical) {
                        continue;
                    }
                    let entry = out.entry(canonical).or_default();
                    merge_holding_attr(entry, "market", market);
                    merge_holding_attr(entry, "asset_class", asset_class);
                    merge_holding_attr(entry, "currency", currency);
                }
                Ok(())
            };
        load(broker_filter.as_deref(), account_filter.as_deref(), false)?;
        if broker_filter.is_some() || account_filter.is_some() {
            load(None, None, true)?;
        }
        Ok(out)
    })?;

    for sym in targets {
        let entry = out.entry(sym.clone()).or_default();
        let (inferred_market, inferred_currency) =
            crate::sources::infer_symbol_market_and_currency(&sym);
        if let Some(market) = inferred_market {
            merge_holding_attr(entry, "market", market.to_owned());
        }
        if let Some(currency) = inferred_currency {
            merge_holding_attr(entry, "currency", currency.to_owned());
        }
    }
    Ok(out)
}

fn strict_violation_err(violations: &[String]) -> String {
    let items: Vec<Value> = violations
        .iter()
        .map(|v| serde_json::from_str::<Value>(v).unwrap_or_else(|_| Value::String(v.clone())))
        .collect();
    i18n_err(
        "error.portfolioStrictPolicyViolation",
        json!({"violations": items}),
    )
}

fn normalize_and_validate_allocations(
    allocations: Vec<PlanAllocation>,
    current: &CurrentWeights,
) -> Result<Vec<PlanAllocation>> {
    if allocations.len() > 100 {
        return Err("error.portfolioConstraintInvalidWeights".into());
    }
    let mut normalized_allocs = Vec::with_capacity(allocations.len());
    let mut target_syms = BTreeSet::new();
    for mut alloc in allocations {
        alloc.symbol = crate::sources::Sources::canonical_symbol(&alloc.symbol);
        if alloc.symbol.is_empty()
            || alloc.symbol.len() > 36
            || !alloc.target_weight_pct.is_finite()
            || !(0.0..=100.0).contains(&alloc.target_weight_pct)
        {
            return Err("error.portfolioConstraintInvalidWeights".into());
        }
        alloc.rationale = alloc.rationale.trim().to_owned();
        if alloc.rationale.chars().count() > 600 {
            return Err("error.portfolioConstraintInvalidWeights".into());
        }
        alloc.entry_id = alloc
            .entry_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if alloc.entry_id.as_ref().is_some_and(|id| id.len() > 64)
            || alloc.entry_revision.is_some_and(|rev| rev < 1)
        {
            return Err("error.portfolioConstraintInvalidWeights".into());
        }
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
    Ok(normalized_allocs)
}

fn latest_journal_by_symbol(store: Option<&crate::store::Store>) -> BTreeMap<String, JournalEntry> {
    let mut latest: BTreeMap<String, JournalEntry> = BTreeMap::new();
    let Some(db) = store else {
        return latest;
    };
    let Ok(bundle) = db.journal_bundle() else {
        return latest;
    };
    let mut sorted = bundle.entries;
    sorted.sort_by(|a, b| {
        b.session_date
            .cmp(&a.session_date)
            .then_with(|| b.revision.cmp(&a.revision))
    });
    for entry in sorted {
        let sym = crate::sources::Sources::canonical_symbol(&entry.symbol);
        latest.entry(sym).or_insert(entry);
    }
    latest
}

pub(crate) struct TargetEvaluationOutcome {
    pub constraints: PortfolioConstraints,
    pub saved_strict_constraints: Option<PortfolioConstraints>,
    pub eval: ConstraintEvaluation,
    pub as_of: String,
    pub risk: PortfolioRiskReport,
    pub latest_journal: BTreeMap<String, JournalEntry>,
}

/// Unified deterministic evaluation pipeline shared by `portfolio_rebalance_check` and
/// `propose_portfolio_plan`: merges all enabled profile constraints (non-waivable strict),
/// computes EWMA risk, and evaluates all enabled `PolicyClause`s (Group, Portfolio, Research).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn evaluate_target_portfolio(
    sources: &crate::sources::Sources,
    epoch: u64,
    store: Option<&crate::store::Store>,
    broker: Option<Broker>,
    account_id: Option<&str>,
    current_weights: &[PositionWeight],
    targets: &[(String, f64, String)],
    cash_target_weight_pct: f64,
    override_constraints: Option<PortfolioConstraints>,
) -> Result<TargetEvaluationOutcome> {
    let active_store = store.or(sources.store.as_ref());
    let policy_bundle = if let Some(store) = active_store {
        store.enabled_policy_bundle()?
    } else {
        Default::default()
    };
    let saved_constraints = if let Some(store) = active_store {
        store.profile_constraints()?
    } else {
        None
    };
    let saved_strict = policy_bundle
        .constraints
        .iter()
        .find(|c| c.mode == ConstraintMode::Strict)
        .cloned();
    let (constraints, had_override) = match override_constraints {
        Some(override_c) => {
            override_c.validate()?;
            (override_c, true)
        }
        None => (saved_constraints.clone().unwrap_or_default(), false),
    };

    let mut eval = evaluate_constraints(
        &constraints,
        current_weights,
        targets,
        cash_target_weight_pct,
    )?;
    for extra_c in &policy_bundle.constraints {
        if !had_override && Some(extra_c) == saved_constraints.as_ref() {
            continue;
        }
        if had_override && extra_c.mode != ConstraintMode::Strict {
            continue;
        }
        let extra_eval =
            evaluate_constraints(extra_c, current_weights, targets, cash_target_weight_pct)?;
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
    let (closes, as_of) =
        load_risk_closes(sources, epoch, eval.rows.iter().map(|r| r.symbol.clone())).await;
    let risk = calculate_portfolio_risk(
        &as_of,
        &proposed_weights,
        &closes,
        (!current_weights.is_empty()).then_some(current_weights),
        None,
    );
    let symbol_attrs = resolve_symbol_attributes(
        &sources.warehouse,
        broker,
        account_id,
        eval.rows.iter().map(|r| r.symbol.as_str()),
    )
    .unwrap_or_default();
    let journal_enabled = sources
        .source_configured_enabled("journal", epoch)
        .unwrap_or(false);
    let latest_journal = if journal_enabled {
        latest_journal_by_symbol(active_store)
    } else {
        BTreeMap::new()
    };
    evaluate_policy_clauses(
        &policy_bundle.clauses,
        &mut eval,
        &symbol_attrs,
        risk.annualized_volatility_pct,
        &latest_journal,
    );

    Ok(TargetEvaluationOutcome {
        constraints,
        saved_strict_constraints: had_override.then_some(saved_strict).flatten(),
        eval,
        as_of,
        risk,
        latest_journal,
    })
}

fn fingerprint_from_conns(
    warehouse_db: &rusqlite::Connection,
    store_conn: Option<&rusqlite::Connection>,
    broker: Option<Broker>,
    account_id: Option<&str>,
) -> Result<String> {
    let scope = account_scope_key(broker, account_id);
    let broker_filter = broker.map(enum_str);
    let account_filter = trim_opt(account_id).map(str::to_owned);
    let mut parts: Vec<String> = vec![format!("scope:{scope}")];

    let holdings = holdings_summary_with_conn(warehouse_db, broker, account_id)
        .map_err(|_| "error.portfolioDb".to_owned())?;
    for h in &holdings {
        parts.push(format!(
            "h:{}:{:.4}:{:.2}:{}",
            crate::sources::Sources::canonical_symbol(&h.symbol),
            h.quantity,
            h.weight_pct.unwrap_or(-1.0),
            h.as_of
        ));
    }

    // Include full holding classification rows (including options and market/asset_class/currency)
    // so any metadata or option sync change invalidates stale plans.
    let attr_parts: Vec<String> = (|| -> rusqlite::Result<Vec<String>> {
        let mut stmt = warehouse_db.prepare(
            "SELECT account_key, symbol, asset_class, market, currency, quantity, as_of
             FROM _portfolio_holdings
             WHERE (?1 IS NULL OR broker = ?1)
               AND (?2 IS NULL OR account_id = ?2)
             ORDER BY account_key ASC, symbol ASC, asset_class ASC",
        )?;
        let rows = stmt.query_map(params![broker_filter, account_filter], |r| {
            Ok(format!(
                "a:{}:{}:{}:{}:{}:{:.4}:{}",
                r.get::<_, String>(0)?,
                crate::sources::Sources::canonical_symbol(&r.get::<_, String>(1)?),
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, f64>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })()
    .map_err(|_| "error.portfolioDb".to_owned())?;
    parts.extend(attr_parts);

    let cash_parts: Vec<String> = (|| -> rusqlite::Result<Vec<String>> {
        let mut stmt = warehouse_db.prepare(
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
    })()
    .map_err(|_| "error.portfolioDb".to_owned())?;
    parts.extend(cash_parts);

    if let Some(sc) = store_conn {
        let bundle = enabled_policy_bundle_with_conn(sc)?;
        for (id, rev) in &bundle.revisions {
            parts.push(format!("p:{id}:{rev}"));
        }
        if bundle
            .clauses
            .iter()
            .any(|c| c.scope == PolicyScope::Research)
        {
            let journal_parts: Vec<String> = (|| -> rusqlite::Result<Vec<String>> {
                let mut stmt = sc.prepare(
                    "SELECT id, MAX(revision)
                     FROM journal_entry_versions
                     GROUP BY id
                     ORDER BY id ASC",
                )?;
                let rows = stmt.query_map([], |r| {
                    Ok(format!(
                        "j:{}:{}",
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?
                    ))
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })()
            .map_err(|_| "error.journalDb".to_owned())?;
            parts.extend(journal_parts);
        }
    }

    let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    Ok(fingerprint_hex(&refs))
}

/// Deterministic staleness fingerprint combining current holdings, cash, and enabled policies.
pub fn portfolio_context_fingerprint(
    warehouse: &Warehouse,
    store: Option<&crate::store::Store>,
    broker: Option<Broker>,
    account_id: Option<&str>,
) -> Result<String> {
    warehouse.with(|db| {
        let sc = match store {
            Some(s) => match s.conn() {
                Ok(guard) => Some(guard),
                Err(e) => return Ok(Err(e)),
            },
            None => None,
        };
        Ok(fingerprint_from_conns(
            db,
            sc.as_deref(),
            broker,
            account_id,
        ))
    })?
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

/// Computes live 3-way comparison (previous revision target vs live holdings vs selected plan)
/// and comparable BASE scenario bridge for a persisted portfolio plan revision.
pub fn compare_portfolio_plan(
    warehouse: &Warehouse,
    store: Option<&crate::store::Store>,
    plan_id: &str,
    revision: i64,
) -> Result<PortfolioPlanComparison> {
    let trimmed_id = plan_id.trim();
    if trimmed_id.is_empty() || revision < 1 {
        return Err("error.portfolioPlanNotFound".into());
    }
    let (plan, prev_plan) = warehouse.with(|db| {
        let plan = db
            .query_row(
                "SELECT id, revision, account_scope, title, base_as_of, context_fingerprint,
                        cash_target_weight_pct, allocations_json, rationale,
                        risk_snapshot_json, policy_eval_json, status, created_at
                 FROM _portfolio_plans
                 WHERE id = ?1 AND revision = ?2",
                params![trimmed_id, revision],
                decode_plan_row,
            )
            .optional()?;
        let prev = match &plan {
            Some(p) => db
                .query_row(
                    "SELECT id, revision, account_scope, title, base_as_of, context_fingerprint,
                            cash_target_weight_pct, allocations_json, rationale,
                            risk_snapshot_json, policy_eval_json, status, created_at
                     FROM _portfolio_plans
                     WHERE account_scope = ?1
                       AND (created_at < ?2 OR (created_at = ?2 AND revision < ?3))
                     ORDER BY created_at DESC, revision DESC
                     LIMIT 1",
                    params![&p.account_scope, &p.created_at, p.revision],
                    decode_plan_row,
                )
                .optional()?,
            None => None,
        };
        Ok((plan, prev))
    })?;
    let Some(plan) = plan else {
        return Err("error.portfolioPlanNotFound".into());
    };
    let (eff_broker, eff_account) = parse_account_scope(&plan.account_scope);
    let current = current_position_weights(warehouse, eff_broker, eff_account.as_deref())?;
    let latest_journal = latest_journal_by_symbol(store);
    let (rows, scenario_bridge) = compute_diff_and_bridge(
        warehouse,
        &latest_journal,
        &current.weights,
        prev_plan.as_ref(),
        &plan.allocations,
        None,
    );
    Ok(PortfolioPlanComparison {
        as_of: current
            .latest_as_of
            .unwrap_or_else(|| plan.base_as_of.clone()),
        previous_plan_revision: prev_plan.map(|p| p.revision),
        plan,
        rows,
        scenario_bridge,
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
    latest_journal: &BTreeMap<String, JournalEntry>,
    current_weights: &[PositionWeight],
    previous_plan: Option<&PortfolioPlan>,
    targets: &[PlanAllocation],
    allowed_price_sources: Option<&[&str]>,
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

    let all_syms: BTreeSet<String> = curr_map
        .keys()
        .chain(prev_map.keys())
        .chain(targ_map.keys())
        .cloned()
        .collect();

    let (allow_yahoo, allow_stooq) = match allowed_price_sources {
        None => (1_i64, 1_i64),
        Some(list) => (
            i64::from(list.contains(&"yahoo")),
            i64::from(list.contains(&"stooq")),
        ),
    };
    let latest_closes: BTreeMap<String, f64> = if allow_yahoo == 0 && allow_stooq == 0 {
        BTreeMap::new()
    } else {
        warehouse
            .with(|db| {
                let mut out = BTreeMap::new();
                let mut stmt = db.prepare(
                    "SELECT close FROM stock_daily
                     WHERE symbol=?1
                       AND ((?2 = 1 AND source = 'yahoo') OR (?3 = 1 AND source = 'stooq'))
                     ORDER BY trade_date DESC LIMIT 1",
                )?;
                for sym in &all_syms {
                    if let Some(c) = stmt
                        .query_row(params![sym, allow_yahoo, allow_stooq], |r| {
                            r.get::<_, f64>(0)
                        })
                        .optional()?
                    {
                        out.insert(sym.clone(), c);
                    }
                }
                Ok(out)
            })
            .unwrap_or_default()
    };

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
        // Weighted average comparable BASE return of trimmed/exited stock weights vs increased/new stock weights.
        let mut sold_weight = 0.0_f64;
        let mut sold_weighted_ret = 0.0_f64;
        let mut bought_weight = 0.0_f64;
        let mut bought_weighted_ret = 0.0_f64;
        for row in &rows {
            let Some(ret) = row.base_scenario_return_pct else {
                continue;
            };
            if row.allocation_gap_pp < -0.01 {
                let w = -row.allocation_gap_pp;
                sold_weight += w;
                sold_weighted_ret += w * ret;
            } else if row.allocation_gap_pp > 0.01 {
                let w = row.allocation_gap_pp;
                bought_weight += w;
                bought_weighted_ret += w * ret;
            }
        }
        let funding_source_base_return_pct =
            (sold_weight > 0.01).then(|| round2(sold_weighted_ret / sold_weight));
        let funded_target_base_return_pct =
            (bought_weight > 0.01).then(|| round2(bought_weighted_ret / bought_weight));
        let funding_spread_pp = match (
            funded_target_base_return_pct,
            funding_source_base_return_pct,
        ) {
            (Some(target_ret), Some(source_ret)) => Some(round2(target_ret - source_ret)),
            _ => None,
        };
        ScenarioBridge {
            comparable: true,
            comparability_key,
            current_base_return_pct: Some(cb),
            proposed_base_return_pct: Some(pb),
            delta_pp: Some(round2(pb - cb)),
            funding_source_base_return_pct,
            funded_target_base_return_pct,
            funding_spread_pp,
            missing_symbols,
        }
    } else {
        ScenarioBridge {
            comparable: false,
            comparability_key,
            current_base_return_pct: None,
            proposed_base_return_pct: None,
            delta_pp: None,
            funding_source_base_return_pct: None,
            funded_target_base_return_pct: None,
            funding_spread_pp: None,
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
    validate_rebalance_current(&current)?;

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
    let normalized_allocs =
        normalize_and_validate_allocations(parsed.target_allocations, &current)?;

    // Hard invariant 3: Evaluate all enabled profile constraints + PolicyClauses + EWMA risk
    let targets_tuples: Vec<(String, f64, String)> = normalized_allocs
        .iter()
        .map(|a| (a.symbol.clone(), a.target_weight_pct, a.rationale.clone()))
        .collect();
    let outcome = evaluate_target_portfolio(
        sources,
        epoch,
        sources.store.as_ref(),
        parsed.broker,
        parsed.account_id.as_deref(),
        &current.weights,
        &targets_tuples,
        parsed.cash_target_weight_pct,
        None,
    )
    .await?;

    if outcome.eval.mode == ConstraintMode::Strict && !outcome.eval.passed {
        return Err(strict_violation_err(&outcome.eval.violations));
    }

    // Re-verify context fingerprint after asynchronous risk-price evaluation so concurrent
    // holdings syncs or policy edits invalidate the proposal instead of emitting stale state.
    let post_fp = portfolio_context_fingerprint(
        &sources.warehouse,
        sources.store.as_ref(),
        parsed.broker,
        parsed.account_id.as_deref(),
    )?;
    if post_fp != live_fp {
        return Err("error.portfolioContextStale".into());
    }

    let scope = account_scope_key(parsed.broker, parsed.account_id.as_deref());
    let prev_plan = latest_active_plans(&sources.warehouse, &scope, 1)?
        .into_iter()
        .next();
    let price_sources = sources.configured_price_sources(epoch).unwrap_or_default();
    let (diff_rows, scenario_bridge) = compute_diff_and_bridge(
        &sources.warehouse,
        &outcome.latest_journal,
        &current.weights,
        prev_plan.as_ref(),
        &normalized_allocs,
        Some(price_sources.as_slice()),
    );

    Ok(PortfolioPlanProposal {
        title,
        account_scope: scope,
        broker: parsed.broker,
        account_id: parsed.account_id,
        base_as_of: current.latest_as_of.unwrap_or(outcome.as_of),
        context_fingerprint: live_fp,
        cash_target_weight_pct: round2(parsed.cash_target_weight_pct),
        allocations: normalized_allocs,
        rationale,
        rows: diff_rows,
        previous_plan_id: prev_plan.as_ref().map(|p| p.id.clone()),
        previous_plan_revision: prev_plan.as_ref().map(|p| p.revision),
        current_volatility_pct: outcome.risk.previous_annualized_volatility_pct,
        proposed_volatility_pct: outcome.risk.annualized_volatility_pct,
        volatility_delta_pp: outcome.risk.allocation_effect_pct_point,
        risk_issues: outcome.risk.issues,
        policy_mode: outcome.eval.mode,
        policy_passed: outcome.eval.passed,
        policy_violations: outcome.eval.violations,
        scenario_bridge,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn insert_portfolio_plan_if_fresh(
    warehouse: &Warehouse,
    store: &crate::store::Store,
    broker: Option<Broker>,
    account_id: Option<&str>,
    expected_fp: &str,
    scope: &str,
    title: &str,
    base_as_of: &str,
    cash_target: f64,
    alloc_json: &str,
    rationale: &str,
    risk_json: &str,
    eval_json: &str,
    created_at: &str,
) -> Result<(String, i64)> {
    warehouse.with(|db| {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Acquire store mutex in strict lock order (warehouse -> store) and hold across the
        // freshness check and commit so neither a concurrent holdings sync nor a policy/journal
        // edit can race between re-evaluation and persistence.
        let store_conn = match store.conn() {
            Ok(guard) => guard,
            Err(e) => return Ok(Err(e)),
        };
        let current_fp = match fingerprint_from_conns(&tx, Some(&store_conn), broker, account_id) {
            Ok(fp) => fp,
            Err(e) => return Ok(Err(e)),
        };
        if current_fp != expected_fp {
            return Ok(Err("error.portfolioContextStale".into()));
        }
        let latest: Option<(String, i64)> = tx
            .query_row(
                "SELECT id, revision FROM _portfolio_plans
                 WHERE account_scope = ?1
                 ORDER BY created_at DESC, revision DESC LIMIT 1",
                [scope],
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
                scope,
                title,
                base_as_of,
                expected_fp,
                cash_target,
                alloc_json,
                rationale,
                risk_json,
                eval_json,
                created_at,
            ],
        )?;
        tx.commit()?;
        drop(store_conn);
        Ok(Ok((plan_id, next_rev)))
    })?
}

/// Persists a user-confirmed `PortfolioPlanProposal` as an immutable append-only revision in
/// `_portfolio_plans` after re-validating every portfolio invariant from trusted host state:
/// context fingerprint, weight closure (100%), active-holding coverage, and all enabled strict
/// constraints and declarative `PolicyClause` rules. Caller-supplied policy/risk summaries are ignored.
pub async fn save_portfolio_plan(
    sources: &crate::sources::Sources,
    store: &crate::store::Store,
    proposal: PortfolioPlanProposal,
) -> Result<PortfolioPlan> {
    let title = proposal.title.trim().to_owned();
    let rationale = proposal.rationale.trim().to_owned();
    if title.is_empty()
        || rationale.is_empty()
        || title.chars().count() > 80
        || rationale.chars().count() > 1600
    {
        return Err("error.portfolioPlanBlankFields".into());
    }
    if !proposal.cash_target_weight_pct.is_finite()
        || !(0.0..=100.0).contains(&proposal.cash_target_weight_pct)
    {
        return Err("error.portfolioConstraintInvalidWeights".into());
    }
    let current = current_position_weights(
        &sources.warehouse,
        proposal.broker,
        proposal.account_id.as_deref(),
    )?;
    validate_rebalance_current(&current)?;

    let live_fp = portfolio_context_fingerprint(
        &sources.warehouse,
        Some(store),
        proposal.broker,
        proposal.account_id.as_deref(),
    )?;
    if proposal.context_fingerprint.trim() != live_fp {
        return Err("error.portfolioContextStale".into());
    }

    let normalized_allocs = normalize_and_validate_allocations(proposal.allocations, &current)?;
    let targets_tuples: Vec<(String, f64, String)> = normalized_allocs
        .iter()
        .map(|a| (a.symbol.clone(), a.target_weight_pct, a.rationale.clone()))
        .collect();
    let outcome = evaluate_target_portfolio(
        sources,
        sources.current_epoch(),
        Some(store),
        proposal.broker,
        proposal.account_id.as_deref(),
        &current.weights,
        &targets_tuples,
        proposal.cash_target_weight_pct,
        None,
    )
    .await?;
    if outcome.eval.mode == ConstraintMode::Strict && !outcome.eval.passed {
        return Err(strict_violation_err(&outcome.eval.violations));
    }

    let scope = account_scope_key(proposal.broker, proposal.account_id.as_deref());
    let base_as_of = current.latest_as_of.unwrap_or(outcome.as_of);
    let created_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let cash_target = round2(proposal.cash_target_weight_pct);
    let current_vol = outcome.risk.previous_annualized_volatility_pct;
    let proposed_vol = outcome.risk.annualized_volatility_pct;
    let vol_delta = outcome.risk.allocation_effect_pct_point;
    let policy_mode = outcome.eval.mode;
    let policy_passed = outcome.eval.passed;
    let policy_violations = outcome.eval.violations;

    let alloc_json =
        serde_json::to_string(&normalized_allocs).map_err(|_| "error.portfolioSerialize")?;
    let risk_json = serde_json::to_string(&json!({
        "currentVolatilityPct": current_vol,
        "proposedVolatilityPct": proposed_vol,
        "volatilityDeltaPp": vol_delta,
        "issues": outcome.risk.issues,
    }))
    .map_err(|_| "error.portfolioSerialize")?;
    let eval_json = serde_json::to_string(&json!({
        "mode": policy_mode,
        "passed": policy_passed,
        "violations": policy_violations,
    }))
    .map_err(|_| "error.portfolioSerialize")?;

    // Atomically re-verify context freshness inside the write transaction after the async
    // risk evaluation so concurrent syncs or policy changes cannot slip past persistence.
    let (id, revision) = insert_portfolio_plan_if_fresh(
        &sources.warehouse,
        store,
        proposal.broker,
        proposal.account_id.as_deref(),
        &live_fp,
        &scope,
        &title,
        &base_as_of,
        cash_target,
        &alloc_json,
        &rationale,
        &risk_json,
        &eval_json,
        &created_at,
    )?;

    // Record provenance edges from the persisted plan to any cited journal entries.
    for alloc in &normalized_allocs {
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
        base_as_of,
        context_fingerprint: live_fp,
        cash_target_weight_pct: cash_target,
        allocations: normalized_allocs,
        rationale,
        current_volatility_pct: current_vol,
        proposed_volatility_pct: proposed_vol,
        volatility_delta_pp: vol_delta,
        policy_mode,
        policy_passed,
        policy_violations,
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

pub(crate) fn query_plan_diff(
    warehouse: &Warehouse,
    store: Option<&crate::store::Store>,
    broker: Option<Broker>,
    account_id: Option<&str>,
    allowed_price_sources: Option<&[&str]>,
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
    let latest_journal = latest_journal_by_symbol(store);
    let (diff_rows, bridge) = compute_diff_and_bridge(
        warehouse,
        &latest_journal,
        &current.weights,
        prev,
        &latest.allocations,
        allowed_price_sources,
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
