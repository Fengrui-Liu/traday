use crate::{
    calendar::{resolve_horizon_date, us_eastern_today, HorizonUnit},
    links::{EntityKind, EntityLink, EntityLinkQuery, LinkRelation},
    store::Store,
    tools::{i18n_err, parse_validated, ConnectionSource, SourceTool, ToolSpec, SHARED},
    warehouse::Warehouse,
};
use chrono::{Days, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum Stance {
    Holding,
    Focused,
    Watching,
    Abandoned,
}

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

fn default_price_metric() -> String {
    "price".into()
}
fn default_valuation_role() -> String {
    "valuation".into()
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum ReviewVerdict {
    Keep,
    Revise,
    Reopen,
    Defer,
}

#[derive(
    Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS,
)]
#[serde(rename_all = "lowercase")]
pub enum CatalystKind {
    #[default]
    Upcoming,
    Past,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct JournalCatalyst {
    pub title: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub published_date: String,
    #[serde(default)]
    pub kind: CatalystKind,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source_url: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct JournalEntry {
    pub id: String,
    pub revision: i64,
    pub symbol: String,
    #[serde(default)]
    pub company_name: String,
    pub session_date: String,
    pub stance: Stance,
    #[serde(default)]
    pub previous_stance: Option<Stance>,
    #[serde(default)]
    pub direction: Option<ResearchDirection>,
    #[serde(default)]
    pub conviction: Option<Conviction>,
    #[serde(default)]
    pub anchor_price: Option<f64>,
    #[serde(default)]
    pub anchor_change_pct: Option<f64>,
    #[serde(default)]
    pub target_bear: Option<f64>,
    #[serde(default)]
    pub target_base: Option<f64>,
    #[serde(default)]
    pub target_bull: Option<f64>,
    #[serde(default)]
    pub target_horizon_days: Option<u16>,
    #[serde(default)]
    pub target_horizon_unit: HorizonUnit,
    #[serde(default)]
    pub target_date: String,
    #[serde(default)]
    pub target_calendar_version: String,
    pub summary: String,
    #[serde(default)]
    pub analysis: String,
    #[serde(default)]
    pub invalidation: String,
    #[serde(default)]
    pub review_date: String,
    #[serde(default)]
    pub review_note: String,
    #[serde(default)]
    pub catalysts: Vec<JournalCatalyst>,
    #[serde(default)]
    pub claims: Vec<ResearchClaim>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub review_verdict: Option<ReviewVerdict>,
    #[serde(default)]
    pub source_quote: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum EvidenceStatus {
    Support,
    Mixed,
    Against,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SharedEvent {
    #[serde(default)]
    pub id: String,
    pub category: String,
    pub title: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub published_date: String,
    #[serde(default)]
    pub impact: String,
    #[serde(default)]
    pub source_url: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MacroJudgment {
    pub title: String,
    pub rationale: String,
    pub evidence: EvidenceStatus,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct JournalDay {
    pub session_date: String,
    #[serde(default)]
    pub revision: i64,
    #[serde(default)]
    pub headline: String,
    #[serde(default)]
    pub market_note: String,
    #[serde(default)]
    pub shared_events: Vec<SharedEvent>,
    #[serde(default)]
    pub macro_judgments: Vec<MacroJudgment>,
    #[serde(default)]
    pub updated_at: String,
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

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct JournalTicker {
    pub symbol: String,
    #[serde(default)]
    pub company_name: String,
    #[serde(default)]
    pub pe: Option<f64>,
    #[serde(default)]
    pub forward_pe: Option<f64>,
    #[serde(default)]
    pub weight_pct: Option<f64>,
    #[serde(default)]
    pub next_catalyst: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct JournalHolding {
    pub symbol: String,
    pub broker: String,
    pub account_count: u32,
    pub quantity: f64,
    pub currency: String,
    pub market_value: Option<f64>,
    pub weight_pct: Option<f64>,
    pub unrealized_pnl: Option<f64>,
    pub unrealized_pnl_pct: Option<f64>,
    pub as_of: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum RealizationStatus {
    Pending,
    Matured,
    MissingPrice,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum RealizationTier {
    Bear,
    Base,
    Bull,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct JournalRealization {
    pub status: RealizationStatus,
    pub target_date: String,
    pub horizon_days: Option<u16>,
    #[serde(default)]
    pub horizon_unit: HorizonUnit,
    #[serde(default)]
    pub comparability_key: String,
    pub days_remaining: Option<i64>,
    pub anchor_price: Option<f64>,
    pub realized_date: Option<String>,
    pub realized_price: Option<f64>,
    pub realized_return_pct: Option<f64>,
    pub nearest_tier: Option<RealizationTier>,
    #[serde(default)]
    pub claim_realizations: Vec<ClaimRealization>,
}

#[derive(Clone, Debug, Deserialize, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct JournalBundle {
    pub entries: Vec<JournalEntry>,
    pub days: Vec<JournalDay>,
    pub tickers: Vec<JournalTicker>,
    #[serde(default)]
    pub holdings: Vec<JournalHolding>,
    #[serde(default)]
    pub realizations: BTreeMap<String, JournalRealization>,
    #[serde(default)]
    pub links: Vec<EntityLink>,
}

const CHANGED: &str = "error.journalChanged";

fn db(_: rusqlite::Error) -> String {
    "error.journalDb".into()
}

fn field_key(name: &str) -> String {
    format!("error.journalField.{name}")
}

fn check_text(text: &str, limit: usize, required: bool, field: &str) -> Result<()> {
    if (required && text.trim().is_empty()) || text.chars().count() > limit || text.contains('\0') {
        return Err(i18n_err(
            "error.journalTextInvalid",
            json!({"field": field_key(field), "limit": limit}),
        ));
    }
    Ok(())
}

fn normalize_symbol(raw: &str) -> Result<String> {
    let symbol = raw.trim().to_ascii_uppercase();
    let valid = !symbol.is_empty()
        && symbol.len() <= 15
        && symbol
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-' || b == b'.');
    if !valid {
        return Err("error.journalInvalidSymbol".into());
    }
    Ok(symbol)
}

fn check_date(raw: &str, required: bool, field: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        if required {
            return Err(i18n_err(
                "error.journalDateRequired",
                json!({"field": field_key(field)}),
            ));
        }
        return Ok(String::new());
    }
    NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").map_err(|_| {
        i18n_err(
            "error.journalDateFormat",
            json!({"field": field_key(field)}),
        )
    })?;
    Ok(trimmed.to_owned())
}

fn resolve_target_horizon(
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
            calendar_version = crate::calendar::NYSE_CALENDAR_VERSION.to_owned();
        }
    }
    Ok((horizon_days, target_date, calendar_version))
}

fn check_optional_https_url(raw: &str, field: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    check_text(trimmed, 400, false, field)?;
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return Err("error.journalInvalidSourceUrl".into());
    }
    Ok(trimmed.to_owned())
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

fn validate_claims(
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

fn check_positive(v: Option<f64>, field: &str) -> Result<Option<f64>> {
    match v {
        None => Ok(None),
        Some(n) if n.is_finite() && n > 0.0 && n < 1_000_000_000.0 => Ok(Some(n)),
        _ => Err(i18n_err(
            "error.journalPositiveNumber",
            json!({"field": field_key(field)}),
        )),
    }
}

fn check_finite(v: Option<f64>, min: f64, max: f64, field: &str) -> Result<Option<f64>> {
    match v {
        None => Ok(None),
        Some(n) if n.is_finite() && (min..=max).contains(&n) => Ok(Some(n)),
        _ => Err(i18n_err(
            "error.journalRangeNumber",
            json!({"field": field_key(field)}),
        )),
    }
}

fn check_targets(bear: Option<f64>, base: Option<f64>, bull: Option<f64>) -> Result<()> {
    if let (Some(lo), Some(mid)) = (bear, base) {
        if lo > mid {
            return Err("error.journalTargetBearBase".into());
        }
    }
    if let (Some(mid), Some(hi)) = (base, bull) {
        if mid > hi {
            return Err("error.journalTargetBaseBull".into());
        }
    }
    if let (Some(lo), Some(hi)) = (bear, bull) {
        if lo > hi {
            return Err("error.journalTargetBearBull".into());
        }
    }
    Ok(())
}

macro_rules! validate_entry_fields {
    ($item:expr, $quote:ident) => {{
        $item.symbol = normalize_symbol(&$item.symbol)?;
        $item.session_date = check_date(&$item.session_date, true, "sessionDate")?;
        $item.review_date = check_date(&$item.review_date, false, "reviewDate")?;
        if $item.direction == Some(ResearchDirection::NoConsensus) && $item.conviction.is_some() {
            return Err("error.journalNoConsensusConviction".into());
        }
        let (horizon_days, target_date, calendar_version) = resolve_target_horizon(
            &$item.session_date,
            $item.target_horizon_days,
            $item.target_horizon_unit,
            &$item.target_date,
        )?;
        $item.target_horizon_days = horizon_days;
        $item.target_date = target_date;
        $item.target_calendar_version = calendar_version;
        for (field, limit, required, key) in [
            (&mut $item.company_name, 80, false, "companyName"),
            (&mut $item.summary, 280, true, "summary"),
            (&mut $item.analysis, 6000, false, "analysis"),
            (&mut $item.invalidation, 600, false, "invalidation"),
            (&mut $item.review_note, 80, false, "reviewNote"),
            (&mut $item.$quote, 800, false, "sourceQuote"),
        ] {
            *field = field.trim().to_owned();
            check_text(field, limit, required, key)?;
        }
        $item.anchor_price = check_positive($item.anchor_price, "anchorPrice")?;
        $item.anchor_change_pct =
            check_finite($item.anchor_change_pct, -100.0, 1000.0, "changePct")?;
        $item.target_bear = check_positive($item.target_bear, "targetBear")?;
        $item.target_base = check_positive($item.target_base, "targetBase")?;
        $item.target_bull = check_positive($item.target_bull, "targetBull")?;
        check_targets($item.target_bear, $item.target_base, $item.target_bull)?;
        validate_claims(
            &mut $item.claims,
            &$item.session_date,
            &$item.target_date,
            $item.anchor_price,
        )
    }};
}

fn decode_entry(doc: String) -> Result<JournalEntry> {
    serde_json::from_str(&doc).map_err(|_| "error.journalEntryCorrupt".into())
}

fn decode_day(doc: String) -> Result<JournalDay> {
    serde_json::from_str(&doc).map_err(|_| "error.journalDayCorrupt".into())
}

fn decode_ticker(doc: String) -> Result<JournalTicker> {
    serde_json::from_str(&doc).map_err(|_| "error.journalTickerCorrupt".into())
}

fn current_entry(conn: &Connection, id: &str) -> Result<Option<JournalEntry>> {
    conn.query_row(
        "SELECT document FROM journal_entry_versions WHERE id=?1 ORDER BY revision DESC LIMIT 1",
        [id],
        |r| r.get(0),
    )
    .optional()
    .map_err(db)?
    .map(decode_entry)
    .transpose()
}

fn infer_previous_stance(
    conn: &Connection,
    symbol: &str,
    session_date: &str,
    exclude_id: &str,
) -> Result<Option<Stance>> {
    let doc: Option<String> = conn
        .query_row(
            "SELECT document FROM journal_entry_versions AS v
             WHERE v.symbol=?1 AND v.session_date<?2 AND v.id!=?3
               AND v.revision=(SELECT max(revision) FROM journal_entry_versions WHERE id=v.id)
             ORDER BY v.session_date DESC, v.rowid DESC LIMIT 1",
            params![symbol, session_date, exclude_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(db)?;
    Ok(doc.and_then(|d| decode_entry(d).ok()).map(|e| e.stance))
}

impl Store {
    pub fn journal_bundle(&self) -> Result<JournalBundle> {
        let (entries, days, tickers) = {
            let conn = self.conn()?;
            let mut entry_stmt = conn
                .prepare(
                    "SELECT document FROM journal_entry_versions AS v
                     WHERE revision=(SELECT max(revision) FROM journal_entry_versions WHERE id=v.id)
                     ORDER BY session_date DESC, rowid DESC",
                )
                .map_err(db)?;
            let entries: Vec<JournalEntry> = entry_stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(db)?
                .map(|r| decode_entry(r.map_err(db)?))
                .collect::<Result<_>>()?;

            let mut day_stmt = conn
                .prepare("SELECT document FROM journal_days ORDER BY session_date DESC")
                .map_err(db)?;
            let days: Vec<JournalDay> = day_stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(db)?
                .map(|r| decode_day(r.map_err(db)?))
                .collect::<Result<_>>()?;

            let mut ticker_stmt = conn
                .prepare("SELECT document FROM journal_tickers ORDER BY symbol ASC")
                .map_err(db)?;
            let tickers: Vec<JournalTicker> = ticker_stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(db)?
                .map(|r| decode_ticker(r.map_err(db)?))
                .collect::<Result<_>>()?;
            (entries, days, tickers)
        };

        let links = self
            .list_entity_links(&EntityLinkQuery::default())
            .unwrap_or_default();

        Ok(JournalBundle {
            entries,
            days,
            tickers,
            holdings: Vec::new(),
            realizations: BTreeMap::new(),
            links,
        })
    }

    pub fn journal_day_history(&self, session_date: &str) -> Result<Vec<JournalDay>> {
        let date = check_date(session_date, true, "sessionDate")?;
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT document FROM journal_day_versions WHERE session_date=?1 ORDER BY revision DESC",
            )
            .map_err(db)?;
        let rows = stmt
            .query_map([&date], |r| r.get::<_, String>(0))
            .map_err(db)?;
        rows.map(|r| decode_day(r.map_err(db)?)).collect()
    }

    pub fn journal_entry_history(&self, id: &str) -> Result<Vec<JournalEntry>> {
        Uuid::parse_str(id).map_err(|_| "error.journalInvalidId")?;
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT document FROM journal_entry_versions WHERE id=?1 ORDER BY revision DESC",
            )
            .map_err(db)?;
        let rows = stmt
            .query_map([id], |r| r.get::<_, String>(0))
            .map_err(db)?;
        rows.map(|r| decode_entry(r.map_err(db)?)).collect()
    }

    pub fn save_journal_entry(
        &self,
        mut item: JournalEntry,
        remove: bool,
    ) -> Result<Option<JournalEntry>> {
        Uuid::parse_str(&item.id).map_err(|_| "error.journalInvalidId")?;
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(db)?;
        let old = current_entry(&tx, &item.id)?;
        if old.as_ref().map_or(0, |e| e.revision) != item.revision {
            return Err(CHANGED.into());
        }
        if remove {
            if old.is_none() {
                return Err(CHANGED.into());
            }
            tx.execute("DELETE FROM journal_entry_versions WHERE id=?1", [&item.id])
                .map_err(db)?;
            tx.commit().map_err(db)?;
            return Ok(None);
        }

        validate_entry_fields!(item, source_quote)?;

        if item.tags.len() > 12 {
            return Err("error.journalTooManyTags".into());
        }
        for tag in &mut item.tags {
            *tag = tag.trim().to_owned();
            check_text(tag, 24, true, "tag")?;
        }
        if item.catalysts.len() > 12 {
            return Err("error.journalTooManyCatalysts".into());
        }
        let mut seen_cat_urls = BTreeSet::new();
        for c in &mut item.catalysts {
            c.title = c.title.trim().to_owned();
            c.date = check_date(&c.date, false, "eventDate")?;
            c.published_date = check_date(&c.published_date, false, "publishedDate")?;
            c.note = c.note.trim().to_owned();
            c.source_url = check_optional_https_url(&c.source_url, "sourceUrl")?;
            check_text(&c.title, 100, true, "eventTitle")?;
            check_text(&c.note, 240, false, "eventNote")?;
            if !c.source_url.is_empty() && !seen_cat_urls.insert(c.source_url.clone()) {
                return Err("error.claimDuplicateSourceUrl".into());
            }
        }

        // Prevent duplicate active entry for the same (symbol, session_date) under a different ID.
        let duplicate: Option<String> = tx
            .query_row(
                "SELECT id FROM journal_entry_versions AS v
                 WHERE v.symbol=?1 AND v.session_date=?2 AND v.id!=?3
                   AND v.revision=(SELECT max(revision) FROM journal_entry_versions WHERE id=v.id)
                 LIMIT 1",
                params![&item.symbol, &item.session_date, &item.id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db)?;
        if duplicate.is_some() {
            return Err(i18n_err(
                "error.journalDuplicateSession",
                json!({"symbol": item.symbol, "date": item.session_date}),
            ));
        }

        if item.previous_stance.is_none() {
            item.previous_stance =
                infer_previous_stance(&tx, &item.symbol, &item.session_date, &item.id)?;
        }

        item.revision += 1;
        item.updated_at = Utc::now().to_rfc3339();
        let doc = serde_json::to_string(&item).map_err(|_| "error.journalSerialize")?;
        tx.execute(
            "INSERT INTO journal_entry_versions(id,revision,symbol,session_date,document) VALUES(?1,?2,?3,?4,?5)",
            params![&item.id, item.revision, &item.symbol, &item.session_date, doc],
        )
        .map_err(db)?;

        // Ensure tracked ticker exists if not already present (never clobbers user PE/Fwd PE).
        let existing_ticker: Option<String> = tx
            .query_row(
                "SELECT document FROM journal_tickers WHERE symbol=?1",
                [&item.symbol],
                |r| r.get(0),
            )
            .optional()
            .map_err(db)?;
        if existing_ticker.is_none() {
            let next_catalyst = item
                .catalysts
                .iter()
                .find(|c| c.kind == CatalystKind::Upcoming)
                .map(|c| {
                    if c.date.len() >= 10 {
                        format!("{} {}", c.date[5..10].replace('-', "/"), c.title)
                    } else {
                        c.title.clone()
                    }
                })
                .unwrap_or_default();
            let ticker = JournalTicker {
                symbol: item.symbol.clone(),
                company_name: item.company_name.clone(),
                pe: None,
                forward_pe: None,
                weight_pct: None,
                next_catalyst,
                updated_at: item.updated_at.clone(),
            };
            tx.execute(
                "INSERT INTO journal_tickers(symbol,document) VALUES(?1,?2)",
                params![
                    &ticker.symbol,
                    serde_json::to_string(&ticker).map_err(|_| "error.journalSerialize")?
                ],
            )
            .map_err(db)?;
        }

        tx.commit().map_err(db)?;
        Ok(Some(item))
    }

    pub fn save_journal_day(&self, mut day: JournalDay) -> Result<JournalDay> {
        day.session_date = check_date(&day.session_date, true, "sessionDate")?;
        day.headline = day.headline.trim().to_owned();
        day.market_note = day.market_note.trim().to_owned();
        check_text(&day.headline, 120, false, "dayHeadline")?;
        check_text(&day.market_note, 600, false, "dayMarketNote")?;
        if day.shared_events.len() > 12 {
            return Err("error.journalTooManySharedEvents".into());
        }
        let mut seen_event_urls = BTreeSet::new();
        for ev in &mut day.shared_events {
            ev.id = ev.id.trim().to_owned();
            if ev.id.is_empty() {
                ev.id = Uuid::new_v4().to_string();
            }
            ev.category = ev.category.trim().to_owned();
            ev.title = ev.title.trim().to_owned();
            ev.date = check_date(&ev.date, false, "sharedEventDate")?;
            ev.published_date = check_date(&ev.published_date, false, "publishedDate")?;
            ev.impact = ev.impact.trim().to_owned();
            ev.source_url = check_optional_https_url(&ev.source_url, "sourceUrl")?;
            check_text(&ev.category, 20, true, "eventCategory")?;
            check_text(&ev.title, 100, true, "eventTitle")?;
            check_text(&ev.impact, 300, false, "eventImpact")?;
            if !ev.source_url.is_empty() && !seen_event_urls.insert(ev.source_url.clone()) {
                return Err("error.claimDuplicateSourceUrl".into());
            }
        }
        if day.macro_judgments.len() > 12 {
            return Err("error.journalTooManyMacroJudgments".into());
        }
        for item in &mut day.macro_judgments {
            item.title = item.title.trim().to_owned();
            item.rationale = item.rationale.trim().to_owned();
            check_text(&item.title, 120, true, "judgmentTitle")?;
            check_text(&item.rationale, 800, true, "judgmentRationale")?;
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(db)?;
        let current_rev: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(revision), 0) FROM journal_day_versions WHERE session_date=?1",
                [&day.session_date],
                |r| r.get(0),
            )
            .map_err(db)?;
        if day.revision != current_rev {
            return Err(CHANGED.into());
        }
        day.revision = current_rev + 1;
        day.updated_at = Utc::now().to_rfc3339();
        let doc = serde_json::to_string(&day).map_err(|_| "error.journalSerialize")?;
        tx.execute(
            "INSERT INTO journal_day_versions(session_date,revision,document) VALUES(?1,?2,?3)",
            params![&day.session_date, day.revision, &doc],
        )
        .map_err(db)?;
        tx.execute(
            "INSERT INTO journal_days(session_date,document) VALUES(?1,?2)
             ON CONFLICT(session_date) DO UPDATE SET document=excluded.document",
            params![&day.session_date, &doc],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(day)
    }

    pub fn save_journal_ticker(
        &self,
        mut ticker: JournalTicker,
        remove: bool,
    ) -> Result<Option<JournalTicker>> {
        ticker.symbol = normalize_symbol(&ticker.symbol)?;
        let conn = self.conn()?;
        if remove {
            conn.execute(
                "DELETE FROM journal_tickers WHERE symbol=?1",
                [&ticker.symbol],
            )
            .map_err(db)?;
            return Ok(None);
        }
        ticker.company_name = ticker.company_name.trim().to_owned();
        ticker.next_catalyst = ticker.next_catalyst.trim().to_owned();
        check_text(&ticker.company_name, 80, false, "companyName")?;
        check_text(&ticker.next_catalyst, 100, false, "nextCatalyst")?;
        ticker.pe = check_finite(ticker.pe, -10000.0, 100000.0, "pe")?;
        ticker.forward_pe = check_finite(ticker.forward_pe, -10000.0, 100000.0, "forwardPe")?;
        ticker.weight_pct = check_finite(ticker.weight_pct, 0.0, 100.0, "weightPct")?;
        ticker.updated_at = Utc::now().to_rfc3339();
        let doc = serde_json::to_string(&ticker).map_err(|_| "error.journalSerialize")?;
        conn.execute(
            "INSERT INTO journal_tickers(symbol,document) VALUES(?1,?2)
             ON CONFLICT(symbol) DO UPDATE SET document=excluded.document",
            params![&ticker.symbol, doc],
        )
        .map_err(db)?;
        Ok(Some(ticker))
    }
}

fn nearest_target_tier(entry: &JournalEntry, realized_price: f64) -> Option<RealizationTier> {
    let candidates = [
        entry.target_bear.map(|p| (RealizationTier::Bear, p)),
        entry.target_base.map(|p| (RealizationTier::Base, p)),
        entry.target_bull.map(|p| (RealizationTier::Bull, p)),
    ];
    candidates
        .into_iter()
        .flatten()
        .min_by(|a, b| {
            (a.1 - realized_price)
                .abs()
                .total_cmp(&(b.1 - realized_price).abs())
        })
        .map(|(tier, _)| tier)
}

/// Evaluates target-date realization for all entries with a primary `target_date` or price
/// `DistributionClaim` against `stock_daily` using US Eastern trading dates and a 7-day lag bound.
pub fn compute_realizations(
    entries: &[JournalEntry],
    warehouse: &Warehouse,
    today: &str,
) -> BTreeMap<String, JournalRealization> {
    let today_date = NaiveDate::parse_from_str(today, "%Y-%m-%d").ok();
    let mut out = BTreeMap::new();
    const MAX_REALIZATION_LAG_DAYS: u64 = 7;

    let lookup = |sym: &str, target_date: &str, max_date: &str| -> Option<(String, f64)> {
        warehouse
            .with(|db| {
                db.query_row(
                    "SELECT trade_date, close FROM stock_daily
                     WHERE symbol=?1 AND trade_date>=?2 AND trade_date<=?3
                     ORDER BY trade_date ASC LIMIT 1",
                    params![sym, target_date, max_date],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)),
                )
                .optional()
            })
            .ok()
            .flatten()
    };

    for entry in entries {
        let has_primary = !entry.target_date.trim().is_empty();
        let price_claims: Vec<_> = entry
            .claims
            .iter()
            .filter_map(|c| match c {
                ResearchClaim::Distribution {
                    id,
                    metric,
                    role,
                    target_date,
                    outcomes,
                    comparability_key,
                    ..
                } if metric == "price" && !target_date.trim().is_empty() => {
                    Some((id, metric, role, target_date, outcomes, comparability_key))
                }
                _ => None,
            })
            .collect();
        if !has_primary && price_claims.is_empty() {
            continue;
        }
        let canonical = crate::sources::Sources::canonical_symbol(&entry.symbol);
        let mut claim_realizations = Vec::with_capacity(price_claims.len());
        for (cid, metric, role, t_date, outcomes, comp_key) in price_claims {
            let t_parsed = NaiveDate::parse_from_str(t_date.trim(), "%Y-%m-%d").ok();
            let rem = today_date.zip(t_parsed).map(|(t, d)| (d - t).num_days());
            let mut cr = ClaimRealization {
                claim_id: cid.clone(),
                role: role.clone(),
                metric: metric.clone(),
                comparability_key: comp_key.clone(),
                status: RealizationStatus::Pending,
                target_date: t_date.trim().to_owned(),
                days_remaining: rem,
                realized_date: None,
                realized_value: None,
                realized_return_pct: None,
                nearest_outcome: None,
            };
            if t_date.trim() <= today {
                let max_date = t_parsed
                    .and_then(|d| d.checked_add_days(Days::new(MAX_REALIZATION_LAG_DAYS)))
                    .map(|d| d.to_string())
                    .unwrap_or_else(|| t_date.trim().to_owned());
                if let Some((r_date, r_price)) = lookup(&canonical, t_date.trim(), &max_date) {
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
            claim_realizations.push(cr);
        }

        let target_date = entry.target_date.trim();
        let target_parsed = NaiveDate::parse_from_str(target_date, "%Y-%m-%d").ok();
        let days_remaining = today_date
            .zip(target_parsed)
            .map(|(t, d)| (d - t).num_days());
        let mut realization = JournalRealization {
            status: RealizationStatus::Pending,
            target_date: target_date.to_owned(),
            horizon_days: entry.target_horizon_days,
            horizon_unit: entry.target_horizon_unit,
            comparability_key: primary_comparability_key(entry),
            days_remaining,
            anchor_price: entry.anchor_price,
            realized_date: None,
            realized_price: None,
            realized_return_pct: None,
            nearest_tier: None,
            claim_realizations,
        };
        if has_primary && target_date <= today {
            let max_date = target_parsed
                .and_then(|d| d.checked_add_days(Days::new(MAX_REALIZATION_LAG_DAYS)))
                .map(|d| d.to_string())
                .unwrap_or_else(|| target_date.to_owned());
            if let Some((realized_date, realized_price)) =
                lookup(&canonical, target_date, &max_date)
            {
                realization.status = RealizationStatus::Matured;
                realization.realized_date = Some(realized_date);
                realization.realized_price = Some((realized_price * 10000.0).round() / 10000.0);
                realization.realized_return_pct = entry
                    .anchor_price
                    .filter(|p| *p > 0.0)
                    .map(|anchor| (((realized_price / anchor) - 1.0) * 10000.0).round() / 100.0);
                realization.nearest_tier = nearest_target_tier(entry, realized_price);
            } else {
                realization.status = RealizationStatus::MissingPrice;
            }
        }
        out.insert(entry.id.clone(), realization);
    }
    out
}

pub fn enrich_bundle(mut bundle: JournalBundle, warehouse: &Warehouse) -> JournalBundle {
    let today = us_eastern_today();
    bundle.holdings = crate::portfolio::journal_holdings_summary(warehouse).unwrap_or_default();
    bundle.realizations = compute_realizations(&bundle.entries, warehouse, &today);
    bundle
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct JournalEntriesQuery {
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    stance: Option<Stance>,
    #[serde(default = "default_true")]
    only_latest: bool,
    #[serde(default)]
    only_due: bool,
    #[serde(default = "default_entries_limit")]
    #[schemars(range(min = 1, max = 200))]
    limit: usize,
}

fn default_true() -> bool {
    true
}
fn default_entries_limit() -> usize {
    60
}

#[derive(Serialize)]
struct JournalEntryRow<'a> {
    id: &'a str,
    revision: i64,
    symbol: &'a str,
    company_name: &'a str,
    session_date: &'a str,
    stance: Stance,
    previous_stance: Option<Stance>,
    direction: Option<ResearchDirection>,
    conviction: Option<Conviction>,
    anchor_price: Option<f64>,
    live_price: Option<f64>,
    live_price_date: Option<String>,
    price_source: &'static str,
    target_bear: Option<f64>,
    target_base: Option<f64>,
    target_bull: Option<f64>,
    target_horizon_days: Option<u16>,
    target_horizon_unit: HorizonUnit,
    target_date: &'a str,
    comparability_key: String,
    base_upside_pct: Option<f64>,
    holding_weight_pct: Option<f64>,
    holding_pnl_pct: Option<f64>,
    realization_status: Option<RealizationStatus>,
    realized_price: Option<f64>,
    realized_return_pct: Option<f64>,
    nearest_tier: Option<RealizationTier>,
    claims_count: usize,
    review_date: &'a str,
    review_verdict: Option<ReviewVerdict>,
    summary: &'a str,
    invalidation: &'a str,
    updated_at: &'a str,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EntityLinksToolArgs {
    #[serde(default)]
    kind: Option<EntityKind>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    relation: Option<LinkRelation>,
    #[serde(default = "default_links_limit")]
    #[schemars(range(min = 1, max = 200))]
    limit: usize,
}

fn default_links_limit() -> usize {
    100
}

/// Exposes local investment journal records joined with synced holdings, target realizations,
/// and the universal immutable provenance graph as read-only OpenUI dashboard & agent tools.
pub fn source() -> ConnectionSource {
    ConnectionSource {
        id: "journal".into(),
        name: "投资日记".into(),
        kind: "journal",
        external: true,
        summary: "本地投资日记 · 立场、研究方向、可组合预测、目标到期兑现、持仓与溯源关系图",
        probe: Value::Null,
        tools: vec![
            SourceTool::new(
                "journal_entries",
                "读取本地投资日记记录，自动关联 stock_daily 最新收盘价（缺失时返回 null 且 price_source=missing，绝不静默拿旧锚定价冒充现价）、已同步券商持仓权重/浮盈、目标口径 comparability_key 以及按美东交易日评估的目标价到期兑现状态（pending/matured/missing_price）。支持按 symbol、stance、onlyLatest 与 onlyDue 筛选。",
                SHARED,
                json!({
                    "asOf": "date",
                    "columns": [
                        "id", "revision", "symbol", "company_name", "session_date", "stance", "previous_stance",
                        "direction", "conviction", "anchor_price", "live_price", "live_price_date",
                        "price_source", "target_bear", "target_base", "target_bull",
                        "target_horizon_days", "target_horizon_unit", "target_date",
                        "comparability_key", "base_upside_pct", "holding_weight_pct",
                        "holding_pnl_pct", "realization_status", "realized_price",
                        "realized_return_pct", "nearest_tier", "claims_count", "review_date",
                        "review_verdict", "summary", "invalidation", "updated_at"
                    ],
                    "rows": [{
                        "id": "string", "revision": "integer", "symbol": "string", "company_name": "string",
                        "session_date": "date", "stance": "string", "previous_stance": "string | null",
                        "direction": "string | null", "conviction": "string | null",
                        "anchor_price": "number | null", "live_price": "number | null",
                        "live_price_date": "date | null", "price_source": "string",
                        "target_bear": "number | null", "target_base": "number | null",
                        "target_bull": "number | null", "target_horizon_days": "integer | null",
                        "target_horizon_unit": "string", "target_date": "string",
                        "comparability_key": "string", "base_upside_pct": "number | null",
                        "holding_weight_pct": "number | null", "holding_pnl_pct": "number | null",
                        "realization_status": "string | null", "realized_price": "number | null",
                        "realized_return_pct": "number | null", "nearest_tier": "string | null",
                        "claims_count": "integer", "review_date": "string",
                        "review_verdict": "string | null", "summary": "string",
                        "invalidation": "string", "updated_at": "string"
                    }],
                    "truncated": false
                }),
                |ctx, args: JournalEntriesQuery| {
                    Box::pin(async move {
                        let today = us_eastern_today();
                        let Some(store) = ctx.sources.store.as_ref() else {
                            return Ok(json!({
                                "asOf": today,
                                "rows": [],
                                "truncated": false
                            }));
                        };
                        let bundle = enrich_bundle(store.journal_bundle()?, &ctx.sources.warehouse);
                        let today_parsed = NaiveDate::parse_from_str(&today, "%Y-%m-%d").ok();
                        let sym_filter = args
                            .symbol
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(crate::sources::Sources::canonical_symbol);
                        let holding_map: BTreeMap<String, &JournalHolding> = bundle
                            .holdings
                            .iter()
                            .map(|h| (crate::sources::Sources::canonical_symbol(&h.symbol), h))
                            .collect();
                        let ticker_map: BTreeMap<&str, &JournalTicker> = bundle
                            .tickers
                            .iter()
                            .map(|t| (t.symbol.as_str(), t))
                            .collect();

                        let mut latest_seen = std::collections::BTreeSet::new();
                        let mut selected: Vec<&JournalEntry> = Vec::new();
                        let mut entries_sorted: Vec<&JournalEntry> = bundle.entries.iter().collect();
                        entries_sorted.sort_by(|a, b| {
                            b.session_date
                                .cmp(&a.session_date)
                                .then_with(|| b.revision.cmp(&a.revision))
                        });

                        for entry in entries_sorted {
                            if let Some(ref sym) = sym_filter {
                                if crate::sources::Sources::canonical_symbol(&entry.symbol) != *sym {
                                    continue;
                                }
                            }
                            if args.only_latest && !latest_seen.insert(entry.symbol.as_str()) {
                                continue;
                            }
                            if let Some(st) = args.stance {
                                if entry.stance != st {
                                    continue;
                                }
                            }
                            if args.only_due {
                                let review_due = today_parsed
                                    .zip(NaiveDate::parse_from_str(&entry.review_date, "%Y-%m-%d").ok())
                                    .is_some_and(|(t, r)| (r - t).num_days() <= 30);
                                let target_due = !entry.target_date.is_empty()
                                    && entry.target_date.as_str() <= today.as_str();
                                if !review_due && !target_due {
                                    continue;
                                }
                            }
                            selected.push(entry);
                        }

                        let limit = args.limit.clamp(1, 200);
                        let truncated = selected.len() > limit;
                        selected.truncate(limit);

                        // Fetch latest cached local close + trade_date strictly from stock_daily (never fall back silently to stale anchor_price).
                        let latest_prices: BTreeMap<String, (String, f64)> = ctx
                            .sources
                            .warehouse
                            .with(|db| {
                                let mut out = BTreeMap::new();
                                let mut stmt = db.prepare(
                                    "SELECT trade_date, close FROM stock_daily WHERE symbol=?1 ORDER BY trade_date DESC LIMIT 1",
                                )?;
                                for entry in &selected {
                                    let canonical =
                                        crate::sources::Sources::canonical_symbol(&entry.symbol);
                                    if out.contains_key(&canonical) {
                                        continue;
                                    }
                                    if let Some(pair) = stmt
                                        .query_row([&canonical], |r| {
                                            Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
                                        })
                                        .optional()?
                                    {
                                        out.insert(canonical, pair);
                                    }
                                }
                                Ok(out)
                            })
                            .unwrap_or_default();

                        let rows: Vec<JournalEntryRow<'_>> = selected
                            .into_iter()
                            .map(|e| {
                                let canonical = crate::sources::Sources::canonical_symbol(&e.symbol);
                                let live_pair = latest_prices.get(&canonical);
                                let live_price = live_pair.map(|(_, c)| *c);
                                let live_price_date = live_pair.map(|(d, _)| d.clone());
                                let price_source = if live_price.is_some() {
                                    "stock_daily"
                                } else {
                                    "missing"
                                };
                                let base_upside_pct = match (e.target_base, live_price) {
                                    (Some(b), Some(p)) if p > 0.0 => {
                                        Some((((b - p) / p) * 1000.0).round() / 10.0)
                                    }
                                    _ => None,
                                };
                                let holding = holding_map.get(&canonical).copied();
                                let ticker = ticker_map.get(e.symbol.as_str()).copied();
                                let real = bundle.realizations.get(&e.id);
                                JournalEntryRow {
                                    id: &e.id,
                                    revision: e.revision,
                                    symbol: &e.symbol,
                                    company_name: if e.company_name.is_empty() {
                                        ticker.map(|t| t.company_name.as_str()).unwrap_or("")
                                    } else {
                                        e.company_name.as_str()
                                    },
                                    session_date: &e.session_date,
                                    stance: e.stance,
                                    previous_stance: e.previous_stance,
                                    direction: e.direction,
                                    conviction: e.conviction,
                                    anchor_price: e.anchor_price,
                                    live_price: live_price.map(|v| (v * 10000.0).round() / 10000.0),
                                    live_price_date,
                                    price_source,
                                    target_bear: e.target_bear,
                                    target_base: e.target_base,
                                    target_bull: e.target_bull,
                                    target_horizon_days: e.target_horizon_days,
                                    target_horizon_unit: e.target_horizon_unit,
                                    target_date: &e.target_date,
                                    comparability_key: primary_comparability_key(e),
                                    base_upside_pct,
                                    holding_weight_pct: holding
                                        .and_then(|h| h.weight_pct)
                                        .or_else(|| ticker.and_then(|t| t.weight_pct)),
                                    holding_pnl_pct: holding.and_then(|h| h.unrealized_pnl_pct),
                                    realization_status: real.map(|r| r.status),
                                    realized_price: real.and_then(|r| r.realized_price),
                                    realized_return_pct: real.and_then(|r| r.realized_return_pct),
                                    nearest_tier: real.and_then(|r| r.nearest_tier),
                                    claims_count: e.claims.len(),
                                    review_date: &e.review_date,
                                    review_verdict: e.review_verdict,
                                    summary: &e.summary,
                                    invalidation: &e.invalidation,
                                    updated_at: &e.updated_at,
                                }
                            })
                            .collect();

                        Ok(json!({
                            "asOf": today,
                            "rows": rows,
                            "truncated": truncated,
                        }))
                    })
                },
            ),
            SourceTool::new(
                "entity_links",
                "读取本地不可变溯源与引用关系图（日记引用研究方法、反例、支持证据、共享事件传导、组合目标依据与修订链）。支持按 kind、id、relation 筛选，适用于方法复盘与证据溯源看板。",
                SHARED,
                json!({
                    "asOf": "date",
                    "columns": [
                        "id", "from_kind", "from_id", "from_rev",
                        "to_kind", "to_id", "to_rev", "relation", "note", "created_at"
                    ],
                    "rows": [{
                        "id": "string", "from_kind": "string", "from_id": "string", "from_rev": "integer",
                        "to_kind": "string", "to_id": "string", "to_rev": "integer",
                        "relation": "string", "note": "string", "created_at": "string"
                    }],
                    "truncated": false
                }),
                |ctx, args: EntityLinksToolArgs| {
                    Box::pin(async move {
                        let today = us_eastern_today();
                        let Some(store) = ctx.sources.store.as_ref() else {
                            return Ok(json!({ "asOf": today, "rows": [], "truncated": false }));
                        };
                        let links = store.list_entity_links(&EntityLinkQuery {
                            kind: args.kind,
                            id: args.id,
                            relation: args.relation,
                            limit: Some(args.limit + 1),
                        })?;
                        let truncated = links.len() > args.limit;
                        let rows: Vec<Value> = links
                            .into_iter()
                            .take(args.limit)
                            .map(|l| {
                                json!({
                                    "id": l.id,
                                    "from_kind": l.from_kind.as_str(),
                                    "from_id": l.from_id,
                                    "from_rev": l.from_rev,
                                    "to_kind": l.to_kind.as_str(),
                                    "to_id": l.to_id,
                                    "to_rev": l.to_rev,
                                    "relation": l.relation.as_str(),
                                    "note": l.note,
                                    "created_at": l.created_at,
                                })
                            })
                            .collect();
                        Ok(json!({
                            "asOf": today,
                            "rows": rows,
                            "truncated": truncated,
                        }))
                    })
                },
            ),
        ],
    }
}

// =========================================================================
// AI Assistant Journal Tools (read_journal + propose_journal_entry)
// =========================================================================

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct JournalFocus {
    #[serde(default)]
    pub view: String,
    #[serde(default)]
    pub symbol: Option<String>,
    #[serde(default)]
    pub session_date: Option<String>,
    #[serde(default)]
    pub entry_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MethodLinkInput {
    #[schemars(length(min = 1, max = 64))]
    pub method_id: String,
    #[schemars(range(min = 1))]
    pub method_revision: i64,
    pub relation: LinkRelation,
    #[serde(default)]
    #[schemars(length(max = 300))]
    pub note: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct JournalProposal {
    #[schemars(length(min = 1, max = 15))]
    pub symbol: String,
    #[serde(default)]
    #[schemars(length(max = 80))]
    #[ts(optional = nullable)]
    pub company_name: String,
    #[serde(default)]
    pub session_date: String,
    pub stance: Stance,
    #[serde(default)]
    pub direction: Option<ResearchDirection>,
    #[serde(default)]
    pub conviction: Option<Conviction>,
    #[serde(default)]
    #[schemars(extend("exclusiveMinimum" = 0.0))]
    pub anchor_price: Option<f64>,
    #[serde(default)]
    #[schemars(range(min = -100.0, max = 1000.0))]
    pub anchor_change_pct: Option<f64>,
    #[serde(default)]
    #[schemars(extend("exclusiveMinimum" = 0.0))]
    pub target_bear: Option<f64>,
    #[serde(default)]
    #[schemars(extend("exclusiveMinimum" = 0.0))]
    pub target_base: Option<f64>,
    #[serde(default)]
    #[schemars(extend("exclusiveMinimum" = 0.0))]
    pub target_bull: Option<f64>,
    #[serde(default)]
    #[schemars(range(min = 1, max = 1095))]
    pub target_horizon_days: Option<u16>,
    #[serde(default)]
    pub target_horizon_unit: HorizonUnit,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub target_date: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub target_calendar_version: String,
    #[schemars(length(min = 1, max = 280))]
    pub summary: String,
    #[serde(default)]
    #[schemars(length(max = 6000))]
    #[ts(optional = nullable)]
    pub analysis: String,
    #[serde(default)]
    #[schemars(length(max = 600))]
    #[ts(optional = nullable)]
    pub invalidation: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub review_date: String,
    #[serde(default)]
    #[schemars(length(max = 80))]
    #[ts(optional = nullable)]
    pub review_note: String,
    #[serde(default)]
    pub claims: Vec<ResearchClaim>,
    #[serde(default)]
    #[schemars(length(max = 12))]
    pub method_links: Vec<MethodLinkInput>,
    #[serde(default)]
    #[schemars(length(max = 800))]
    #[ts(optional = nullable)]
    pub quote: String,
}

impl JournalProposal {
    pub fn validate(&mut self, default_date: &str, store: Option<&Store>) -> Result<()> {
        if self.session_date.trim().is_empty() {
            self.session_date = if default_date.trim().is_empty() {
                us_eastern_today()
            } else {
                default_date.trim().to_owned()
            };
        }
        validate_entry_fields!(self, quote)?;
        if self.method_links.len() > 12 {
            return Err("error.journalTooManyMethodLinks".into());
        }
        for ml in &mut self.method_links {
            ml.method_id = ml.method_id.trim().to_owned();
            ml.note = ml.note.trim().to_owned();
            check_text(&ml.method_id, 64, true, "methodId")?;
            check_text(&ml.note, 300, false, "methodLinkNote")?;
            if !matches!(
                ml.relation,
                LinkRelation::AppliesMethod
                    | LinkRelation::IgnoresMethod
                    | LinkRelation::Supports
                    | LinkRelation::Refutes
            ) {
                return Err("error.linkInvalidRelation".into());
            }
            if let Some(db) = store {
                if !db.method_exists(&ml.method_id, ml.method_revision)? {
                    return Err("error.methodChanged".into());
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct JournalDayProposal {
    #[serde(default)]
    pub session_date: String,
    #[serde(default)]
    #[schemars(length(max = 120))]
    pub headline: String,
    #[serde(default)]
    #[schemars(length(max = 600))]
    pub market_note: String,
    #[serde(default)]
    #[schemars(length(max = 12))]
    pub shared_events: Vec<SharedEvent>,
    #[serde(default)]
    #[schemars(length(max = 12))]
    pub macro_judgments: Vec<MacroJudgment>,
}

impl JournalDayProposal {
    pub fn validate(&mut self, default_date: &str) -> Result<()> {
        if self.session_date.trim().is_empty() {
            self.session_date = if default_date.trim().is_empty() {
                us_eastern_today()
            } else {
                default_date.trim().to_owned()
            };
        }
        self.session_date = check_date(&self.session_date, true, "sessionDate")?;
        self.headline = self.headline.trim().to_owned();
        self.market_note = self.market_note.trim().to_owned();
        check_text(&self.headline, 120, false, "dayHeadline")?;
        check_text(&self.market_note, 600, false, "dayMarketNote")?;
        if self.shared_events.len() > 12 {
            return Err("error.journalTooManySharedEvents".into());
        }
        let mut seen_urls = BTreeSet::new();
        for ev in &mut self.shared_events {
            ev.id = ev.id.trim().to_owned();
            if ev.id.is_empty() {
                ev.id = Uuid::new_v4().to_string();
            }
            ev.category = ev.category.trim().to_owned();
            ev.title = ev.title.trim().to_owned();
            ev.date = check_date(&ev.date, false, "sharedEventDate")?;
            ev.published_date = check_date(&ev.published_date, false, "publishedDate")?;
            ev.impact = ev.impact.trim().to_owned();
            ev.source_url = check_optional_https_url(&ev.source_url, "sourceUrl")?;
            check_text(&ev.category, 20, true, "eventCategory")?;
            check_text(&ev.title, 100, true, "eventTitle")?;
            check_text(&ev.impact, 300, false, "eventImpact")?;
            if !ev.source_url.is_empty() && !seen_urls.insert(ev.source_url.clone()) {
                return Err("error.claimDuplicateSourceUrl".into());
            }
        }
        if self.macro_judgments.len() > 12 {
            return Err("error.journalTooManyMacroJudgments".into());
        }
        for item in &mut self.macro_judgments {
            item.title = item.title.trim().to_owned();
            item.rationale = item.rationale.trim().to_owned();
            check_text(&item.title, 120, true, "judgmentTitle")?;
            check_text(&item.rationale, 800, true, "judgmentRationale")?;
        }
        if self.headline.is_empty()
            && self.market_note.is_empty()
            && self.shared_events.is_empty()
            && self.macro_judgments.is_empty()
        {
            return Err("error.journalDayEmptyProposal".into());
        }
        Ok(())
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReadJournalArgs {
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    session_date: Option<String>,
    #[serde(default)]
    #[schemars(range(min = 1, max = 60))]
    limit: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct JournalContext {
    #[serde(default)]
    pub focus: Option<JournalFocus>,
    #[serde(skip)]
    entries: Vec<JournalEntry>,
    #[serde(skip)]
    days: Vec<JournalDay>,
    #[serde(skip)]
    tickers: Vec<JournalTicker>,
}

impl JournalContext {
    pub fn prepare(&mut self, store: &Store) -> Result<()> {
        let bundle = store.journal_bundle()?;
        self.entries = bundle.entries;
        self.days = bundle.days;
        self.tickers = bundle.tickers;
        Ok(())
    }

    pub fn input(&self) -> Value {
        let Some(ref focus) = self.focus else {
            return Value::Null;
        };
        let focused_entry = focus
            .entry_id
            .as_deref()
            .and_then(|id| self.entries.iter().find(|e| e.id == id))
            .map(entry_view);
        let focused_day = focus
            .session_date
            .as_deref()
            .and_then(|d| self.days.iter().find(|day| day.session_date == d))
            .cloned();
        json!({
            "view": focus.view,
            "symbol": focus.symbol,
            "sessionDate": focus.session_date,
            "entry": focused_entry,
            "day": focused_day,
        })
    }

    pub fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec::agent::<ReadJournalArgs>(
                "read_journal",
                "读取用户在 Traday 投资日记中的标的判断记录、独立研究方向、三档目标价与可组合预测断言（claims）、失效条件、复核日期、标的 PE/Fwd PE 与交易日分层分析。可按 symbol 或 sessionDate 筛选，支持复盘、对比历史判断或红队反驳。",
            ),
            ToolSpec::agent::<JournalProposal>(
                "propose_journal_entry",
                "当用户要求记录或更新某只标的的投资日记时调用。除立场（stance）、三档目标价、目标期限（支持 calendar_days 或 us_trading_days 美股交易日历）外，支持提交独立研究方向 direction（bullish/bearish/neutral/no_consensus；no_consensus 必须省略 conviction）、可组合 claims（distribution 情景分布含概率合计100%、condition 条件限价/失效、argument 多空论证含 pricedIn）及 methodLinks（记录引用的研究方法 id/revision）。仅供用户确认，不会直接写入数据库。",
            ),
            ToolSpec::agent::<JournalDayProposal>(
                "propose_journal_day",
                "当用户要求记录或更新某交易日的宏观研判（macroJudgments）与跨公司共享事件（sharedEvents，支持区分公开日 publishedDate 与发生日 date）时调用。仅供用户确认，不会直接写入数据库。",
            ),
        ]
    }

    pub fn read(&self, args: Value) -> Result<Value> {
        let query: ReadJournalArgs = parse_validated(args)?;
        let sym_filter = query
            .symbol
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_uppercase());
        let date_filter = query
            .session_date
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let cap = query.limit.unwrap_or(24).clamp(1, 60);

        let mut matched_entries = Vec::new();
        let mut bytes = 0usize;
        for entry in &self.entries {
            if let Some(ref sym) = sym_filter {
                if &entry.symbol != sym {
                    continue;
                }
            }
            if let Some(ref d) = date_filter {
                if &entry.session_date != d {
                    continue;
                }
            }
            let view = entry_view(entry);
            bytes += view.to_string().len();
            if !matched_entries.is_empty() && bytes > 44_000 {
                break;
            }
            matched_entries.push(view);
            if matched_entries.len() >= cap {
                break;
            }
        }

        let matched_tickers: Vec<&JournalTicker> = self
            .tickers
            .iter()
            .filter(|t| sym_filter.as_ref().is_none_or(|s| &t.symbol == s))
            .take(30)
            .collect();

        let matched_days: Vec<&JournalDay> = self
            .days
            .iter()
            .filter(|d| {
                date_filter
                    .as_ref()
                    .is_none_or(|date| &d.session_date == date)
            })
            .take(10)
            .collect();

        Ok(json!({
            "entries": matched_entries,
            "tickers": matched_tickers,
            "days": matched_days,
            "totalEntries": self.entries.len(),
        }))
    }

    pub fn proposal(
        &self,
        args: Value,
        default_date: &str,
        store: Option<&Store>,
    ) -> Result<JournalProposal> {
        let mut draft: JournalProposal = parse_validated(args)?;
        draft.validate(default_date, store)?;
        Ok(draft)
    }

    pub fn day_proposal(&self, args: Value, default_date: &str) -> Result<JournalDayProposal> {
        let mut draft: JournalDayProposal = parse_validated(args)?;
        draft.validate(default_date)?;
        Ok(draft)
    }
}

fn entry_view(e: &JournalEntry) -> Value {
    json!({
        "id": e.id,
        "revision": e.revision,
        "symbol": e.symbol,
        "companyName": e.company_name,
        "sessionDate": e.session_date,
        "stance": e.stance,
        "previousStance": e.previous_stance,
        "direction": e.direction,
        "conviction": e.conviction,
        "anchorPrice": e.anchor_price,
        "anchorChangePct": e.anchor_change_pct,
        "targetBear": e.target_bear,
        "targetBase": e.target_base,
        "targetBull": e.target_bull,
        "targetHorizonDays": e.target_horizon_days,
        "targetHorizonUnit": e.target_horizon_unit,
        "targetDate": e.target_date,
        "targetCalendarVersion": e.target_calendar_version,
        "comparabilityKey": primary_comparability_key(e),
        "summary": e.summary,
        "analysis": e.analysis,
        "invalidation": e.invalidation,
        "reviewDate": e.review_date,
        "reviewNote": e.review_note,
        "catalysts": e.catalysts,
        "claims": e.claims,
        "tags": e.tags,
        "reviewVerdict": e.review_verdict,
        "updatedAt": e.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;
    use std::path::Path;

    fn sample_entry(symbol: &str, session_date: &str, stance: Stance) -> JournalEntry {
        JournalEntry {
            id: Uuid::new_v4().to_string(),
            revision: 0,
            symbol: symbol.into(),
            company_name: "Micron Technology, Inc.".into(),
            session_date: session_date.into(),
            stance,
            previous_stance: None,
            direction: None,
            conviction: Some(Conviction::High),
            anchor_price: Some(96.20),
            anchor_change_pct: Some(-11.3),
            target_bear: Some(84.0),
            target_base: Some(102.0),
            target_bull: Some(118.0),
            target_horizon_days: Some(90),
            target_horizon_unit: HorizonUnit::CalendarDays,
            target_date: String::new(),
            target_calendar_version: String::new(),
            summary: "消费级 NAND 拖累毛利指引，放弃左侧抄底。".into(),
            analysis: "等待 1 月中旬合约价确认底部。".into(),
            invalidation: "毛利指引回升至 >= 38%".into(),
            review_date: "2027-01-15".into(),
            review_note: "01-15 合约价".into(),
            catalysts: vec![JournalCatalyst {
                title: "行业 DRAM/NAND 合约价更新".into(),
                date: "2027-01-15".into(),
                published_date: String::new(),
                kind: CatalystKind::Upcoming,
                note: "核心复核锚点".into(),
                source_url: String::new(),
            }],
            claims: vec![],
            tags: vec!["存储".into()],
            review_verdict: None,
            source_quote: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn append_only_revisions_infer_previous_stance_and_prevent_duplicate_cell() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let first_session = db
            .save_journal_entry(sample_entry("mu", "2026-12-18", Stance::Watching), false)
            .unwrap()
            .unwrap();
        assert_eq!(first_session.symbol, "MU");
        assert_eq!(first_session.revision, 1);
        assert_eq!(first_session.previous_stance, None);

        let second_session = db
            .save_journal_entry(sample_entry("MU", "2026-12-23", Stance::Abandoned), false)
            .unwrap()
            .unwrap();
        assert_eq!(second_session.previous_stance, Some(Stance::Watching));

        // Duplicate entry on same (symbol, session_date) with new ID is rejected.
        assert!(db
            .save_journal_entry(sample_entry("MU", "2026-12-23", Stance::Holding), false)
            .is_err());

        // Updating existing ID appends revision 2 and rejects stale revision 1.
        let mut revised = second_session.clone();
        revised.review_verdict = Some(ReviewVerdict::Keep);
        let rev2 = db.save_journal_entry(revised, false).unwrap().unwrap();
        assert_eq!(rev2.revision, 2);
        assert!(db.save_journal_entry(second_session, false).is_err());
        assert_eq!(db.journal_entry_history(&rev2.id).unwrap().len(), 2);

        // Auto-created ticker is present.
        let bundle = db.journal_bundle().unwrap();
        assert_eq!(bundle.tickers.len(), 1);
        assert_eq!(bundle.tickers[0].symbol, "MU");
    }

    #[test]
    fn enforces_ordered_three_tier_targets_and_ai_tools() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let mut bad = sample_entry("NVDA", "2026-12-23", Stance::Holding);
        bad.target_bear = Some(160.0);
        bad.target_base = Some(148.0);
        assert!(db.save_journal_entry(bad, false).is_err());

        let saved = db
            .save_journal_entry(sample_entry("MU", "2026-12-23", Stance::Abandoned), false)
            .unwrap()
            .unwrap();
        let mut ctx = JournalContext {
            focus: Some(JournalFocus {
                view: "detail".into(),
                symbol: Some("MU".into()),
                session_date: Some("2026-12-23".into()),
                entry_id: Some(saved.id.clone()),
            }),
            ..Default::default()
        };
        ctx.prepare(&db).unwrap();
        assert_eq!(ctx.input()["entry"]["symbol"], "MU");
        let read = ctx.read(json!({"symbol": "MU"})).unwrap();
        assert_eq!(read["entries"].as_array().unwrap().len(), 1);
        let draft = ctx
            .proposal(
                json!({
                    "symbol": "mu",
                    "stance": "abandoned",
                    "targetBear": 84,
                    "targetBase": 102,
                    "targetBull": 118,
                    "summary": "暂不抄底",
                    "reviewDate": "2027-01-15"
                }),
                "2026-12-23",
                Some(&db),
            )
            .unwrap();
        assert_eq!(draft.symbol, "MU");
        assert_eq!(draft.session_date, "2026-12-23");
    }

    #[test]
    fn target_horizon_derives_date_and_computes_realizations() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let wh = Warehouse::temporary();
        let mut entry = sample_entry("NVDA", "2026-01-10", Stance::Holding);
        entry.anchor_price = Some(100.0);
        entry.target_bear = Some(85.0);
        entry.target_base = Some(120.0);
        entry.target_bull = Some(150.0);
        entry.target_horizon_days = Some(30);
        entry.target_date.clear();
        let saved = db.save_journal_entry(entry, false).unwrap().unwrap();
        assert_eq!(saved.target_date, "2026-02-09");

        // Reject target_date earlier than session_date.
        let mut invalid = sample_entry("AMD", "2026-03-10", Stance::Watching);
        invalid.target_date = "2026-03-01".into();
        assert!(db.save_journal_entry(invalid, false).is_err());

        // Before maturity -> Pending.
        let pending = compute_realizations(std::slice::from_ref(&saved), &wh, "2026-02-01");
        assert_eq!(pending[&saved.id].status, RealizationStatus::Pending);
        assert_eq!(pending[&saved.id].days_remaining, Some(8));

        // After maturity without price bar -> MissingPrice.
        let missing = compute_realizations(std::slice::from_ref(&saved), &wh, "2026-02-20");
        assert_eq!(missing[&saved.id].status, RealizationStatus::MissingPrice);

        // An unrelated price bar months after target_date must remain MissingPrice.
        wh.with(|conn| {
            conn.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source) VALUES('NVDA','2026-04-15',190.0,'2026-04-15T21:00:00Z','yahoo')",
                [],
            )
        })
        .unwrap();
        let far_later = compute_realizations(std::slice::from_ref(&saved), &wh, "2026-04-20");
        assert_eq!(far_later[&saved.id].status, RealizationStatus::MissingPrice);

        // Insert price bar on 2026-02-10 (+1 day next trading session) -> Matured, nearest Base.
        wh.with(|conn| {
            conn.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source) VALUES('NVDA','2026-02-10',124.0,'2026-02-10T21:00:00Z','yahoo')",
                [],
            )
        })
        .unwrap();
        let matured = compute_realizations(std::slice::from_ref(&saved), &wh, "2026-02-20");
        let real = &matured[&saved.id];
        assert_eq!(real.status, RealizationStatus::Matured);
        assert_eq!(real.realized_date.as_deref(), Some("2026-02-10"));
        assert_eq!(real.realized_price, Some(124.0));
        assert_eq!(real.realized_return_pct, Some(24.0));
        assert_eq!(real.nearest_tier, Some(RealizationTier::Base));
    }

    #[tokio::test]
    async fn journal_dashboard_source_joins_holdings_and_realizations() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let wh = Warehouse::temporary();
        let dir = wh.test_directory().to_owned();
        let mut entry = sample_entry("NVDA", "2026-01-10", Stance::Holding);
        entry.anchor_price = Some(100.0);
        entry.target_bear = Some(85.0);
        entry.target_base = Some(120.0);
        entry.target_bull = Some(150.0);
        entry.target_horizon_days = Some(30);
        db.save_journal_entry(entry, false).unwrap();

        wh.with(|conn| {
            conn.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source) VALUES('NVDA','2026-02-10',126.0,'2026-02-10T21:00:00Z','yahoo')",
                [],
            )
        })
        .unwrap();
        crate::portfolio::sync_batch(
            &wh,
            json!({
                "broker": "ibkr",
                "accountId": "U1",
                "baseCurrency": "USD",
                "asOf": "2026-02-10",
                "netLiquidation": 100000.0,
                "positions": [{
                    "symbol": "NVDA",
                    "assetClass": "equity",
                    "market": "US",
                    "currency": "USD",
                    "quantity": 100.0,
                    "avgCost": 100.0,
                    "marketPrice": 126.0,
                    "marketValue": 12600.0
                }]
            }),
            "codex",
        )
        .unwrap();

        let sources = crate::sources::Sources::with_warehouse(
            true,
            crate::sources::Config::default(),
            wh,
            &dir,
        )
        .unwrap()
        .with_store(db);

        let res = sources
            .run(
                crate::tools::Caller::Dashboard,
                "journal_entries",
                json!({"connection": "journal", "onlyLatest": true}),
                "",
                0,
            )
            .await
            .unwrap();
        let rows = res["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["symbol"], "NVDA");
        assert_eq!(rows[0]["holding_weight_pct"], 12.6);
        assert_eq!(rows[0]["holding_pnl_pct"], 26.0);
        assert_eq!(rows[0]["realization_status"], "matured");
        assert_eq!(rows[0]["nearest_tier"], "base");

        // Alias symbol saved in journal (`BRK.B`) must match canonical `BRK-B` bars for realization & live price.
        let mut alias_entry = sample_entry("BRK.B", "2026-01-10", Stance::Watching);
        alias_entry.anchor_price = Some(400.0);
        alias_entry.target_bear = Some(360.0);
        alias_entry.target_base = Some(440.0);
        alias_entry.target_bull = Some(480.0);
        alias_entry.target_horizon_days = Some(30);
        sources
            .store
            .as_ref()
            .unwrap()
            .save_journal_entry(alias_entry, false)
            .unwrap();
        sources
            .warehouse
            .with(|conn| {
                conn.execute(
                    "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source) VALUES('BRK-B','2026-02-10',445.0,'2026-02-10T21:00:00Z','yahoo')",
                    [],
                )
            })
            .unwrap();
        let alias_res = sources
            .run(
                crate::tools::Caller::Dashboard,
                "journal_entries",
                json!({"connection": "journal", "symbol": "BRK-B", "onlyLatest": true}),
                "",
                0,
            )
            .await
            .unwrap();
        let alias_rows = alias_res["rows"].as_array().unwrap();
        assert_eq!(alias_rows.len(), 1);
        assert_eq!(alias_rows[0]["live_price"], 445.0);
        assert_eq!(alias_rows[0]["price_source"], "stock_daily");
        assert_eq!(alias_rows[0]["realization_status"], "matured");
        assert_eq!(alias_rows[0]["realized_price"], 445.0);
        assert_eq!(alias_rows[0]["nearest_tier"], "base");

        // Symbol without stock_daily bar must NOT silently fall back to anchor_price!
        let missing_entry = sample_entry("PLTR", "2026-01-10", Stance::Watching);
        sources
            .store
            .as_ref()
            .unwrap()
            .save_journal_entry(missing_entry, false)
            .unwrap();
        let miss_res = sources
            .run(
                crate::tools::Caller::Dashboard,
                "journal_entries",
                json!({"connection": "journal", "symbol": "PLTR", "onlyLatest": true}),
                "",
                0,
            )
            .await
            .unwrap();
        let miss_row = &miss_res["rows"][0];
        assert!(miss_row["live_price"].is_null());
        assert_eq!(miss_row["price_source"], "missing");
        assert!(miss_row["base_upside_pct"].is_null());
    }

    #[test]
    fn enforces_composable_claim_invariants_no_consensus_and_versioned_days() {
        let db = store::open(Path::new(":memory:")).unwrap();

        // 1. NO_CONSENSUS with conviction must fail
        let mut nc = sample_entry("NVDA", "2026-06-01", Stance::Watching);
        nc.direction = Some(ResearchDirection::NoConsensus);
        nc.conviction = Some(Conviction::High);
        assert!(db.save_journal_entry(nc.clone(), false).is_err());
        nc.conviction = None;
        assert!(db.save_journal_entry(nc, false).is_ok());

        // 2. DistributionClaim probability sum must equal 100% and values strictly ascending
        let mut bad_prob = sample_entry("AAPL", "2026-06-01", Stance::Focused);
        bad_prob.claims = vec![ResearchClaim::Distribution {
            id: "d1".into(),
            metric: "price".into(),
            role: "tactical_path".into(),
            horizon_days: Some(5),
            horizon_unit: HorizonUnit::UsTradingDays,
            target_date: String::new(),
            calendar_version: String::new(),
            outcomes: vec![
                ScenarioOutcome {
                    label: "Bear".into(),
                    value: 190.0,
                    probability_pct: Some(30.0),
                    assumptions: vec!["margin dip".into()],
                },
                ScenarioOutcome {
                    label: "Bull".into(),
                    value: 220.0,
                    probability_pct: Some(50.0),
                    assumptions: vec!["beat".into()],
                },
            ],
            comparability_key: String::new(),
        }];
        assert!(db.save_journal_entry(bad_prob, false).is_err());

        // 3. EntryLimit above anchor price must fail (use breakout_trigger instead)
        let mut bad_limit = sample_entry("MSFT", "2026-06-01", Stance::Watching);
        bad_limit.anchor_price = Some(400.0);
        bad_limit.claims = vec![ResearchClaim::Condition {
            id: "lim1".into(),
            role: ConditionRole::EntryLimit,
            statement: "Buy on dip".into(),
            metric: Some("price".into()),
            op: Some(PredicateOp::Lte),
            threshold: Some(420.0),
            valid_until: "2026-07-01".into(),
            fill_probability_pct: Some(60.0),
            status: ConditionStatus::Pending,
        }];
        assert!(db.save_journal_entry(bad_limit, false).is_err());

        // 4. Valid DistributionClaim with NYSE trading days derives exact target_date & comparability_key
        let mut good = sample_entry("AMD", "2026-07-02", Stance::Focused);
        good.direction = Some(ResearchDirection::Bullish);
        good.claims = vec![
            ResearchClaim::Distribution {
                id: "path5d".into(),
                metric: "price".into(),
                role: "tactical_path".into(),
                horizon_days: Some(1),
                horizon_unit: HorizonUnit::UsTradingDays,
                target_date: String::new(),
                calendar_version: String::new(),
                outcomes: vec![
                    ScenarioOutcome {
                        label: "Bear".into(),
                        value: 140.0,
                        probability_pct: Some(35.0),
                        assumptions: vec!["yield spike".into()],
                    },
                    ScenarioOutcome {
                        label: "Bull".into(),
                        value: 165.0,
                        probability_pct: Some(65.0),
                        assumptions: vec!["MI350 ramp".into()],
                    },
                ],
                comparability_key: String::new(),
            },
            ResearchClaim::Argument {
                id: "bear1".into(),
                side: ArgumentSide::Bear,
                author: ClaimAuthor::Agent,
                priced_in: Some(PricedInStatus::Partial),
                statement: "Server CPU share growth slowing".into(),
                source_url: "https://example.com/report".into(),
            },
        ];
        let saved_good = db.save_journal_entry(good, false).unwrap().unwrap();
        if let ResearchClaim::Distribution {
            target_date,
            comparability_key,
            ..
        } = &saved_good.claims[0]
        {
            assert_eq!(target_date, "2026-07-06");
            assert_eq!(
                comparability_key,
                "price:tactical_path:us_trading_days:1:bear,bull"
            );
        } else {
            panic!("expected distribution claim");
        }

        // 5. Versioned journal_days appends revisions and blocks stale saves
        let day1 = db
            .save_journal_day(JournalDay {
                session_date: "2026-07-02".into(),
                revision: 0,
                headline: "Rates steady".into(),
                market_note: "Pre-holiday quiet".into(),
                shared_events: vec![SharedEvent {
                    id: String::new(),
                    category: "宏观".into(),
                    title: "NFP".into(),
                    date: "2026-07-02".into(),
                    published_date: "2026-07-02".into(),
                    impact: "Yields".into(),
                    source_url: "https://bls.gov/nfp".into(),
                }],
                macro_judgments: vec![],
                updated_at: String::new(),
            })
            .unwrap();
        assert_eq!(day1.revision, 1);
        let mut day2_in = day1.clone();
        day2_in.headline = "Updated".into();
        let day2 = db.save_journal_day(day2_in).unwrap();
        assert_eq!(day2.revision, 2);
        // Stale revision 1 rejected
        assert!(db.save_journal_day(day1).is_err());
        assert_eq!(db.journal_day_history("2026-07-02").unwrap().len(), 2);
    }
}
