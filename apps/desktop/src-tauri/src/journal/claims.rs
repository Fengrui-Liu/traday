//! Composable testable research claims (`Distribution`, `Condition`, `Argument`),
//! horizon calendar resolution, comparability keys, and claim-level realization tracking.
use super::{
    check_date, check_optional_https_url, check_text, field_key, JournalEntry, RealizationStatus,
    Result,
};
use crate::{
    calendar::{resolve_horizon_date, HorizonUnit, NYSE_CALENDAR_VERSION},
    tools::i18n_err,
};
use chrono::{Datelike, Days, NaiveDate, Weekday};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;

/// Independent investment research direction, decoupled from account stance.
/// Hard invariant: `NoConsensus` strictly forbids setting `conviction`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum ResearchDirection {
    Bullish,
    Bearish,
    Neutral,
    NoConsensus,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum Conviction {
    High,
    Medium,
    Low,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum PricedInStatus {
    NotPriced,
    Partial,
    MostlyPriced,
    Overpriced,
    Unclear,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum ArgumentSide {
    Bull,
    Bear,
    Dissent,
    Alternative,
}

#[derive(
    Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS,
)]
#[serde(rename_all = "lowercase")]
pub enum ClaimAuthor {
    #[default]
    User,
    Agent,
    External,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum ConditionRole {
    Invalidation,
    EntryLimit,
    BreakoutTrigger,
    ReviewTrigger,
    Premise,
}

#[derive(
    Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS,
)]
#[serde(rename_all = "lowercase")]
pub enum ConditionStatus {
    #[default]
    Pending,
    Triggered,
    Expired,
    Confirmed,
    Refuted,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum PredicateOp {
    Lte,
    Gte,
    Lt,
    Gt,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct ScenarioOutcome {
    #[schemars(length(min = 1, max = 40))]
    pub label: String,
    pub value: f64,
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 100.0))]
    pub probability_pct: Option<f64>,
    #[serde(default)]
    #[schemars(length(max = 8))]
    pub assumptions: Vec<String>,
}

