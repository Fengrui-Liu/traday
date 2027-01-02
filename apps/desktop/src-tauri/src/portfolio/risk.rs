//! Pure portfolio statistical risk (EWMA covariance + risk contribution + decomposition)
//! and structured portfolio-constraint evaluation.
//!
//! Design invariants:
//! - Never fabricate volatility or correlations when observations (< 120 common days)
//!   or risky-weight coverage (< 80%) are insufficient.
//! - Strict constraints report every violation explicitly and cannot be self-waived by an agent.
use crate::{
    journal::{ArgumentSide, ConditionRole, JournalEntry, ResearchClaim},
    methods::{
        ConstraintMode, GroupFilterKey, PolicyClause, PolicyMetric, PolicyOp, PolicyScope,
        PortfolioConstraints, RequiredClaimKind,
    },
    sources::Sources,
    tools::i18n_err,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const DECAY_FACTOR: f64 = 0.94;
pub const ANNUALIZATION_FACTOR: f64 = 252.0;
pub const MIN_OBSERVATIONS: usize = 120;
pub const MAX_OBSERVATIONS: usize = 260;
pub const MIN_COVERAGE_PCT: f64 = 80.0;
const EPSILON: f64 = 1e-6;

pub const RISK_COLUMNS: &[&str] = &[
    "symbol",
    "weight_pct",
    "annualized_contribution_pct",
    "share_pct",
    "share_change_pct_point",
];
pub const REBALANCE_COLUMNS: &[&str] = &[
    "symbol",
    "current_weight_pct",
    "target_weight_pct",
    "weight_delta_pp",
    "action",
    "rationale",
];

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PositionWeight {
    #[schemars(length(min = 1, max = 36))]
    pub symbol: String,
    #[schemars(range(min = 0.0, max = 100.0))]
    pub weight_pct: f64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub struct RiskContribution {
    pub symbol: String,
    pub weight_pct: f64,
    pub annualized_contribution_pct: f64,
    pub share_pct: f64,
    pub share_change_pct_point: Option<f64>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PairCorrelation {
    pub left: String,
    pub right: String,
    pub correlation: f64,
    pub observations: usize,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PortfolioRiskReport {
    #[serde(rename = "asOf")]
    pub as_of_date: String,
    pub status: &'static str,
    pub model: &'static str,
    pub decay_factor: f64,
    pub annualization_factor: f64,
    pub minimum_observations: usize,
    pub observation_count: usize,
    pub history_start_date: Option<String>,
    pub history_end_date: Option<String>,
    pub risky_weight_pct: f64,
    pub coverage_pct: f64,
    pub annualized_volatility_pct: Option<f64>,
    pub dominant_symbol: Option<String>,
    pub previous_annualized_volatility_pct: Option<f64>,
    pub change_pct_point: Option<f64>,
    pub market_effect_pct_point: Option<f64>,
    pub allocation_effect_pct_point: Option<f64>,
    #[serde(rename = "rows")]
    pub contributions: Vec<RiskContribution>,
    pub correlations: Vec<PairCorrelation>,
    pub issues: Vec<String>,
}

impl PortfolioRiskReport {
    pub fn into_tool_value(self) -> Value {
        let mut val = serde_json::to_value(self).unwrap_or_else(|_| json!({}));
        if let Some(obj) = val.as_object_mut() {
            obj.insert("columns".into(), json!(RISK_COLUMNS));
            obj.insert("truncated".into(), json!(false));
        }
        val
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConstraintMetrics {
    pub holdings: u32,
    pub new_positions: u32,
    pub adjusted_positions: u32,
    pub one_way_turnover_pct: f64,
    pub largest_weight_change_pct_points: f64,
    pub cash_target_weight_pct: f64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub struct AllocationDeltaRow {
    pub symbol: String,
    pub current_weight_pct: f64,
    pub target_weight_pct: f64,
    pub weight_delta_pp: f64,
    pub action: &'static str,
    pub rationale: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConstraintEvaluation {
    pub mode: ConstraintMode,
    pub passed: bool,
    pub metrics: ConstraintMetrics,
    pub violations: Vec<String>,
    pub rows: Vec<AllocationDeltaRow>,
}

struct EwmaModel {
    symbols: Vec<String>,
    dates: Vec<String>,
    covariance: Vec<Vec<f64>>,
    std_devs: Vec<f64>,
}

fn round(value: f64, digits: i32) -> f64 {
    let scale = 10_f64.powi(digits);
    (value * scale).round() / scale
}

fn aggregate_weights(
    positions: &[PositionWeight],
    strict: bool,
) -> Result<BTreeMap<String, f64>, String> {
    let mut by_sym: BTreeMap<String, f64> = BTreeMap::new();
    for p in positions {
        let sym = Sources::canonical_symbol(&p.symbol);
        if sym.is_empty() || !p.weight_pct.is_finite() {
            if strict {
                return Err("error.portfolioConstraintInvalidWeights".into());
            }
            continue;
        }
        if !strict && p.weight_pct.abs() < EPSILON {
            continue;
        }
        *by_sym.entry(sym).or_insert(0.0) += p.weight_pct;
    }
    if !strict {
        by_sym.retain(|_, w| w.abs() >= EPSILON);
        for w in by_sym.values_mut() {
            *w = round(*w, 6);
        }
    }
    Ok(by_sym)
}

fn log_returns(closes: Option<&BTreeMap<String, f64>>, as_of_date: &str) -> BTreeMap<String, f64> {
    let Some(series) = closes else {
        return BTreeMap::new();
    };
    let ordered: Vec<(&String, f64)> = series
        .iter()
        .filter(|(d, c)| d.as_str() <= as_of_date && c.is_finite() && **c > 0.0)
        .map(|(d, c)| (d, *c))
        .collect();
    ordered
        .windows(2)
        .filter_map(|pair| {
            let r = (pair[1].1 / pair[0].1).ln();
            r.is_finite().then(|| (pair[1].0.clone(), r))
        })
        .collect()
}

fn build_ewma_model(
    symbols: &[String],
    returns_by_sym: &BTreeMap<String, BTreeMap<String, f64>>,
) -> Option<EwmaModel> {
    if symbols.is_empty()
        || symbols
            .iter()
            .any(|s| returns_by_sym.get(s).map_or(0, BTreeMap::len) < MIN_OBSERVATIONS)
    {
        return None;
    }
    let mut common_dates: Vec<String> = returns_by_sym
        .get(&symbols[0])?
        .keys()
        .filter(|d| {
            symbols[1..]
                .iter()
                .all(|s| returns_by_sym.get(s).is_some_and(|m| m.contains_key(*d)))
        })
        .cloned()
        .collect();
    if common_dates.len() < MIN_OBSERVATIONS {
        return None;
    }
    if common_dates.len() > MAX_OBSERVATIONS {
        common_dates.drain(..(common_dates.len() - MAX_OBSERVATIONS));
    }
    let n = common_dates.len();
    let raw_weights: Vec<f64> = (0..n)
        .map(|i| (1.0 - DECAY_FACTOR) * DECAY_FACTOR.powi((n - 1 - i) as i32))
        .collect();
    let weight_total: f64 = raw_weights.iter().sum();
    if weight_total <= 0.0 || !weight_total.is_finite() {
        return None;
    }

    let k = symbols.len();
    let mut covariance = vec![vec![0.0; k]; k];
    for i in 0..k {
        let left_map = returns_by_sym.get(&symbols[i])?;
        for j in i..k {
            let right_map = returns_by_sym.get(&symbols[j])?;
            let cov: f64 = common_dates
                .iter()
                .enumerate()
                .map(|(idx, d)| (raw_weights[idx] / weight_total) * left_map[d] * right_map[d])
                .sum();
            let ann = cov * ANNUALIZATION_FACTOR;
            covariance[i][j] = ann;
            covariance[j][i] = ann;
        }
    }
    let std_devs = (0..k).map(|i| covariance[i][i].max(0.0).sqrt()).collect();
    Some(EwmaModel {
        symbols: symbols.to_vec(),
        dates: common_dates,
        covariance,
        std_devs,
    })
}

fn risk_for_weights(model: &EwmaModel, weights_by_sym: &BTreeMap<String, f64>) -> (Vec<f64>, f64) {
    let weights: Vec<f64> = model
        .symbols
        .iter()
        .map(|s| weights_by_sym.get(s).copied().unwrap_or(0.0) / 100.0)
        .collect();
    let cov_times_w: Vec<f64> = model
        .covariance
        .iter()
        .map(|row| row.iter().zip(&weights).map(|(c, w)| c * w).sum())
        .collect();
    let variance: f64 = weights.iter().zip(&cov_times_w).map(|(w, cw)| w * cw).sum();
    (cov_times_w, variance.max(0.0).sqrt())
}

fn pairwise_correlations(model: &EwmaModel, max_pairs: usize) -> Vec<PairCorrelation> {
    let k = model.symbols.len();
    let mut pairs = Vec::new();
    for i in 0..k {
        for j in (i + 1)..k {
            let denom = model.std_devs[i] * model.std_devs[j];
            if denom <= 0.0 || !denom.is_finite() {
                continue;
            }
            let corr = (model.covariance[i][j] / denom).clamp(-1.0, 1.0);
            if corr.is_finite() {
                pairs.push(PairCorrelation {
                    left: model.symbols[i].clone(),
                    right: model.symbols[j].clone(),
                    correlation: round(corr, 4),
                    observations: model.dates.len(),
                });
            }
        }
    }
    pairs.sort_by(|a, b| {
        b.correlation
            .abs()
            .total_cmp(&a.correlation.abs())
            .then_with(|| a.left.cmp(&b.left))
            .then_with(|| a.right.cmp(&b.right))
    });
    pairs.truncate(max_pairs);
    pairs
}

fn set_window(report: &mut PortfolioRiskReport, model: &EwmaModel) {
    report.observation_count = model.dates.len();
    report.history_start_date = model.dates.first().cloned();
    report.history_end_date = model.dates.last().cloned();
}

fn finish_issues(mut issues: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    issues.retain(|item| seen.insert(item.clone()));
    issues
}

fn fail_insufficient(
    mut report: PortfolioRiskReport,
    model: Option<&EwmaModel>,
    issues: Vec<String>,
) -> PortfolioRiskReport {
    report.status = "insufficient_data";
    if let Some(m) = model {
        set_window(&mut report, m);
    }
    report.issues = finish_issues(issues);
    report
}

/// Computes EWMA portfolio market risk from daily close histories (`symbol -> date -> close`).
/// When `previous_positions` (and optional `previous_volatility_pct`) are provided, decomposes
/// volatility change into market effect vs allocation effect using the union covariance matrix.
pub fn calculate_portfolio_risk(
    as_of_date: &str,
    positions: &[PositionWeight],
    closes: &BTreeMap<String, BTreeMap<String, f64>>,
    previous_positions: Option<&[PositionWeight]>,
    previous_volatility_pct: Option<f64>,
) -> PortfolioRiskReport {
    let current = aggregate_weights(positions, false).unwrap_or_default();
    let risky_weight_pct = round(current.values().map(|w| w.abs()).sum::<f64>(), 6);

    let mut report = PortfolioRiskReport {
        as_of_date: as_of_date.to_owned(),
        status: "available",
        model: "EWMA_LOG_RETURN",
        decay_factor: DECAY_FACTOR,
        annualization_factor: ANNUALIZATION_FACTOR,
        minimum_observations: MIN_OBSERVATIONS,
        risky_weight_pct,
        coverage_pct: 100.0,
        previous_annualized_volatility_pct: previous_volatility_pct,
        ..Default::default()
    };

    if current.is_empty() {
        report.annualized_volatility_pct = Some(0.0);
        let mut issues = vec!["No non-cash holdings; portfolio market risk is 0.".to_owned()];
        if let Some(prev_positions) = previous_positions.filter(|p| !p.is_empty()) {
            let prev_report =
                calculate_portfolio_risk(as_of_date, prev_positions, closes, None, None);
            if prev_report.status == "available" {
                if let Some(prev_under_current_pct) = prev_report.annualized_volatility_pct {
                    report.observation_count = prev_report.observation_count;
                    report.history_start_date = prev_report.history_start_date;
                    report.history_end_date = prev_report.history_end_date;
                    report.allocation_effect_pct_point = Some(round(-prev_under_current_pct, 4));
                    if let Some(prev_vol_pct) = previous_volatility_pct.filter(|v| v.is_finite()) {
                        report.change_pct_point = Some(round(-prev_vol_pct, 4));
                        report.market_effect_pct_point =
                            Some(round(prev_under_current_pct - prev_vol_pct, 4));
                    } else {
                        report.previous_annualized_volatility_pct =
                            Some(round(prev_under_current_pct, 4));
                        report.change_pct_point = Some(round(-prev_under_current_pct, 4));
                    }
                }
            } else {
                issues.extend(prev_report.issues);
            }
        } else if let Some(prev_vol_pct) = previous_volatility_pct.filter(|v| v.is_finite()) {
            report.change_pct_point = Some(round(-prev_vol_pct, 4));
        }
        report.issues = finish_issues(issues);
        return report;
    }

    let canonical_closes: BTreeMap<String, &BTreeMap<String, f64>> = closes
        .iter()
        .map(|(k, v)| (Sources::canonical_symbol(k), v))
        .collect();

    let previous = previous_positions
        .and_then(|p| aggregate_weights(p, false).ok())
        .unwrap_or_default();
    let all_symbols: Vec<String> = current
        .keys()
        .chain(previous.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let mut returns_by_sym = BTreeMap::new();
    let mut issues = Vec::new();
    for sym in &all_symbols {
        let series = canonical_closes.get(sym).copied();
        let ret = log_returns(series, as_of_date);
        if series.is_none() {
            issues.push(format!("{sym}: missing price history."));
        } else if ret.len() < MIN_OBSERVATIONS {
            issues.push(format!(
                "{sym}: only {} return observations (minimum {MIN_OBSERVATIONS}).",
                ret.len()
            ));
        }
        // Detect split-like single-session discontinuities (e.g. unadjusted 2:1 / 10:1 splits).
        if let Some((jump_date, jump_log)) = ret
            .iter()
            .rev()
            .take(MAX_OBSERVATIONS)
            .find(|(_, r)| r.abs() > 0.60)
        {
            let move_pct = (jump_log.exp() - 1.0) * 100.0;
            issues.push(format!(
                "{sym}: possible unadjusted split or corporate action on {jump_date} ({move_pct:+.1}% 1-day move); verify price adjustment before relying on covariance."
            ));
        }
        returns_by_sym.insert(sym.clone(), ret);
    }

    let eligible_current: Vec<String> = current
        .keys()
        .filter(|sym| returns_by_sym.get(*sym).map_or(0, BTreeMap::len) >= MIN_OBSERVATIONS)
        .cloned()
        .collect();
    let covered_weight: f64 = eligible_current
        .iter()
        .filter_map(|sym| current.get(sym))
        .map(|w| w.abs())
        .sum();
    let coverage_pct = if risky_weight_pct > 0.0 {
        (covered_weight / risky_weight_pct) * 100.0
    } else {
        100.0
    };
    report.coverage_pct = round(coverage_pct, 2);

    let mut model = build_ewma_model(&eligible_current, &returns_by_sym);
    let mut can_decompose = false;
    if !previous.is_empty() {
        if let Some(union_model) = build_ewma_model(&all_symbols, &returns_by_sym) {
            can_decompose = current.keys().all(|sym| union_model.symbols.contains(sym));
            model = Some(union_model);
        } else {
            issues.push(
                "Current and previous holdings lack 120 common trading days for market vs allocation decomposition."
                    .into(),
            );
        }
    }

    let Some(model) = model else {
        issues.push(if coverage_pct < MIN_COVERAGE_PCT {
            format!(
                "Risky-asset price coverage is {coverage_pct:.1}%, below the {MIN_COVERAGE_PCT:.0}% minimum."
            )
        } else {
            format!("Holdings share fewer than {MIN_OBSERVATIONS} common trading days.")
        });
        return fail_insufficient(report, None, issues);
    };

    if coverage_pct < MIN_COVERAGE_PCT {
        issues.push(format!(
            "Risky-asset price coverage is {coverage_pct:.1}%, below the {MIN_COVERAGE_PCT:.0}% minimum."
        ));
        return fail_insufficient(report, Some(&model), issues);
    }

    let (cov_times_w, current_vol) = risk_for_weights(&model, &current);
    if !current_vol.is_finite() || current_vol <= 0.0 {
        issues.push("Covariance matrix produced non-positive portfolio volatility.".into());
        return fail_insufficient(report, Some(&model), issues);
    }

    let prev_eval = (can_decompose && !previous.is_empty()).then(|| {
        let (prev_cw, prev_vol) = risk_for_weights(&model, &previous);
        let prev_shares: BTreeMap<String, f64> = if prev_vol > 0.0 && prev_vol.is_finite() {
            model
                .symbols
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let w = previous.get(s).copied().unwrap_or(0.0) / 100.0;
                    (s.clone(), (w * prev_cw[i] / (prev_vol * prev_vol)) * 100.0)
                })
                .collect()
        } else {
            BTreeMap::new()
        };
        (prev_vol * 100.0, prev_shares)
    });

    let mut contributions: Vec<RiskContribution> = current
        .iter()
        .filter_map(|(sym, &weight_pct)| {
            let idx = model.symbols.iter().position(|s| s == sym)?;
            let contrib = (weight_pct / 100.0) * cov_times_w[idx] / current_vol;
            let share_pct = (contrib / current_vol) * 100.0;
            let share_change = prev_eval
                .as_ref()
                .filter(|(_, shares)| !shares.is_empty())
                .map(|(_, shares)| round(share_pct - shares.get(sym).copied().unwrap_or(0.0), 2));
            Some(RiskContribution {
                symbol: sym.clone(),
                weight_pct: round(weight_pct, 2),
                annualized_contribution_pct: round(contrib * 100.0, 4),
                share_pct: round(share_pct, 2),
                share_change_pct_point: share_change,
            })
        })
        .collect();
    contributions.sort_by(|a, b| {
        b.annualized_contribution_pct
            .total_cmp(&a.annualized_contribution_pct)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });

    let current_vol_pct = current_vol * 100.0;
    set_window(&mut report, &model);
    report.annualized_volatility_pct = Some(round(current_vol_pct, 4));
    report.dominant_symbol = contributions.first().map(|c| c.symbol.clone());
    report.contributions = contributions;
    report.correlations = pairwise_correlations(&model, 30);

    if let Some((prev_under_current_pct, _)) = prev_eval {
        report.allocation_effect_pct_point =
            Some(round(current_vol_pct - prev_under_current_pct, 4));
        if let Some(prev_vol_pct) = previous_volatility_pct.filter(|v| v.is_finite()) {
            report.change_pct_point = Some(round(current_vol_pct - prev_vol_pct, 4));
            report.market_effect_pct_point = Some(round(prev_under_current_pct - prev_vol_pct, 4));
        } else {
            report.previous_annualized_volatility_pct = Some(round(prev_under_current_pct, 4));
            report.change_pct_point = Some(round(current_vol_pct - prev_under_current_pct, 4));
        }
    }

    report.issues = finish_issues(issues);
    report
}

pub fn evaluate_constraints(
    constraints: &PortfolioConstraints,
    current: &[PositionWeight],
    targets: &[(String, f64, String)],
    cash_target_weight_pct: f64,
) -> Result<ConstraintEvaluation, String> {
    if !cash_target_weight_pct.is_finite() || !(0.0..=100.0).contains(&cash_target_weight_pct) {
        return Err("error.portfolioConstraintInvalidWeights".into());
    }
    let current_map = aggregate_weights(current, true)?;

    let mut target_map: BTreeMap<String, (f64, String)> = BTreeMap::new();
    let mut total_target = cash_target_weight_pct;
    for (raw_sym, weight, rationale) in targets {
        let sym = Sources::canonical_symbol(raw_sym);
        if sym.is_empty() || !weight.is_finite() || !(0.0..=100.0).contains(weight) {
            return Err("error.portfolioConstraintInvalidWeights".into());
        }
        if target_map
            .insert(sym.clone(), (*weight, rationale.trim().to_owned()))
            .is_some()
        {
            return Err(i18n_err(
                "error.portfolioConstraintDuplicateSymbol",
                json!({"symbol": sym}),
            ));
        }
        total_target += *weight;
    }
    if (total_target - 100.0).abs() > 0.05 {
        return Err(i18n_err(
            "error.portfolioConstraintSumNot100",
            json!({"total": round(total_target, 2)}),
        ));
    }

    let all_syms: BTreeSet<String> = current_map
        .keys()
        .chain(target_map.keys())
        .cloned()
        .collect();

    let (mut holdings, mut new_positions, mut adjusted_positions) = (0u32, 0u32, 0u32);
    let (mut purchases, mut sales, mut largest_delta) = (0.0_f64, 0.0_f64, 0.0_f64);
    let mut rows = Vec::with_capacity(all_syms.len());

    for sym in all_syms {
        let curr = current_map.get(&sym).copied().unwrap_or(0.0);
        let (targ, rationale) = target_map
            .get(&sym)
            .cloned()
            .unwrap_or_else(|| (0.0, String::new()));
        let delta = targ - curr;
        if targ > EPSILON {
            holdings += 1;
        }
        if curr.abs() <= EPSILON && targ > EPSILON {
            new_positions += 1;
        }
        if curr.abs() > EPSILON && delta.abs() > EPSILON {
            adjusted_positions += 1;
        }
        if delta > 0.0 {
            purchases += delta;
        } else if delta < 0.0 {
            sales += -delta;
        }
        largest_delta = largest_delta.max(delta.abs());
        let action = if curr.abs() <= EPSILON && targ > EPSILON {
            "new"
        } else if curr.abs() > EPSILON && targ <= EPSILON {
            "exit"
        } else if delta > 0.01 {
            "increase"
        } else if delta < -0.01 {
            "decrease"
        } else {
            "hold"
        };
        rows.push(AllocationDeltaRow {
            symbol: sym,
            current_weight_pct: round(curr, 2),
            target_weight_pct: round(targ, 2),
            weight_delta_pp: round(delta, 2),
            action,
            rationale,
        });
    }
    rows.sort_by(|a, b| {
        b.weight_delta_pp
            .abs()
            .total_cmp(&a.weight_delta_pp.abs())
            .then_with(|| b.target_weight_pct.total_cmp(&a.target_weight_pct))
            .then_with(|| a.symbol.cmp(&b.symbol))
    });

    let one_way_turnover_pct = round(purchases.max(sales), 2);
    let largest_weight_change_pct_points = round(largest_delta, 2);

    let mut violations = Vec::new();
    if constraints.mode != ConstraintMode::None {
        if let Some(min_cash) = constraints.min_cash_weight_pct {
            if cash_target_weight_pct + EPSILON < min_cash {
                violations.push(i18n_err(
                    "error.policyViolation.minCash",
                    json!({
                        "actual": format!("{cash_target_weight_pct:.2}"),
                        "min": format!("{min_cash:.2}"),
                    }),
                ));
            }
        }
        for row in rows.iter().filter(|r| r.target_weight_pct > EPSILON) {
            if let Some(min_w) = constraints.min_position_weight_pct {
                if row.target_weight_pct + EPSILON < min_w {
                    violations.push(i18n_err(
                        "error.policyViolation.minPositionWeight",
                        json!({
                            "symbol": row.symbol,
                            "actual": format!("{:.2}", row.target_weight_pct),
                            "min": format!("{min_w:.2}"),
                        }),
                    ));
                }
            }
            if let Some(max_w) = constraints.max_position_weight_pct {
                if row.target_weight_pct > max_w + EPSILON {
                    violations.push(i18n_err(
                        "error.policyViolation.maxPositionWeight",
                        json!({
                            "symbol": row.symbol,
                            "actual": format!("{:.2}", row.target_weight_pct),
                            "max": format!("{max_w:.2}"),
                        }),
                    ));
                }
            }
        }
        for (actual, limit, key) in [
            (
                holdings,
                constraints.max_holdings,
                "error.policyViolation.maxHoldings",
            ),
            (
                new_positions,
                constraints.max_new_positions,
                "error.policyViolation.maxNewPositions",
            ),
            (
                adjusted_positions,
                constraints.max_adjusted_positions,
                "error.policyViolation.maxAdjustedPositions",
            ),
        ] {
            if let Some(max) = limit.filter(|&max| actual > max) {
                violations.push(i18n_err(key, json!({"actual": actual, "max": max})));
            }
        }
        for (actual, limit, key) in [
            (
                one_way_turnover_pct,
                constraints.max_one_way_turnover_pct,
                "error.policyViolation.maxTurnover",
            ),
            (
                largest_weight_change_pct_points,
                constraints.max_weight_change_pct_points,
                "error.policyViolation.maxWeightDelta",
            ),
        ] {
            if let Some(max) = limit.filter(|&max| actual > max + EPSILON) {
                violations.push(i18n_err(
                    key,
                    json!({
                        "actual": format!("{actual:.2}"),
                        "max": format!("{max:.2}"),
                    }),
                ));
            }
        }
    }

    Ok(ConstraintEvaluation {
        mode: constraints.mode,
        passed: constraints.mode != ConstraintMode::Strict || violations.is_empty(),
        metrics: ConstraintMetrics {
            holdings,
            new_positions,
            adjusted_positions,
            one_way_turnover_pct,
            largest_weight_change_pct_points,
            cash_target_weight_pct: round(cash_target_weight_pct, 2),
        },
        violations,
        rows,
    })
}

fn check_numeric_clause(actual: f64, clause: &PolicyClause) -> bool {
    let Some(lo) = clause.threshold else {
        return true;
    };
    match clause.op {
        PolicyOp::Lte => actual <= lo + EPSILON,
        PolicyOp::Gte => actual + EPSILON >= lo,
        PolicyOp::Between => {
            let Some(hi) = clause.threshold_max else {
                return true;
            };
            actual + EPSILON >= lo && actual <= hi + EPSILON
        }
        PolicyOp::Require => true,
    }
}

fn clause_bound_text(clause: &PolicyClause) -> String {
    let fmt_val = |v: f64| match clause.metric {
        PolicyMetric::GroupCount => format!("{v:.0}"),
        PolicyMetric::GroupWeightPct | PolicyMetric::PortfolioEwmaVolatilityPct => {
            format!("{v:.2}%")
        }
        PolicyMetric::ResearchRequireClaim => format!("{v:.2}"),
    };
    match (clause.op, clause.threshold, clause.threshold_max) {
        (PolicyOp::Lte, Some(v), _) => format!("≤ {}", fmt_val(v)),
        (PolicyOp::Gte, Some(v), _) => format!("≥ {}", fmt_val(v)),
        (PolicyOp::Between, Some(lo), Some(hi)) => format!("[{}, {}]", fmt_val(lo), fmt_val(hi)),
        _ => String::new(),
    }
}

fn entry_satisfies_claim_kind(entry: &JournalEntry, kind: RequiredClaimKind) -> bool {
    match kind {
        RequiredClaimKind::Distribution => entry.claims.iter().any(
            |c| matches!(c, ResearchClaim::Distribution { outcomes, .. } if !outcomes.is_empty()),
        ) || entry.target_bear.is_some()
            || entry.target_base.is_some()
            || entry.target_bull.is_some(),
        RequiredClaimKind::DistributionProb100 => entry.claims.iter().any(|c| {
            matches!(
                c,
                ResearchClaim::Distribution { outcomes, .. }
                    if !outcomes.is_empty() && outcomes.iter().all(|o| o.probability_pct.is_some())
            )
        }),
        RequiredClaimKind::ConditionInvalidation => {
            !entry.invalidation.trim().is_empty()
                || entry.claims.iter().any(|c| {
                    matches!(
                        c,
                        ResearchClaim::Condition {
                            role: ConditionRole::Invalidation,
                            ..
                        }
                    )
                })
        }
        RequiredClaimKind::ConditionEntryLimit => entry.claims.iter().any(|c| {
            matches!(
                c,
                ResearchClaim::Condition {
                    role: ConditionRole::EntryLimit,
                    ..
                }
            )
        }),
        RequiredClaimKind::ArgumentBull => entry.claims.iter().any(|c| {
            matches!(
                c,
                ResearchClaim::Argument {
                    side: ArgumentSide::Bull,
                    ..
                }
            )
        }),
        RequiredClaimKind::ArgumentBear => entry.claims.iter().any(|c| {
            matches!(
                c,
                ResearchClaim::Argument {
                    side: ArgumentSide::Bear,
                    ..
                }
            )
        }),
    }
}

/// Evaluates composable declarative `PolicyClause` rules (`Group`, `Portfolio`, `Research`)
/// against a computed `ConstraintEvaluation`, symbol metadata attributes (`market`,
/// `asset_class`, `currency`), optional EWMA annualized volatility, and latest journal entries.
///
/// Hard invariant: any failing `Strict` clause fails closed (`eval.passed = false`,
/// `eval.mode = ConstraintMode::Strict`) — including when `portfolio.ewma_volatility_pct`
/// is unavailable (`insufficient_data`) or when a required research claim is missing.
pub fn evaluate_policy_clauses(
    clauses: &[PolicyClause],
    eval: &mut ConstraintEvaluation,
    symbol_attrs: &BTreeMap<String, BTreeMap<String, String>>,
    proposed_volatility_pct: Option<f64>,
    latest_journal: &BTreeMap<String, JournalEntry>,
) {
    let mut strict_failed = false;
    let mut any_strict = eval.mode == ConstraintMode::Strict;
    let mut push_violation = |msg: String, enforcement: ConstraintMode| {
        if enforcement == ConstraintMode::Strict {
            strict_failed = true;
        }
        if !eval.violations.contains(&msg) {
            eval.violations.push(msg);
        }
    };

    for clause in clauses {
        if clause.enforcement == ConstraintMode::None {
            continue;
        }
        if clause.enforcement == ConstraintMode::Strict {
            any_strict = true;
        }
        let bound = clause_bound_text(clause);
        match clause.scope {
            PolicyScope::Group => {
                let (Some(fk), Some(fv)) = (clause.filter_key, clause.filter_value.as_deref())
                else {
                    continue;
                };
                if !matches!(
                    clause.metric,
                    PolicyMetric::GroupWeightPct | PolicyMetric::GroupCount
                ) {
                    continue;
                }
                let fk_str = fk.as_str();
                let filter_key_i18n = format!("methods.clauses.filter.{fk_str}");
                fn resolve_attr<'a>(
                    row: &'a AllocationDeltaRow,
                    symbol_attrs: &'a BTreeMap<String, BTreeMap<String, String>>,
                    fk: GroupFilterKey,
                    fk_str: &str,
                    fv: &str,
                ) -> Option<&'a str> {
                    if fk == GroupFilterKey::Symbol {
                        return Some(row.symbol.as_str());
                    }
                    let raw = symbol_attrs
                        .get(&row.symbol)
                        .and_then(|attrs| attrs.get(fk_str))
                        .map(String::as_str)
                        .map(str::trim)
                        .filter(|v| !v.is_empty())?;
                    if fk == GroupFilterKey::Market
                        && raw.eq_ignore_ascii_case("OTHER")
                        && !fv.eq_ignore_ascii_case("OTHER")
                    {
                        return None;
                    }
                    Some(raw)
                }

                // Fail closed whenever an active target position lacks metadata required to
                // classify it under a market/currency/asset_class group policy.
                if fk != GroupFilterKey::Symbol {
                    let missing_symbols: Vec<String> = eval
                        .rows
                        .iter()
                        .filter(|row| {
                            row.target_weight_pct > EPSILON
                                && resolve_attr(row, symbol_attrs, fk, fk_str, fv).is_none()
                        })
                        .map(|row| row.symbol.clone())
                        .collect();
                    if !missing_symbols.is_empty() {
                        push_violation(
                            i18n_err(
                                "error.policyViolation.groupMetadataMissing",
                                json!({
                                    "label": clause.label,
                                    "filterKey": filter_key_i18n,
                                    "filterValue": fv,
                                    "symbols": missing_symbols.join(", "),
                                }),
                            ),
                            clause.enforcement,
                        );
                    }
                }

                let matches_group = |row: &&AllocationDeltaRow| {
                    resolve_attr(row, symbol_attrs, fk, fk_str, fv)
                        .is_some_and(|v| v.eq_ignore_ascii_case(fv))
                };
                match clause.metric {
                    PolicyMetric::GroupWeightPct => {
                        let group_weight: f64 = eval
                            .rows
                            .iter()
                            .filter(matches_group)
                            .map(|row| row.target_weight_pct)
                            .sum();
                        if !check_numeric_clause(group_weight, clause) {
                            push_violation(
                                i18n_err(
                                    "error.policyViolation.groupWeight",
                                    json!({
                                        "label": clause.label,
                                        "filterKey": filter_key_i18n,
                                        "filterValue": fv,
                                        "actual": format!("{group_weight:.2}"),
                                        "bound": bound,
                                    }),
                                ),
                                clause.enforcement,
                            );
                        }
                    }
                    PolicyMetric::GroupCount => {
                        let group_count = eval
                            .rows
                            .iter()
                            .filter(|row| row.target_weight_pct > EPSILON && matches_group(row))
                            .count() as f64;
                        if !check_numeric_clause(group_count, clause) {
                            push_violation(
                                i18n_err(
                                    "error.policyViolation.groupCount",
                                    json!({
                                        "label": clause.label,
                                        "filterKey": filter_key_i18n,
                                        "filterValue": fv,
                                        "actual": format!("{group_count:.0}"),
                                        "bound": bound,
                                    }),
                                ),
                                clause.enforcement,
                            );
                        }
                    }
                    _ => continue,
                }
            }
            PolicyScope::Portfolio => {
                if clause.metric != PolicyMetric::PortfolioEwmaVolatilityPct {
                    continue;
                }
                let metric_i18n = format!("methods.clauses.metric.{}", clause.metric.as_str());
                match proposed_volatility_pct {
                    Some(actual) => {
                        if !check_numeric_clause(actual, clause) {
                            push_violation(
                                i18n_err(
                                    "error.policyViolation.portfolioMetric",
                                    json!({
                                        "label": clause.label,
                                        "metric": metric_i18n,
                                        "actual": format!("{actual:.2}"),
                                        "bound": bound,
                                    }),
                                ),
                                clause.enforcement,
                            );
                        }
                    }
                    None => {
                        // Strict volatility cap fails closed when EWMA history/coverage is insufficient.
                        push_violation(
                            i18n_err(
                                "error.policyViolation.portfolioMetricUnavailable",
                                json!({
                                    "label": clause.label,
                                    "metric": metric_i18n,
                                    "bound": bound,
                                }),
                            ),
                            clause.enforcement,
                        );
                    }
                }
            }
            PolicyScope::Research => {
                let (PolicyMetric::ResearchRequireClaim, Some(required)) =
                    (clause.metric, clause.required_claim_kind)
                else {
                    continue;
                };
                let claim_i18n = format!("methods.clauses.claimKind.{}", required.as_str());
                for row in eval.rows.iter().filter(|r| r.target_weight_pct > EPSILON) {
                    let sym = Sources::canonical_symbol(&row.symbol);
                    let satisfied = latest_journal
                        .get(&sym)
                        .is_some_and(|entry| entry_satisfies_claim_kind(entry, required));
                    if !satisfied {
                        push_violation(
                            i18n_err(
                                "error.policyViolation.researchClaimMissing",
                                json!({
                                    "label": clause.label,
                                    "symbol": row.symbol,
                                    "claimKind": claim_i18n,
                                }),
                            ),
                            clause.enforcement,
                        );
                    }
                }
            }
        }
    }

    if any_strict {
        eval.mode = ConstraintMode::Strict;
    }
    if strict_failed {
        eval.passed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn synthetic_series(days: usize, base: f64, phase: f64, amp: f64) -> BTreeMap<String, f64> {
        let start = NaiveDate::from_ymd_opt(2025, 1, 2).unwrap();
        let mut out = BTreeMap::new();
        let mut price = base;
        for i in 0..days {
            let d = start + chrono::Days::new(i as u64);
            let r = 0.0004 + amp * ((i as f64) * 0.27 + phase).sin();
            price *= r.exp();
            out.insert(d.to_string(), price);
        }
        out
    }

    #[test]
    fn ewma_risk_computes_vol_contributions_and_decomposition() {
        let mut closes = BTreeMap::new();
        closes.insert("AAPL".into(), synthetic_series(160, 180.0, 0.0, 0.014));
        closes.insert("NVDA".into(), synthetic_series(160, 120.0, 1.1, 0.028));
        let as_of = closes["AAPL"].keys().last().unwrap().clone();

        let prev = vec![
            PositionWeight {
                symbol: "AAPL".into(),
                weight_pct: 60.0,
            },
            PositionWeight {
                symbol: "NVDA".into(),
                weight_pct: 40.0,
            },
        ];
        let curr = vec![
            PositionWeight {
                symbol: "AAPL".into(),
                weight_pct: 30.0,
            },
            PositionWeight {
                symbol: "NVDA".into(),
                weight_pct: 70.0,
            },
        ];

        let report = calculate_portfolio_risk(&as_of, &curr, &closes, Some(&prev), Some(20.0));
        assert_eq!(report.status, "available");
        assert!(report.observation_count >= MIN_OBSERVATIONS);
        assert_eq!(report.coverage_pct, 100.0);
        let vol = report.annualized_volatility_pct.unwrap();
        assert!(vol > 0.0);
        let share_sum: f64 = report.contributions.iter().map(|c| c.share_pct).sum();
        assert!((share_sum - 100.0).abs() < 0.1, "share_sum={share_sum}");
        assert_eq!(report.dominant_symbol.as_deref(), Some("NVDA"));
        assert_eq!(report.correlations.len(), 1);
        assert!(report.market_effect_pct_point.is_some());
        assert!(report.allocation_effect_pct_point.is_some());
        let total = report.change_pct_point.unwrap();
        let sum_effects =
            report.market_effect_pct_point.unwrap() + report.allocation_effect_pct_point.unwrap();
        assert!((total - sum_effects).abs() < 0.001);
    }

    #[test]
    fn ewma_risk_reports_insufficient_data_honestly() {
        let mut closes = BTreeMap::new();
        closes.insert("AAPL".into(), synthetic_series(140, 180.0, 0.0, 0.015));
        closes.insert("NEWIPO".into(), synthetic_series(40, 50.0, 0.5, 0.02));
        let as_of = closes["AAPL"].keys().last().unwrap().clone();

        // NEWIPO is 40% weight, so eligible coverage is only 60% (< 80%).
        let holdings = vec![
            PositionWeight {
                symbol: "AAPL".into(),
                weight_pct: 60.0,
            },
            PositionWeight {
                symbol: "NEWIPO".into(),
                weight_pct: 40.0,
            },
        ];
        let report = calculate_portfolio_risk(&as_of, &holdings, &closes, None, None);
        assert_eq!(report.status, "insufficient_data");
        assert!(report.annualized_volatility_pct.is_none());
        assert_eq!(report.coverage_pct, 60.0);
        assert!(!report.issues.is_empty());
    }

    #[test]
    fn constraints_enforce_strict_and_allow_guidance() {
        let constraints = PortfolioConstraints {
            mode: ConstraintMode::Strict,
            min_cash_weight_pct: Some(35.0),
            min_position_weight_pct: Some(5.0),
            max_position_weight_pct: Some(25.0),
            max_holdings: Some(3),
            max_new_positions: Some(1),
            max_adjusted_positions: Some(1),
            max_one_way_turnover_pct: Some(20.0),
            max_weight_change_pct_points: Some(15.0),
        };
        let current = vec![
            PositionWeight {
                symbol: "AAPL".into(),
                weight_pct: 50.0,
            },
            PositionWeight {
                symbol: "MSFT".into(),
                weight_pct: 30.0,
            },
        ];
        let targets = vec![
            ("AAPL".into(), 30.0, "trim".into()),
            ("MSFT".into(), 0.0, "exit".into()),
            ("NVDA".into(), 20.0, "new".into()),
            ("META".into(), 4.0, "tiny".into()),
            ("GOOG".into(), 16.0, "new2".into()),
        ];
        let eval = evaluate_constraints(&constraints, &current, &targets, 30.0).unwrap();
        assert!(!eval.passed);
        assert_eq!(eval.metrics.holdings, 4);
        assert_eq!(eval.metrics.new_positions, 3);
        assert_eq!(eval.metrics.adjusted_positions, 2);
        assert_eq!(eval.metrics.one_way_turnover_pct, 50.0);
        assert_eq!(eval.metrics.largest_weight_change_pct_points, 30.0);
        assert!(eval.violations.len() >= 6);

        let mut guidance = constraints;
        guidance.mode = ConstraintMode::Guidance;
        let eval_guidance = evaluate_constraints(&guidance, &current, &targets, 30.0).unwrap();
        assert!(eval_guidance.passed);
        assert_eq!(eval_guidance.violations.len(), eval.violations.len());

        // Reject targets + cash != 100%.
        assert!(evaluate_constraints(&guidance, &current, &targets, 10.0).is_err());
    }

    #[test]
    fn all_cash_target_preserves_previous_risk_comparison_and_canonicalizes_aliases() {
        let mut closes = BTreeMap::new();
        closes.insert("BRK-B".into(), synthetic_series(160, 420.0, 0.2, 0.011));
        closes.insert("NVDA".into(), synthetic_series(160, 120.0, 1.1, 0.028));
        let as_of = closes["NVDA"].keys().last().unwrap().clone();

        // Alias inputs (`BRK.B`, `NVDA.US`) must match canonical `stock_daily` keys (`BRK-B`, `NVDA`).
        let prev = vec![
            PositionWeight {
                symbol: "BRK.B".into(),
                weight_pct: 50.0,
            },
            PositionWeight {
                symbol: "NVDA.US".into(),
                weight_pct: 50.0,
            },
        ];
        let active = calculate_portfolio_risk(&as_of, &prev, &closes, None, None);
        assert_eq!(active.status, "available");
        assert_eq!(active.coverage_pct, 100.0);
        let active_vol = active.annualized_volatility_pct.unwrap();
        assert!(active_vol > 0.0);

        // Full liquidation to cash must still report previous volatility and negative delta.
        let cash = calculate_portfolio_risk(&as_of, &[], &closes, Some(&prev), None);
        assert_eq!(cash.status, "available");
        assert_eq!(cash.annualized_volatility_pct, Some(0.0));
        assert_eq!(cash.previous_annualized_volatility_pct, Some(active_vol));
        assert_eq!(
            cash.allocation_effect_pct_point,
            Some(round(-active_vol, 4))
        );
        assert_eq!(cash.change_pct_point, Some(round(-active_vol, 4)));
    }

    #[test]
    fn policy_clauses_enforce_group_vol_and_research_discipline() {
        let current = vec![
            PositionWeight {
                symbol: "NVDA".into(),
                weight_pct: 40.0,
            },
            PositionWeight {
                symbol: "0700.HK".into(),
                weight_pct: 40.0,
            },
        ];
        let targets = vec![
            ("NVDA".into(), 50.0, "hold".into()),
            ("0700.HK".into(), 25.0, "hk1".into()),
            ("9988.HK".into(), 15.0, "hk2".into()),
        ];
        let mut eval =
            evaluate_constraints(&PortfolioConstraints::default(), &current, &targets, 10.0)
                .unwrap();
        assert!(eval.passed);

        let mut attrs = BTreeMap::new();
        attrs.insert(
            "NVDA".into(),
            BTreeMap::from([("market".into(), "US".into())]),
        );
        attrs.insert(
            "0700.HK".into(),
            BTreeMap::from([("market".into(), "HK".into())]),
        );
        attrs.insert(
            "9988.HK".into(),
            BTreeMap::from([("market".into(), "HK".into())]),
        );
        let clauses = vec![
            PolicyClause {
                id: "hk-cap".into(),
                label: "HK market cap".into(),
                enforcement: ConstraintMode::Strict,
                scope: PolicyScope::Group,
                metric: PolicyMetric::GroupWeightPct,
                op: PolicyOp::Lte,
                threshold: Some(30.0),
                threshold_max: None,
                filter_key: Some(GroupFilterKey::Market),
                filter_value: Some("HK".into()),
                required_claim_kind: None,
            },
            PolicyClause {
                id: "hk-count".into(),
                label: "HK position count".into(),
                enforcement: ConstraintMode::Strict,
                scope: PolicyScope::Group,
                metric: PolicyMetric::GroupCount,
                op: PolicyOp::Lte,
                threshold: Some(1.0),
                threshold_max: None,
                filter_key: Some(GroupFilterKey::Market),
                filter_value: Some("HK".into()),
                required_claim_kind: None,
            },
            PolicyClause {
                id: "vol-cap".into(),
                label: "EWMA volatility cap".into(),
                enforcement: ConstraintMode::Strict,
                scope: PolicyScope::Portfolio,
                metric: PolicyMetric::PortfolioEwmaVolatilityPct,
                op: PolicyOp::Lte,
                threshold: Some(25.0),
                threshold_max: None,
                filter_key: None,
                filter_value: None,
                required_claim_kind: None,
            },
            PolicyClause {
                id: "req-invalidation".into(),
                label: "Invalidation required".into(),
                enforcement: ConstraintMode::Strict,
                scope: PolicyScope::Research,
                metric: PolicyMetric::ResearchRequireClaim,
                op: PolicyOp::Require,
                threshold: None,
                threshold_max: None,
                filter_key: None,
                filter_value: None,
                required_claim_kind: Some(RequiredClaimKind::ConditionInvalidation),
            },
        ];

        // Journal has invalidation for NVDA only; 0700.HK and 9988.HK lack it.
        let mut journal = BTreeMap::new();
        journal.insert(
            "NVDA".into(),
            JournalEntry {
                id: "e1".into(),
                revision: 1,
                symbol: "NVDA".into(),
                company_name: String::new(),
                session_date: "2026-04-01".into(),
                stance: crate::journal::Stance::Holding,
                previous_stance: None,
                direction: None,
                conviction: None,
                anchor_price: Some(120.0),
                anchor_observed_at: String::new(),
                anchor_change_pct: None,
                target_bear: None,
                target_base: Some(150.0),
                target_bull: None,
                target_horizon_days: None,
                target_horizon_unit: crate::calendar::HorizonUnit::CalendarDays,
                target_date: String::new(),
                target_calendar_version: String::new(),
                summary: "NVDA thesis".into(),
                analysis: String::new(),
                invalidation: "Data center margin < 65%".into(),
                review_date: String::new(),
                review_note: String::new(),
                catalysts: vec![],
                claims: vec![],
                tags: vec![],
                review_verdict: None,
                source_quote: String::new(),
                updated_at: String::new(),
            },
        );

        // HK weight 40% > 30%, HK count 2 > 1, EWMA vol unavailable, 0700.HK & 9988.HK missing invalidation
        evaluate_policy_clauses(&clauses, &mut eval, &attrs, None, &journal);
        assert_eq!(eval.mode, ConstraintMode::Strict);
        assert!(!eval.passed);
        assert_eq!(eval.violations.len(), 5);
        assert!(eval
            .violations
            .iter()
            .all(|v| v.contains("error.policyViolation.")));
        assert!(!eval.violations.iter().any(|v| v.contains("NVDA")));

        // Guidance research clause flags violation without failing `passed`
        let mut guidance_eval =
            evaluate_constraints(&PortfolioConstraints::default(), &current, &targets, 10.0)
                .unwrap();
        let guidance_clause = vec![PolicyClause {
            id: "req-prob".into(),
            label: "Prob 100 distribution".into(),
            enforcement: ConstraintMode::Guidance,
            scope: PolicyScope::Research,
            metric: PolicyMetric::ResearchRequireClaim,
            op: PolicyOp::Require,
            threshold: None,
            threshold_max: None,
            filter_key: None,
            filter_value: None,
            required_claim_kind: Some(RequiredClaimKind::DistributionProb100),
        }];
        evaluate_policy_clauses(
            &guidance_clause,
            &mut guidance_eval,
            &attrs,
            Some(18.0),
            &journal,
        );
        assert!(guidance_eval.passed);
        assert_eq!(guidance_eval.violations.len(), 3);
    }

    #[test]
    fn policy_clauses_fail_closed_when_group_metadata_is_missing() {
        let current = vec![PositionWeight {
            symbol: "NVDA".into(),
            weight_pct: 50.0,
        }];
        let targets = vec![
            ("NVDA".into(), 50.0, "hold".into()),
            ("QQQ".into(), 30.0, "new etf".into()),
        ];
        let mut eval =
            evaluate_constraints(&PortfolioConstraints::default(), &current, &targets, 20.0)
                .unwrap();

        // Only NVDA has asset_class metadata; newly proposed QQQ has none.
        let attrs = BTreeMap::from([(
            "NVDA".into(),
            BTreeMap::from([("asset_class".into(), "equity".into())]),
        )]);
        let clauses = vec![PolicyClause {
            id: "etf-cap".into(),
            label: "ETF cap".into(),
            enforcement: ConstraintMode::Strict,
            scope: PolicyScope::Group,
            metric: PolicyMetric::GroupWeightPct,
            op: PolicyOp::Lte,
            threshold: Some(20.0),
            threshold_max: None,
            filter_key: Some(GroupFilterKey::AssetClass),
            filter_value: Some("etf".into()),
            required_claim_kind: None,
        }];

        evaluate_policy_clauses(&clauses, &mut eval, &attrs, Some(15.0), &BTreeMap::new());
        assert_eq!(eval.mode, ConstraintMode::Strict);
        assert!(!eval.passed);
        assert_eq!(eval.violations.len(), 1);
        assert!(eval.violations[0].contains("error.policyViolation.groupMetadataMissing"));
        assert!(eval.violations[0].contains("QQQ"));
    }
}