/// Composable testable research claim attached to any `JournalEntry`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[ts(optional_fields = nullable)]
pub enum ResearchClaim {
    #[serde(rename_all = "camelCase")]
    Distribution {
        #[serde(default)]
        #[schemars(length(max = 64))]
        id: String,
        #[serde(default = "default_price_metric")]
        #[schemars(length(min = 1, max = 64))]
        metric: String,
        #[serde(default = "default_valuation_role")]
        #[schemars(length(min = 1, max = 40))]
        role: String,
        #[serde(default)]
        #[schemars(range(min = 1, max = 1095))]
        horizon_days: Option<u16>,
        #[serde(default)]
        horizon_unit: HorizonUnit,
        #[serde(default)]
        target_date: String,
        #[serde(default)]
        calendar_version: String,
        #[schemars(length(min = 1, max = 5))]
        outcomes: Vec<ScenarioOutcome>,
        #[serde(default)]
        comparability_key: String,
    },
    #[serde(rename_all = "camelCase")]
    Condition {
        #[serde(default)]
        #[schemars(length(max = 64))]
        id: String,
        role: ConditionRole,
        #[schemars(length(min = 1, max = 600))]
        statement: String,
        #[serde(default)]
        #[schemars(length(max = 64))]
        metric: Option<String>,
        #[serde(default)]
        op: Option<PredicateOp>,
        #[serde(default)]
        threshold: Option<f64>,
        #[serde(default)]
        valid_until: String,
        #[serde(default)]
        #[schemars(range(min = 0.0, max = 100.0))]
        fill_probability_pct: Option<f64>,
        #[serde(default)]
        status: ConditionStatus,
    },
    #[serde(rename_all = "camelCase")]
    Argument {
        #[serde(default)]
        #[schemars(length(max = 64))]
        id: String,
        side: ArgumentSide,
        #[serde(default)]
        author: ClaimAuthor,
        #[serde(default)]
        priced_in: Option<PricedInStatus>,
        #[schemars(length(min = 1, max = 1200))]
        statement: String,
        #[serde(default)]
        #[schemars(length(max = 400))]
        source_url: String,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum ConditionEvalStatus {
    Pending,
    Triggered,
    Expired,
    Confirmed,
    Refuted,
    MissingPrice,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct ConditionEvaluation {
    pub claim_id: String,
    pub role: ConditionRole,
    pub statement: String,
    pub status: ConditionEvalStatus,
    pub valid_until: String,
    pub metric: Option<String>,
    pub op: Option<PredicateOp>,
    pub threshold: Option<f64>,
    pub trigger_date: Option<String>,
    pub trigger_value: Option<f64>,
    pub price_basis: Option<String>,
    pub days_remaining: Option<i64>,
}

pub(super) struct PriceBarSample {
    pub trade_date: String,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub close: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct ClaimRealization {
    pub claim_id: String,
    pub role: String,
    pub metric: String,
    pub comparability_key: String,
    pub status: RealizationStatus,
    pub target_date: String,
    pub days_remaining: Option<i64>,
    pub realized_date: Option<String>,
    pub realized_value: Option<f64>,
    pub realized_return_pct: Option<f64>,
    pub nearest_outcome: Option<String>,
}

fn default_price_metric() -> String {
    "price".into()
}

fn default_valuation_role() -> String {
    "valuation".into()
}

pub(super) fn resolve_target_horizon(
    session_date: &str,
    horizon_days: Option<u16>,
    unit: HorizonUnit,
    raw_target_date: &str,
) -> Result<(Option<u16>, String, String)> {
    if let Some(days) = horizon_days {
        if !(1..=1095).contains(&days) {
            return Err("error.journalHorizonRange".into());
        }
    }
    let mut target_date = check_date(raw_target_date, false, "targetDate")?;
    let mut calendar_version = String::new();
    let session = NaiveDate::parse_from_str(session_date, "%Y-%m-%d").map_err(|_| {
        i18n_err(
            "error.journalDateFormat",
            json!({"field": field_key("sessionDate")}),
        )
    })?;
    if target_date.is_empty() {
        if let Some(days) = horizon_days {
            let (derived, ver) = resolve_horizon_date(session_date, days, unit)?;
            target_date = derived;
            calendar_version = ver;
        }
    } else {
        let target = NaiveDate::parse_from_str(&target_date, "%Y-%m-%d").map_err(|_| {
            i18n_err(
                "error.journalDateFormat",
                json!({"field": field_key("targetDate")}),
            )
        })?;
        if target < session {
            return Err("error.journalTargetDateBeforeSession".into());
        }
        if unit == HorizonUnit::UsTradingDays {
            calendar_version = NYSE_CALENDAR_VERSION.to_owned();
        }
    }
    Ok((horizon_days, target_date, calendar_version))
}

pub fn primary_comparability_key(entry: &JournalEntry) -> String {
    let mut tiers = Vec::new();
    if entry.target_bear.is_some() {
        tiers.push("bear");
    }
    if entry.target_base.is_some() {
        tiers.push("base");
    }
    if entry.target_bull.is_some() {
        tiers.push("bull");
    }
    if tiers.is_empty() {
        return String::new();
    }
    let horizon = match entry.target_horizon_days {
        Some(d) => format!("{}:{d}", entry.target_horizon_unit.as_str()),
        None if !entry.target_date.trim().is_empty() => {
            format!("date:{}", entry.target_date.trim())
        }
        None => "unspecified".into(),
    };
    format!("price:{horizon}:{}", tiers.join(","))
}

pub(super) fn validate_claims(
    claims: &mut [ResearchClaim],
    session_date: &str,
    entry_target_date: &str,
    anchor_price: Option<f64>,
) -> Result<()> {
    if claims.len() > 24 {
        return Err("error.journalTooManyClaims".into());
    }
    let session = NaiveDate::parse_from_str(session_date, "%Y-%m-%d").map_err(|_| {
        i18n_err(
            "error.journalDateFormat",
            json!({"field": field_key("sessionDate")}),
        )
    })?;
    let entry_target = (!entry_target_date.trim().is_empty())
        .then(|| NaiveDate::parse_from_str(entry_target_date.trim(), "%Y-%m-%d").ok())
        .flatten();
    let mut seen_arg_urls: BTreeSet<(String, String)> = BTreeSet::new();
    let mut seen_ids: BTreeSet<String> = BTreeSet::new();

    for (idx, claim) in claims.iter_mut().enumerate() {
        match claim {
            ResearchClaim::Distribution {
                id,
                metric,
                role,
                horizon_days,
                horizon_unit,
                target_date,
                calendar_version,
                outcomes,
                comparability_key,
            } => {
                *id = id.trim().to_owned();
                if id.is_empty() {
                    *id = format!("dist-{}", idx + 1);
                }
                check_text(id, 64, true, "claimId")?;
                if !seen_ids.insert(id.clone()) {
                    return Err("error.journalDuplicateClaimId".into());
                }
                *metric = metric.trim().to_ascii_lowercase();
                *role = role.trim().to_ascii_lowercase();
                check_text(metric, 64, true, "claimMetric")?;
                check_text(role, 40, true, "claimRole")?;

                let (h_days, t_date, cal_ver) = resolve_target_horizon(
                    session_date,
                    *horizon_days,
                    *horizon_unit,
                    target_date,
                )?;
                *horizon_days = h_days;
                *target_date = t_date;
                *calendar_version = cal_ver;

                if outcomes.is_empty() || outcomes.len() > 5 {
                    return Err("error.claimOutcomesCount".into());
                }
                let is_positive_metric =
                    matches!(metric.as_str(), "price" | "market_cap" | "revenue");
                let mut labels_seen = BTreeSet::new();
                let mut labels_ordered = Vec::with_capacity(outcomes.len());
                let mut prob_count = 0usize;
                let mut prob_sum = 0.0_f64;
                let mut prev_val: Option<f64> = None;

                for outcome in outcomes.iter_mut() {
                    outcome.label = outcome.label.trim().to_owned();
                    check_text(&outcome.label, 40, true, "outcomeLabel")?;
                    let norm_label = outcome.label.to_ascii_lowercase();
                    if !labels_seen.insert(norm_label.clone()) {
                        return Err("error.claimDuplicateOutcomeLabel".into());
                    }
                    labels_ordered.push(norm_label);
                    if !outcome.value.is_finite() || (is_positive_metric && outcome.value <= 0.0) {
                        return Err("error.claimInvalidOutcomeValue".into());
                    }
                    if let Some(prev) = prev_val {
                        if outcome.value <= prev {
                            return Err("error.claimOutcomesNotAscending".into());
                        }
                    }
                    prev_val = Some(outcome.value);
                    if let Some(p) = outcome.probability_pct {
                        if !p.is_finite() || !(0.0..=100.0).contains(&p) {
                            return Err("error.claimProbabilityRange".into());
                        }
                        prob_count += 1;
                        prob_sum += p;
                    }
                    if outcome.assumptions.len() > 8 {
                        return Err("error.claimTooManyAssumptions".into());
                    }
                    for a in &mut outcome.assumptions {
                        *a = a.trim().to_owned();
                        check_text(a, 240, true, "outcomeAssumption")?;
                    }
                }
                // Hard invariant: probabilities must either be all omitted or all present summing to 100%.
                if prob_count > 0
                    && (prob_count != outcomes.len() || (prob_sum - 100.0).abs() > 0.01)
                {
                    return Err("error.claimProbabilitySum".into());
                }
                let h_key = match *horizon_days {
                    Some(d) => format!("{}:{d}", horizon_unit.as_str()),
                    None if !target_date.is_empty() => format!("date:{target_date}"),
                    None => "unspecified".into(),
                };
                *comparability_key =
                    format!("{metric}:{role}:{h_key}:{}", labels_ordered.join(","));
            }
            ResearchClaim::Condition {
                id,
                role,
                statement,
                metric,
                op,
                threshold,
                valid_until,
                fill_probability_pct,
                ..
            } => {
                *id = id.trim().to_owned();
                if id.is_empty() {
                    *id = format!("cond-{}", idx + 1);
                }
                check_text(id, 64, true, "claimId")?;
                if !seen_ids.insert(id.clone()) {
                    return Err("error.journalDuplicateClaimId".into());
                }
                *statement = statement.trim().to_owned();
                check_text(statement, 600, true, "conditionStatement")?;
                *metric = metric
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_ascii_lowercase());
                let pred_parts = [metric.is_some(), op.is_some(), threshold.is_some()];
                let any_pred = pred_parts.iter().any(|&b| b);
                let all_pred = pred_parts.iter().all(|&b| b);
                if any_pred && !all_pred {
                    return Err("error.claimIncompletePredicate".into());
                }
                if let Some(t) = *threshold {
                    if !t.is_finite() {
                        return Err("error.claimInvalidOutcomeValue".into());
                    }
                    if metric.as_deref() == Some("price") && t <= 0.0 {
                        return Err("error.claimInvalidOutcomeValue".into());
                    }
                    // Hard invariant: pullback buy-limit must not exceed anchor price; use breakout_trigger instead.
                    if *role == ConditionRole::EntryLimit && metric.as_deref() == Some("price") {
                        if let Some(anchor) = anchor_price {
                            if t > anchor + 1e-6 {
                                return Err("error.claimEntryLimitAboveAnchor".into());
                            }
                        }
                    }
                }
                *valid_until = check_date(valid_until, false, "validUntil")?;
                if !valid_until.is_empty() {
                    let v_date = NaiveDate::parse_from_str(valid_until, "%Y-%m-%d").unwrap();
                    if v_date < session {
                        return Err("error.claimValidUntilBeforeSession".into());
                    }
                    if *role == ConditionRole::EntryLimit {
                        if let Some(et) = entry_target {
                            if v_date > et {
                                return Err("error.claimEntryLimitAfterHorizon".into());
                            }
                        }
                    }
                }
                if let Some(p) = *fill_probability_pct {
                    if !p.is_finite() || !(0.0..=100.0).contains(&p) {
                        return Err("error.claimProbabilityRange".into());
                    }
                }
            }
            ResearchClaim::Argument {
                id,
                side,
                statement,
                source_url,
                ..
            } => {
                *id = id.trim().to_owned();
                if id.is_empty() {
                    *id = format!("arg-{}", idx + 1);
                }
                check_text(id, 64, true, "claimId")?;
                if !seen_ids.insert(id.clone()) {
                    return Err("error.journalDuplicateClaimId".into());
                }
                *statement = statement.trim().to_owned();
                check_text(statement, 1200, true, "argumentStatement")?;
                *source_url = check_optional_https_url(source_url, "sourceUrl")?;
                if !source_url.is_empty() {
                    let side_key = format!("{side:?}");
                    if !seen_arg_urls.insert((side_key, source_url.clone())) {
                        return Err("error.claimDuplicateSourceUrl".into());
                    }
                }
            }
        }
    }
    Ok(())
}

/// Evaluates price `Distribution` claim realizations for a single entry using a caller-supplied
/// `(symbol, target_date, max_date) -> Option<(trade_date, close)>` lookup closure.
pub(super) fn evaluate_claim_realizations<F>(
    entry: &JournalEntry,
    canonical_symbol: &str,
    today: &str,
    today_date: Option<NaiveDate>,
    max_lag_days: u64,
    lookup: &F,
) -> Vec<ClaimRealization>
where
    F: Fn(&str, &str, &str) -> Option<(String, f64)>,
{
    let mut out = Vec::new();
    for claim in &entry.claims {
        let ResearchClaim::Distribution {
            id,
            metric,
            role,
            target_date,
            outcomes,
            comparability_key,
            ..
        } = claim
        else {
            continue;
        };
        let t_date = target_date.trim();
        if metric != "price" || t_date.is_empty() {
            continue;
        }
        let t_parsed = NaiveDate::parse_from_str(t_date, "%Y-%m-%d").ok();
        let rem = today_date.zip(t_parsed).map(|(t, d)| (d - t).num_days());
        let mut cr = ClaimRealization {
            claim_id: id.clone(),
            role: role.clone(),
            metric: metric.clone(),
            comparability_key: comparability_key.clone(),
            status: RealizationStatus::Pending,
            target_date: t_date.to_owned(),
            days_remaining: rem,
            realized_date: None,
            realized_value: None,
            realized_return_pct: None,
            nearest_outcome: None,
        };
        if t_date <= today {
            let max_date = t_parsed
                .and_then(|d| d.checked_add_days(Days::new(max_lag_days)))
                .map(|d| d.to_string())
                .unwrap_or_else(|| t_date.to_owned());
            if let Some((r_date, r_price)) = lookup(canonical_symbol, t_date, &max_date) {
                cr.status = RealizationStatus::Matured;
                cr.realized_date = Some(r_date);
                cr.realized_value = Some((r_price * 10000.0).round() / 10000.0);
                cr.realized_return_pct = entry
                    .anchor_price
                    .filter(|p| *p > 0.0)
                    .map(|anchor| (((r_price / anchor) - 1.0) * 10000.0).round() / 100.0);
                cr.nearest_outcome = outcomes
                    .iter()
                    .min_by(|a, b| {
                        (a.value - r_price)
                            .abs()
                            .total_cmp(&(b.value - r_price).abs())
                    })
                    .map(|o| o.label.clone());
            } else {
                cr.status = RealizationStatus::MissingPrice;
            }
        }
        out.push(cr);
    }
    out
}

fn predicate_matches(op: PredicateOp, observed: f64, threshold: f64) -> bool {
    const EPS: f64 = 1e-6;
    match op {
        PredicateOp::Lte => observed <= threshold + EPS,
        PredicateOp::Lt => observed < threshold - EPS,
        PredicateOp::Gte => observed + EPS >= threshold,
        PredicateOp::Gt => observed > threshold + EPS,
    }
}

pub(super) fn observed_civil_date(raw: &str) -> Option<NaiveDate> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(crate::calendar::us_eastern_date_at(
            dt.with_timezone(&chrono::Utc),
        ));
    }
    trimmed
        .get(..10)
        .and_then(|prefix| NaiveDate::parse_from_str(prefix, "%Y-%m-%d").ok())
}

fn condition_eval_start_date(entry: &JournalEntry) -> Option<(String, NaiveDate)> {
    let session = NaiveDate::parse_from_str(entry.session_date.trim(), "%Y-%m-%d").ok();
    let observed = observed_civil_date(&entry.anchor_observed_at);
    let anchor = match (session, observed) {
        (Some(s), Some(o)) => Some(s.max(o)),
        (Some(s), None) => Some(s),
        (None, Some(o)) => Some(o),
        (None, None) => None,
    }?;
    // Daily OHLC bars carry no intraday timestamps, so same-day high/low values cannot prove
    // a crossing happened after the condition was observed; evaluate strictly on later dates.
    let next = anchor.checked_add_days(Days::new(1))?;
    Some((next.format("%Y-%m-%d").to_string(), next))
}

fn has_weekday_in_range(start: NaiveDate, end: NaiveDate) -> bool {
    let mut cur = start;
    while cur <= end {
        if !matches!(cur.weekday(), Weekday::Sat | Weekday::Sun) {
            return true;
        }
        match cur.checked_add_days(Days::new(1)) {
            Some(next) => cur = next,
            None => break,
        }
    }
    false
}

/// Evaluates all `ResearchClaim::Condition` items on an entry against cached `stock_daily` bars
/// strictly after the condition's observation/session date (`trade_date > max(session_date,
/// anchor_observed_date)`, up to `min(today, valid_until)`) and US Eastern `today`.
pub(super) fn evaluate_condition_claims<F>(
    entry: &JournalEntry,
    canonical_symbol: &str,
    today: &str,
    today_date: Option<NaiveDate>,
    load_bars: &F,
) -> Vec<ConditionEvaluation>
where
    F: Fn(&str, &str, &str) -> Vec<PriceBarSample>,
{
    let eval_start = condition_eval_start_date(entry);
    let mut out = Vec::new();
    for claim in &entry.claims {
        let ResearchClaim::Condition {
            id,
            role,
            statement,
            metric,
            op,
            threshold,
            valid_until,
            status,
            ..
        } = claim
        else {
            continue;
        };
        let valid_str = valid_until.trim();
        let valid_parsed = (!valid_str.is_empty())
            .then(|| NaiveDate::parse_from_str(valid_str, "%Y-%m-%d").ok())
            .flatten();
        let days_remaining = today_date
            .zip(valid_parsed)
            .map(|(t, v)| (v - t).num_days());

        let mut eval = ConditionEvaluation {
            claim_id: id.clone(),
            role: *role,
            statement: statement.clone(),
            status: match status {
                ConditionStatus::Pending => ConditionEvalStatus::Pending,
                ConditionStatus::Triggered => ConditionEvalStatus::Triggered,
                ConditionStatus::Expired => ConditionEvalStatus::Expired,
                ConditionStatus::Confirmed => ConditionEvalStatus::Confirmed,
                ConditionStatus::Refuted => ConditionEvalStatus::Refuted,
            },
            valid_until: valid_str.to_owned(),
            metric: metric.clone(),
            op: *op,
            threshold: *threshold,
            trigger_date: None,
            trigger_value: None,
            price_basis: None,
            days_remaining,
        };

        if *status != ConditionStatus::Pending {
            out.push(eval);
            continue;
        }

        let is_price_predicate = metric.as_deref() == Some("price");
        if let (true, Some(pred_op), Some(thresh)) = (is_price_predicate, *op, *threshold) {
            let end_date = if !valid_str.is_empty() && valid_str < today {
                valid_str
            } else {
                today
            };
            let end_parsed = NaiveDate::parse_from_str(end_date, "%Y-%m-%d").ok();
            let active_window = eval_start
                .as_ref()
                .filter(|(start_str, _)| start_str.as_str() <= end_date);
            let bars = if let Some((start_str, _)) = active_window {
                load_bars(canonical_symbol, start_str, end_date)
            } else {
                Vec::new()
            };
            let mut matched = None;
            if let Some((start_str, _)) = active_window {
                for bar in &bars {
                    if bar.trade_date.as_str() < start_str.as_str() {
                        continue;
                    }
                    let (observed, basis) = match pred_op {
                        PredicateOp::Lte | PredicateOp::Lt => match bar.low {
                            Some(lo) if lo.is_finite() && lo > 0.0 => (lo, "daily_low"),
                            _ => (bar.close, "daily_close"),
                        },
                        PredicateOp::Gte | PredicateOp::Gt => match bar.high {
                            Some(hi) if hi.is_finite() && hi > 0.0 => (hi, "daily_high"),
                            _ => (bar.close, "daily_close"),
                        },
                    };
                    if predicate_matches(pred_op, observed, thresh) {
                        matched = Some((
                            bar.trade_date.clone(),
                            (observed * 10000.0).round() / 10000.0,
                            basis.to_owned(),
                        ));
                        break;
                    }
                }
            }
            if let Some((t_date, t_val, basis)) = matched {
                eval.status = ConditionEvalStatus::Triggered;
                eval.trigger_date = Some(t_date);
                eval.trigger_value = Some(t_val);
                eval.price_basis = Some(basis);
            } else if !valid_str.is_empty() && valid_str < today {
                eval.status = ConditionEvalStatus::Expired;
            } else if let Some((_, start_date)) = active_window {
                let expects_bar =
                    end_parsed.is_none_or(|end| has_weekday_in_range(*start_date, end));
                if bars.is_empty() && expects_bar {
                    eval.status = ConditionEvalStatus::MissingPrice;
                }
            }
        } else if !valid_str.is_empty() && valid_str < today {
            eval.status = ConditionEvalStatus::Expired;
        }

        out.push(eval);
    }
    out
}
