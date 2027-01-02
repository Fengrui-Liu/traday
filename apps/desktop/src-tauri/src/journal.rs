mod claims;

use claims::{
    evaluate_claim_realizations, evaluate_condition_claims, observed_civil_date,
    resolve_target_horizon, validate_claims, PriceBarSample,
};
pub use claims::{
    primary_comparability_key, ArgumentSide, ClaimRealization, ConditionEvalStatus,
    ConditionEvaluation, ConditionRole, Conviction, ResearchClaim, ResearchDirection,
};
#[cfg(test)]
pub use claims::{ClaimAuthor, ConditionStatus, PredicateOp, PricedInStatus, ScenarioOutcome};

use crate::{
    calendar::{us_eastern_date_at, us_eastern_today, HorizonUnit},
    links::{EntityLink, LinkRelation},
    store::Store,
    tools::{i18n_err, journal::ReadJournalArgs, parse_validated, ToolSpec},
    warehouse::Warehouse,
};
use chrono::{DateTime, Days, NaiveDate, Utc};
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
    pub anchor_observed_at: String,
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
    #[serde(default)]
    pub condition_evaluations: Vec<ConditionEvaluation>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum HistoricalHoldingStatus {
    Held,
    Cleared,
    NotHeld,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum HistoricalHoldingCoverage {
    Full,
    Partial,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct HistoricalHolding {
    pub status: HistoricalHoldingStatus,
    pub as_of: String,
    #[serde(default)]
    pub earliest_as_of: String,
    pub coverage: HistoricalHoldingCoverage,
    pub covered_accounts: usize,
    pub total_accounts: usize,
    pub broker: String,
    pub quantity: Option<f64>,
    pub weight_pct: Option<f64>,
    pub unrealized_pnl_pct: Option<f64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum StalenessReason {
    MethodUpdated,
    NewFiling,
    PriceMove,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct EntryStaleness {
    pub entry_id: String,
    pub symbol: String,
    pub reasons: Vec<StalenessReason>,
    pub price_move_pct: Option<f64>,
    pub latest_filing_date: Option<String>,
    pub latest_method_updated_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct JournalBundle {
    #[serde(default)]
    pub as_of_date: String,
    pub entries: Vec<JournalEntry>,
    pub days: Vec<JournalDay>,
    pub tickers: Vec<JournalTicker>,
    #[serde(default)]
    pub holdings: Vec<JournalHolding>,
    #[serde(default)]
    pub historical_holdings: BTreeMap<String, HistoricalHolding>,
    #[serde(default)]
    pub ever_held_symbols: Vec<String>,
    #[serde(default)]
    pub realizations: BTreeMap<String, JournalRealization>,
    #[serde(default)]
    pub comparability_keys: BTreeMap<String, String>,
    #[serde(default)]
    pub stale_entries: BTreeMap<String, EntryStaleness>,
    #[serde(default)]
    pub stale_unchecked_symbols: Vec<String>,
    #[serde(default)]
    pub review_due_ids: Vec<String>,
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

struct EntryCoreFields<'a> {
    symbol: &'a mut String,
    company_name: &'a mut String,
    session_date: &'a mut String,
    direction: Option<ResearchDirection>,
    conviction: Option<Conviction>,
    anchor_price: &'a mut Option<f64>,
    anchor_observed_at: &'a mut String,
    anchor_change_pct: &'a mut Option<f64>,
    target_bear: &'a mut Option<f64>,
    target_base: &'a mut Option<f64>,
    target_bull: &'a mut Option<f64>,
    target_horizon_days: &'a mut Option<u16>,
    target_horizon_unit: HorizonUnit,
    target_date: &'a mut String,
    target_calendar_version: &'a mut String,
    summary: &'a mut String,
    analysis: &'a mut String,
    invalidation: &'a mut String,
    review_date: &'a mut String,
    review_note: &'a mut String,
    quote: &'a mut String,
    claims: &'a mut [ResearchClaim],
}

fn validate_entry_core(f: EntryCoreFields<'_>) -> Result<()> {
    *f.symbol = normalize_symbol(f.symbol)?;
    *f.session_date = check_date(f.session_date, true, "sessionDate")?;
    *f.review_date = check_date(f.review_date, false, "reviewDate")?;
    if f.direction == Some(ResearchDirection::NoConsensus) && f.conviction.is_some() {
        return Err("error.journalNoConsensusConviction".into());
    }
    let (horizon_days, target_date, calendar_version) = resolve_target_horizon(
        f.session_date,
        *f.target_horizon_days,
        f.target_horizon_unit,
        f.target_date,
    )?;
    *f.target_horizon_days = horizon_days;
    *f.target_date = target_date;
    *f.target_calendar_version = calendar_version;
    for (field, limit, required, key) in [
        (f.company_name, 80, false, "companyName"),
        (f.anchor_observed_at, 40, false, "anchorObservedAt"),
        (f.summary, 280, true, "summary"),
        (f.analysis, 6000, false, "analysis"),
        (f.invalidation, 600, false, "invalidation"),
        (f.review_note, 80, false, "reviewNote"),
        (f.quote, 800, false, "sourceQuote"),
    ] {
        *field = field.trim().to_owned();
        check_text(field, limit, required, key)?;
    }
    *f.anchor_price = check_positive(*f.anchor_price, "anchorPrice")?;
    *f.anchor_change_pct = check_finite(*f.anchor_change_pct, -100.0, 1000.0, "changePct")?;
    *f.target_bear = check_positive(*f.target_bear, "targetBear")?;
    *f.target_base = check_positive(*f.target_base, "targetBase")?;
    *f.target_bull = check_positive(*f.target_bull, "targetBull")?;
    check_targets(*f.target_bear, *f.target_base, *f.target_bull)?;
    validate_claims(f.claims, f.session_date, f.target_date, *f.anchor_price)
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

fn format_catalyst_summary(entry: &JournalEntry) -> String {
    entry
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
        .unwrap_or_default()
}

fn is_completed_verdict(verdict: Option<ReviewVerdict>) -> bool {
    matches!(
        verdict,
        Some(ReviewVerdict::Keep | ReviewVerdict::Revise | ReviewVerdict::Reopen)
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyReviewProbe {
    review_date: String,
    #[serde(default)]
    review_verdict: Option<ReviewVerdict>,
    #[serde(default)]
    updated_at: String,
}

fn us_eastern_date_from_rfc3339(ts: &str) -> Option<NaiveDate> {
    let dt = DateTime::parse_from_rfc3339(ts.trim()).ok()?;
    Some(us_eastern_date_at(dt.with_timezone(&Utc)))
}

fn needs_legacy_review_history(entry: &JournalEntry, today: &str) -> bool {
    let review_str = entry.review_date.trim();
    entry.revision > 1
        && is_completed_verdict(entry.review_verdict)
        && !review_str.is_empty()
        && review_str <= today
}

/// Checks whether a completed entry's expired `review_date` was unambiguously carried over
/// unchanged from before the latest completion transition (`Keep`/`Revise`/`Reopen`) AND was
/// already due on or before the US Eastern date of that immutable transition revision.
/// Walks `revision DESC` and short-circuits on date change, incompatible JSON, or transition;
/// missing/earlier transition dates conservatively preserve the reminder.
fn is_legacy_consumed_review_date(
    stmt: &mut rusqlite::Statement<'_>,
    entry: &JournalEntry,
    today: &str,
) -> Result<bool> {
    let cur_date = entry.review_date.trim();
    if !needs_legacy_review_history(entry, today) {
        return Ok(false);
    }
    let Ok(review_date) = NaiveDate::parse_from_str(cur_date, "%Y-%m-%d") else {
        return Ok(false);
    };
    let mut transition_updated_at = entry.updated_at.clone();
    let mut rows = stmt.query(params![&entry.id, entry.revision]).map_err(db)?;
    while let Some(row) = rows.next().map_err(db)? {
        let doc: String = row.get(0).map_err(db)?;
        let Ok(prev) = serde_json::from_str::<LegacyReviewProbe>(&doc) else {
            return Ok(false);
        };
        if prev.review_date.trim() != cur_date {
            return Ok(false);
        }
        if is_completed_verdict(prev.review_verdict) {
            transition_updated_at = prev.updated_at;
            continue;
        }
        let Some(transition_date) = us_eastern_date_from_rfc3339(&transition_updated_at) else {
            return Ok(false);
        };
        return Ok(transition_date >= review_date);
    }
    Ok(false)
}

/// Single authoritative review-due rule shared by Journal Matrix, Detail View, Assistant,
/// and `journal_entries(onlyDue=true)` using US Eastern market date (`today`, `YYYY-MM-DD`).
///
/// - Unreviewed (`None`): due when `review_date` is within 30 days (including overdue), OR when
///   `target_date <= today`.
/// - Deferred (`Defer`): if `review_date` is set, due ONLY on or after `review_date` (no early
///   30-day window); if `review_date` is empty (legacy dateless defer), remains due.
/// - Completed (`Keep` / `Revise` / `Reopen`): `target_date` no longer triggers review (objective
///   realizations remain independent); an explicitly set or far-future `review_date` triggers
///   under the 30-day window, while an unambiguously carried-over already-expired pre-verdict
///   `review_date` (`legacy_consumed == true`) does not revive.
pub fn is_entry_review_due(entry: &JournalEntry, legacy_consumed: bool, today: &str) -> bool {
    let today_parsed = NaiveDate::parse_from_str(today, "%Y-%m-%d").ok();
    let review_str = entry.review_date.trim();
    let review_parsed = NaiveDate::parse_from_str(review_str, "%Y-%m-%d").ok();
    let target_str = entry.target_date.trim();
    let target_due = !target_str.is_empty() && target_str <= today;

    match entry.review_verdict {
        None => {
            let review_due = today_parsed
                .zip(review_parsed)
                .is_some_and(|(t, r)| (r - t).num_days() <= 30);
            review_due || target_due
        }
        Some(ReviewVerdict::Defer) => {
            if review_str.is_empty() {
                true
            } else {
                review_str <= today
            }
        }
        Some(ReviewVerdict::Keep | ReviewVerdict::Revise | ReviewVerdict::Reopen) => {
            if review_str.is_empty() || legacy_consumed {
                return false;
            }
            today_parsed
                .zip(review_parsed)
                .is_some_and(|(t, r)| (r - t).num_days() <= 30)
        }
    }
}

fn merge_derived_tickers(
    stored: Vec<JournalTicker>,
    entries: &[JournalEntry],
) -> Vec<JournalTicker> {
    let mut latest_by_sym: BTreeMap<String, &JournalEntry> = BTreeMap::new();
    for entry in entries {
        let sym = crate::sources::Sources::canonical_symbol(&entry.symbol);
        let replace = match latest_by_sym.get(&sym) {
            None => true,
            Some(prev) => {
                entry.session_date > prev.session_date
                    || (entry.session_date == prev.session_date && entry.revision > prev.revision)
            }
        };
        if replace {
            latest_by_sym.insert(sym, entry);
        }
    }

    let mut merged: BTreeMap<String, JournalTicker> = BTreeMap::new();
    for mut ticker in stored {
        let sym = crate::sources::Sources::canonical_symbol(&ticker.symbol);
        ticker.symbol = sym.clone();
        if let Some(latest) = latest_by_sym.get(&sym) {
            if ticker.company_name.trim().is_empty() && !latest.company_name.trim().is_empty() {
                ticker.company_name = latest.company_name.clone();
            }
            ticker.next_catalyst = format_catalyst_summary(latest);
            if latest.updated_at > ticker.updated_at {
                ticker.updated_at = latest.updated_at.clone();
            }
        }
        merged.insert(sym, ticker);
    }

    for (sym, latest) in latest_by_sym {
        merged.entry(sym).or_insert_with(|| JournalTicker {
            symbol: latest.symbol.clone(),
            company_name: latest.company_name.clone(),
            pe: None,
            forward_pe: None,
            weight_pct: None,
            next_catalyst: format_catalyst_summary(latest),
            updated_at: latest.updated_at.clone(),
        });
    }

    merged.into_values().collect()
}

impl Store {
    pub fn journal_bundle(&self) -> Result<JournalBundle> {
        self.journal_bundle_as_of(&us_eastern_today())
    }

    pub fn journal_bundle_as_of(&self, today: &str) -> Result<JournalBundle> {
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
        let stored_tickers: Vec<JournalTicker> = ticker_stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(db)?
            .map(|r| decode_ticker(r.map_err(db)?))
            .collect::<Result<_>>()?;
        let tickers = merge_derived_tickers(stored_tickers, &entries);

        // Lazily walk revision DESC ONLY for rare completed entries carrying an expired
        // `review_date` across multiple revisions; corrupt/ambiguous past revisions never fail
        // the bundle and conservatively preserve the reminder.
        let has_legacy_candidates = entries
            .iter()
            .any(|e| needs_legacy_review_history(e, today));
        let mut hist_stmt = if has_legacy_candidates {
            Some(
                conn.prepare(
                    "SELECT document FROM journal_entry_versions
                     WHERE id=?1 AND revision<?2 ORDER BY revision DESC",
                )
                .map_err(db)?,
            )
        } else {
            None
        };
        let mut review_due_ids = Vec::new();
        for entry in &entries {
            let legacy_consumed = if let Some(stmt) = hist_stmt
                .as_mut()
                .filter(|_| needs_legacy_review_history(entry, today))
            {
                is_legacy_consumed_review_date(stmt, entry, today)?
            } else {
                false
            };
            if is_entry_review_due(entry, legacy_consumed, today) {
                review_due_ids.push(entry.id.clone());
            }
        }

        let links = crate::links::list_journal_links_with_conn(&conn)?;

        Ok(JournalBundle {
            as_of_date: today.to_owned(),
            entries,
            days,
            tickers,
            holdings: Vec::new(),
            historical_holdings: BTreeMap::new(),
            ever_held_symbols: Vec::new(),
            realizations: BTreeMap::new(),
            comparability_keys: BTreeMap::new(),
            stale_entries: BTreeMap::new(),
            stale_unchecked_symbols: Vec::new(),
            review_due_ids,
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
            if crate::links::has_links_for_conn(
                &tx,
                crate::links::EntityKind::JournalEntry,
                &item.id,
            )? {
                return Err("error.journalDeleteBlockedByLinks".into());
            }
            tx.execute("DELETE FROM journal_entry_versions WHERE id=?1", [&item.id])
                .map_err(db)?;
            tx.commit().map_err(db)?;
            return Ok(None);
        }

        validate_entry_core(EntryCoreFields {
            symbol: &mut item.symbol,
            company_name: &mut item.company_name,
            session_date: &mut item.session_date,
            direction: item.direction,
            conviction: item.conviction,
            anchor_price: &mut item.anchor_price,
            anchor_observed_at: &mut item.anchor_observed_at,
            anchor_change_pct: &mut item.anchor_change_pct,
            target_bear: &mut item.target_bear,
            target_base: &mut item.target_base,
            target_bull: &mut item.target_bull,
            target_horizon_days: &mut item.target_horizon_days,
            target_horizon_unit: item.target_horizon_unit,
            target_date: &mut item.target_date,
            target_calendar_version: &mut item.target_calendar_version,
            summary: &mut item.summary,
            analysis: &mut item.analysis,
            invalidation: &mut item.invalidation,
            review_date: &mut item.review_date,
            review_note: &mut item.review_note,
            quote: &mut item.source_quote,
            claims: &mut item.claims,
        })?;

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

    #[cfg(test)]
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
#[derive(Clone, Debug)]
pub struct JournalEnrichScope {
    pub allow_portfolio: bool,
    pub allow_sec: bool,
    pub allow_financials: bool,
    /// Enabled `stock_daily.source` values (`yahoo` / `stooq`). `None` allows all cached sources (local UI).
    pub allowed_price_sources: Option<Vec<&'static str>>,
}

impl JournalEnrichScope {
    pub fn unrestricted() -> Self {
        Self {
            allow_portfolio: true,
            allow_sec: true,
            allow_financials: true,
            allowed_price_sources: None,
        }
    }

    fn price_source_flags(&self) -> (i64, i64) {
        match self.allowed_price_sources.as_deref() {
            None => (1, 1),
            Some(list) => (
                i64::from(list.contains(&"yahoo")),
                i64::from(list.contains(&"stooq")),
            ),
        }
    }
}

#[cfg(test)]
pub fn compute_realizations(
    entries: &[JournalEntry],
    warehouse: &Warehouse,
    today: &str,
) -> BTreeMap<String, JournalRealization> {
    compute_realizations_with_scope(entries, warehouse, today, 1, 1)
}

fn compute_realizations_with_scope(
    entries: &[JournalEntry],
    warehouse: &Warehouse,
    today: &str,
    allow_yahoo: i64,
    allow_stooq: i64,
) -> BTreeMap<String, JournalRealization> {
    let today_date = NaiveDate::parse_from_str(today, "%Y-%m-%d").ok();
    let mut out = BTreeMap::new();
    const MAX_REALIZATION_LAG_DAYS: u64 = 7;

    let lookup = |sym: &str, target_date: &str, max_date: &str| -> Option<(String, f64)> {
        if allow_yahoo == 0 && allow_stooq == 0 {
            return None;
        }
        warehouse
            .with(|db| {
                db.query_row(
                    "SELECT trade_date, close FROM stock_daily
                     WHERE symbol=?1 AND trade_date>=?2 AND trade_date<=?3
                       AND ((?4 = 1 AND source = 'yahoo') OR (?5 = 1 AND source = 'stooq'))
                     ORDER BY trade_date ASC LIMIT 1",
                    params![sym, target_date, max_date, allow_yahoo, allow_stooq],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)),
                )
                .optional()
            })
            .ok()
            .flatten()
    };

    let load_bars = |sym: &str, start_date: &str, end_date: &str| -> Vec<PriceBarSample> {
        if allow_yahoo == 0 && allow_stooq == 0 {
            return Vec::new();
        }
        warehouse
            .with(|db| {
                let mut stmt = db.prepare(
                    "SELECT trade_date, high, low, close FROM stock_daily
                     WHERE symbol=?1 AND trade_date>=?2 AND trade_date<=?3
                       AND ((?4 = 1 AND source = 'yahoo') OR (?5 = 1 AND source = 'stooq'))
                     ORDER BY trade_date ASC",
                )?;
                let rows = stmt
                    .query_map(
                        params![sym, start_date, end_date, allow_yahoo, allow_stooq],
                        |r| {
                            Ok(PriceBarSample {
                                trade_date: r.get(0)?,
                                high: r.get(1)?,
                                low: r.get(2)?,
                                close: r.get(3)?,
                            })
                        },
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .unwrap_or_default()
    };

    for entry in entries {
        let has_primary = !entry.target_date.trim().is_empty();
        let canonical = crate::sources::Sources::canonical_symbol(&entry.symbol);
        let claim_realizations = evaluate_claim_realizations(
            entry,
            &canonical,
            today,
            today_date,
            MAX_REALIZATION_LAG_DAYS,
            &lookup,
        );
        let condition_evaluations =
            evaluate_condition_claims(entry, &canonical, today, today_date, &load_bars);
        if !has_primary && claim_realizations.is_empty() && condition_evaluations.is_empty() {
            continue;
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
            condition_evaluations,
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

fn scope_matches_symbol_or_tag(scope: &str, symbol: &str, tags: &[String]) -> bool {
    let target_canon = crate::sources::Sources::canonical_symbol(symbol);
    let target_lower = symbol.trim().to_ascii_lowercase();
    let scope_lower = scope.to_ascii_lowercase();

    // Whole-token matching for tickers and ASCII tags prevents short symbols like "A"
    // or tags like "ai" from matching unrelated words such as "AAPL" or "retail".
    for token in scope
        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-' | '^' | '_'))
        .filter(|t| !t.is_empty())
    {
        if !target_canon.is_empty()
            && crate::sources::Sources::canonical_symbol(token) == target_canon
        {
            return true;
        }
        if !target_lower.is_empty() && token.to_ascii_lowercase() == target_lower {
            return true;
        }
    }

    let word_tokens: BTreeSet<String> = scope_lower
        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'))
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect();
    for tag in tags {
        if tag.is_ascii() {
            if word_tokens.contains(tag) {
                return true;
            }
        } else if scope_lower.contains(tag) {
            return true;
        }
    }
    false
}

/// Detects deterministic input staleness on each symbol's latest active entry:
/// - `MethodUpdated`: a pinned linked method, global Profile, enabled Research Protocol, or
///   applicable Rule (global or matching symbol/tags) was updated after `entry.updated_at`
/// - `NewFiling`: a newer SEC/financials filing landed after `entry.session_date`
/// - `PriceMove`: latest `stock_daily` close strictly after `max(session_date, anchor_observed_at)`
///   moved >= 10% vs `anchor_price`
///
/// Also returns `unchecked_symbols`: active symbols with an `anchor_price` that triggered no
/// staleness reason and had no cached `stock_daily` bar after their observation floor (or hit a DB
/// error), so the UI can distinguish "no fresh data" from "verified unchanged".
fn compute_staleness_with_scope(
    entries: &[JournalEntry],
    methods: &[crate::methods::Method],
    links: &[EntityLink],
    protocol_updated_at: Option<&str>,
    warehouse: &Warehouse,
    scope: &JournalEnrichScope,
) -> (BTreeMap<String, EntryStaleness>, Vec<String>) {
    const PRICE_MOVE_THRESHOLD_PCT: f64 = 10.0;

    let mut latest_by_sym: BTreeMap<String, &JournalEntry> = BTreeMap::new();
    for entry in entries {
        let canonical = crate::sources::Sources::canonical_symbol(&entry.symbol);
        if canonical.is_empty() {
            continue;
        }
        let replace = match latest_by_sym.get(&canonical) {
            None => true,
            Some(prev) => {
                entry.session_date > prev.session_date
                    || (entry.session_date == prev.session_date && entry.revision > prev.revision)
            }
        };
        if replace {
            latest_by_sym.insert(canonical, entry);
        }
    }

    let methods_by_id: BTreeMap<&str, &crate::methods::Method> =
        methods.iter().map(|m| (m.id.as_str(), m)).collect();
    let enabled_methods: Vec<&crate::methods::Method> =
        methods.iter().filter(|m| m.enabled).collect();
    let global_profile_updated: Option<&str> = enabled_methods
        .iter()
        .filter(|m| m.kind == crate::methods::Kind::Profile && !m.updated_at.trim().is_empty())
        .map(|m| m.updated_at.as_str())
        .max();
    let global_protocol_updated: Option<&str> =
        protocol_updated_at.map(str::trim).filter(|s| !s.is_empty());

    // Deduplicate append-only immutable links by (entry_id, method_id) using the highest pinned
    // method revision (> 0), so re-linking a newer revision clears staleness and unpinned
    // references (`rev <= 0`) do not falsely trigger version lag.
    let mut pinned_links_by_entry: BTreeMap<&str, BTreeMap<&str, i64>> = BTreeMap::new();
    for l in links {
        let pair = if l.from_kind == crate::links::EntityKind::JournalEntry
            && l.to_kind == crate::links::EntityKind::Method
        {
            Some((l.from_id.as_str(), l.to_id.as_str(), l.to_rev))
        } else if l.to_kind == crate::links::EntityKind::JournalEntry
            && l.from_kind == crate::links::EntityKind::Method
        {
            Some((l.to_id.as_str(), l.from_id.as_str(), l.from_rev))
        } else {
            None
        };
        if let Some((entry_id, method_id, method_rev)) = pair {
            if method_rev > 0 {
                pinned_links_by_entry
                    .entry(entry_id)
                    .or_default()
                    .entry(method_id)
                    .and_modify(|cur| *cur = (*cur).max(method_rev))
                    .or_insert(method_rev);
            }
        }
    }

    let method_update_for_entry = |entry: &JournalEntry| -> Option<String> {
        if entry.updated_at.trim().is_empty() {
            return None;
        }
        let mut latest_ts: Option<String> = None;
        let mut record_ts = |ts: &str, require_newer: bool| {
            if !ts.is_empty()
                && (!require_newer || ts > entry.updated_at.as_str())
                && latest_ts.as_deref().is_none_or(|cur| ts > cur)
            {
                latest_ts = Some(ts.to_owned());
            }
        };
        if let Some(ts) = global_profile_updated {
            record_ts(ts, true);
        }
        if let Some(ts) = global_protocol_updated {
            record_ts(ts, true);
        }
        // Check pinned methods explicitly linked to this journal entry:
        // a pinned revision strictly older than the enabled method's current revision
        // always flags staleness even if the journal entry text was later edited.
        if let Some(pinned) = pinned_links_by_entry.get(entry.id.as_str()) {
            for (method_id, linked_rev) in pinned {
                if let Some(m) = methods_by_id.get(method_id) {
                    if m.enabled && m.revision > *linked_rev {
                        let ts = if m.updated_at.trim().is_empty() {
                            format!("rev {}", m.revision)
                        } else {
                            m.updated_at.clone()
                        };
                        record_ts(&ts, false);
                    }
                }
            }
        }
        // Check enabled rules that apply globally (empty scope) or match this entry's
        // canonical symbol / tags using whole-token matching for ASCII identifiers.
        let entry_tags: Vec<String> = entry
            .tags
            .iter()
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        for m in &enabled_methods {
            if m.kind != crate::methods::Kind::Rule || m.updated_at.trim().is_empty() {
                continue;
            }
            let scope_trim = m.scope.trim();
            let applies = scope_trim.is_empty()
                || scope_matches_symbol_or_tag(scope_trim, &entry.symbol, &entry_tags);
            if applies {
                record_ts(m.updated_at.as_str(), true);
            }
        }
        latest_ts
    };

    let price_floor_for_entry = |entry: &JournalEntry| -> String {
        let session = NaiveDate::parse_from_str(entry.session_date.trim(), "%Y-%m-%d").ok();
        let observed = observed_civil_date(&entry.anchor_observed_at);
        match (session, observed) {
            (Some(s), Some(o)) => s.max(o).format("%Y-%m-%d").to_string(),
            (Some(s), None) => s.format("%Y-%m-%d").to_string(),
            (None, Some(o)) => o.format("%Y-%m-%d").to_string(),
            (None, None) => entry.session_date.clone(),
        }
    };

    let (allow_yahoo, allow_stooq) = scope.price_source_flags();
    let allow_prices = allow_yahoo == 1 || allow_stooq == 1;
    let mut out = BTreeMap::new();
    let mut unchecked: BTreeSet<String> = BTreeSet::new();
    let db_res = warehouse.with(|db| -> rusqlite::Result<()> {
        let mut price_stmt = db.prepare(
            "SELECT trade_date, close FROM stock_daily
             WHERE symbol=?1 AND trade_date>?2
               AND ((?3 = 1 AND source = 'yahoo') OR (?4 = 1 AND source = 'stooq'))
             ORDER BY trade_date DESC LIMIT 1",
        )?;
        let mut cf_stmt = db.prepare(
            "SELECT MAX(filed_date) FROM _company_financials WHERE symbol=?1 AND filed_date>?2",
        )?;
        let mut filing_stmt =
            db.prepare("SELECT MAX(filed) FROM _filings WHERE symbol=?1 AND filed>?2")?;
        let mut sub_stmt = db.prepare(
            "SELECT MAX(filed_date) FROM _sec_submissions
             WHERE symbol=?1 AND filed_date>?2 AND form IN ('10-K','10-Q','20-F','6-K','8-K')",
        )?;

        for (canonical, entry) in &latest_by_sym {
            if entry.stance == Stance::Abandoned {
                continue;
            }
            let mut reasons = Vec::new();
            let latest_method_out = method_update_for_entry(entry);
            if latest_method_out.is_some() {
                reasons.push(StalenessReason::MethodUpdated);
            }

            let mut newest_filing: Option<String> = None;
            let cf_candidate = if scope.allow_financials {
                cf_stmt
                    .query_row(params![canonical, &entry.session_date], |r| {
                        r.get::<_, Option<String>>(0)
                    })
                    .ok()
                    .flatten()
            } else {
                None
            };
            let filing_candidate = if scope.allow_sec {
                filing_stmt
                    .query_row(params![canonical, &entry.session_date], |r| {
                        r.get::<_, Option<String>>(0)
                    })
                    .ok()
                    .flatten()
            } else {
                None
            };
            let sub_candidate = if scope.allow_sec {
                sub_stmt
                    .query_row(params![canonical, &entry.session_date], |r| {
                        r.get::<_, Option<String>>(0)
                    })
                    .ok()
                    .flatten()
            } else {
                None
            };
            for candidate in [cf_candidate, filing_candidate, sub_candidate]
                .into_iter()
                .flatten()
            {
                if newest_filing
                    .as_deref()
                    .is_none_or(|cur| candidate.as_str() > cur)
                {
                    newest_filing = Some(candidate);
                }
            }
            if newest_filing.is_some() {
                reasons.push(StalenessReason::NewFiling);
            }

            let mut price_move_pct = None;
            let mut saw_fresh_price = false;
            let price_floor = price_floor_for_entry(entry);
            if allow_prices {
                if let Some(anchor) = entry.anchor_price.filter(|p| p.is_finite() && *p > 0.0) {
                    if let Some((_, latest_close)) = price_stmt
                        .query_row(
                            params![canonical, &price_floor, allow_yahoo, allow_stooq],
                            |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)),
                        )
                        .optional()?
                    {
                        saw_fresh_price = true;
                        let pct = ((latest_close - anchor) / anchor) * 100.0;
                        if pct.abs() >= PRICE_MOVE_THRESHOLD_PCT {
                            reasons.push(StalenessReason::PriceMove);
                            price_move_pct = Some((pct * 10.0).round() / 10.0);
                        }
                    }
                }
            }

            if !reasons.is_empty() {
                out.insert(
                    entry.id.clone(),
                    EntryStaleness {
                        entry_id: entry.id.clone(),
                        symbol: entry.symbol.clone(),
                        reasons,
                        price_move_pct,
                        latest_filing_date: newest_filing,
                        latest_method_updated_at: latest_method_out,
                    },
                );
            } else if !saw_fresh_price {
                unchecked.insert(entry.symbol.clone());
            }
        }
        Ok(())
    });
    if db_res.is_err() {
        for entry in latest_by_sym.values() {
            if entry.stance != Stance::Abandoned && !out.contains_key(&entry.id) {
                unchecked.insert(entry.symbol.clone());
            }
        }
    }

    (out, unchecked.into_iter().collect())
}

fn compute_comparability_keys(entries: &[JournalEntry]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for entry in entries {
        let key = primary_comparability_key(entry);
        if !key.is_empty() {
            out.insert(entry.id.clone(), key);
        }
    }
    out
}

fn enrich_bundle_with_options(
    mut bundle: JournalBundle,
    warehouse: &Warehouse,
    methods: &[crate::methods::Method],
    protocol_updated_at: Option<&str>,
    scope: &JournalEnrichScope,
    include_history: bool,
    include_staleness: bool,
) -> JournalBundle {
    let today = if bundle.as_of_date.is_empty() {
        us_eastern_today()
    } else {
        bundle.as_of_date.clone()
    };
    bundle.as_of_date = today.clone();
    if scope.allow_portfolio {
        bundle.holdings = crate::portfolio::journal_holdings_summary(warehouse).unwrap_or_default();
        if include_history {
            if let Ok((hist, ever_held)) =
                crate::portfolio::journal_historical_holdings(warehouse, &bundle.entries)
            {
                bundle.historical_holdings = hist;
                bundle.ever_held_symbols = ever_held;
            }
        }
    }
    let (allow_yahoo, allow_stooq) = scope.price_source_flags();
    bundle.realizations = compute_realizations_with_scope(
        &bundle.entries,
        warehouse,
        &today,
        allow_yahoo,
        allow_stooq,
    );
    bundle.comparability_keys = compute_comparability_keys(&bundle.entries);
    if include_staleness {
        let (stale, unchecked) = compute_staleness_with_scope(
            &bundle.entries,
            methods,
            &bundle.links,
            protocol_updated_at,
            warehouse,
            scope,
        );
        bundle.stale_entries = stale;
        bundle.stale_unchecked_symbols = unchecked;
    }
    bundle
}

#[cfg(test)]
pub fn enrich_bundle(bundle: JournalBundle, warehouse: &Warehouse) -> JournalBundle {
    enrich_bundle_with_options(
        bundle,
        warehouse,
        &[],
        None,
        &JournalEnrichScope::unrestricted(),
        true,
        true,
    )
}

pub fn enrich_bundle_for_assistant(bundle: JournalBundle, warehouse: &Warehouse) -> JournalBundle {
    enrich_bundle_with_options(
        bundle,
        warehouse,
        &[],
        None,
        &JournalEnrichScope::unrestricted(),
        false,
        false,
    )
}

pub fn enrich_bundle_for_ui(
    bundle: JournalBundle,
    warehouse: &Warehouse,
    methods: &[crate::methods::Method],
    protocol_updated_at: Option<&str>,
) -> JournalBundle {
    enrich_bundle_with_options(
        bundle,
        warehouse,
        methods,
        protocol_updated_at,
        &JournalEnrichScope::unrestricted(),
        true,
        true,
    )
}

pub fn enrich_bundle_for_journal_tool(
    bundle: JournalBundle,
    warehouse: &Warehouse,
    methods: &[crate::methods::Method],
    protocol_updated_at: Option<&str>,
    scope: &JournalEnrichScope,
) -> JournalBundle {
    enrich_bundle_with_options(
        bundle,
        warehouse,
        methods,
        protocol_updated_at,
        scope,
        false,
        true,
    )
}

// =========================================================================
// AI Assistant Journal Context (read_journal + propose_journal_entry / day)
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
    #[schemars(length(max = 40))]
    #[ts(optional = nullable)]
    pub anchor_observed_at: String,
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
        validate_entry_core(EntryCoreFields {
            symbol: &mut self.symbol,
            company_name: &mut self.company_name,
            session_date: &mut self.session_date,
            direction: self.direction,
            conviction: self.conviction,
            anchor_price: &mut self.anchor_price,
            anchor_observed_at: &mut self.anchor_observed_at,
            anchor_change_pct: &mut self.anchor_change_pct,
            target_bear: &mut self.target_bear,
            target_base: &mut self.target_base,
            target_bull: &mut self.target_bull,
            target_horizon_days: &mut self.target_horizon_days,
            target_horizon_unit: self.target_horizon_unit,
            target_date: &mut self.target_date,
            target_calendar_version: &mut self.target_calendar_version,
            summary: &mut self.summary,
            analysis: &mut self.analysis,
            invalidation: &mut self.invalidation,
            review_date: &mut self.review_date,
            review_note: &mut self.review_note,
            quote: &mut self.quote,
            claims: &mut self.claims,
        })?;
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

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct JournalContext {
    #[serde(default)]
    pub focus: Option<JournalFocus>,
    #[serde(skip)]
    as_of_date: String,
    #[serde(skip)]
    entries: Vec<JournalEntry>,
    #[serde(skip)]
    days: Vec<JournalDay>,
    #[serde(skip)]
    tickers: Vec<JournalTicker>,
    #[serde(skip)]
    holdings: Vec<JournalHolding>,
    #[serde(skip)]
    realizations: BTreeMap<String, JournalRealization>,
    #[serde(skip)]
    review_due_ids: BTreeSet<String>,
}

impl JournalContext {
    #[cfg(test)]
    pub fn prepare(&mut self, store: &Store) -> Result<()> {
        let bundle = store.journal_bundle()?;
        self.apply_bundle(bundle);
        Ok(())
    }

    pub fn prepare_with_warehouse(&mut self, store: &Store, warehouse: &Warehouse) -> Result<()> {
        let bundle = enrich_bundle_for_assistant(store.journal_bundle()?, warehouse);
        self.apply_bundle(bundle);
        Ok(())
    }

    fn apply_bundle(&mut self, bundle: JournalBundle) {
        self.as_of_date = bundle.as_of_date;
        self.entries = bundle.entries;
        self.days = bundle.days;
        self.tickers = bundle.tickers;
        self.holdings = bundle.holdings;
        self.realizations = bundle.realizations;
        self.review_due_ids = bundle.review_due_ids.into_iter().collect();
    }

    pub fn input(&self) -> Value {
        let Some(ref focus) = self.focus else {
            return Value::Null;
        };
        let focused_entry = focus
            .entry_id
            .as_deref()
            .and_then(|id| self.entries.iter().find(|e| e.id == id))
            .map(|e| {
                entry_view(
                    e,
                    self.review_due_ids.contains(&e.id),
                    self.realizations.get(&e.id),
                )
            });
        let focused_day = focus
            .session_date
            .as_deref()
            .and_then(|d| self.days.iter().find(|day| day.session_date == d))
            .cloned();
        json!({
            "asOfDate": self.as_of_date,
            "view": focus.view,
            "symbol": focus.symbol,
            "sessionDate": focus.session_date,
            "entry": focused_entry,
            "day": focused_day,
        })
    }

    pub fn tools(&self) -> Vec<ToolSpec> {
        crate::tools::journal::agent_specs()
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
            let view = entry_view(
                entry,
                self.review_due_ids.contains(&entry.id),
                self.realizations.get(&entry.id),
            );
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

        // Self-describing state signals let the AI plan incremental reviews without a rigid workflow state machine.
        let tracked_symbols: BTreeSet<String> = self
            .entries
            .iter()
            .map(|e| crate::sources::Sources::canonical_symbol(&e.symbol))
            .collect();
        let untracked_holdings: Vec<String> = self
            .holdings
            .iter()
            .filter(|h| h.quantity.abs() > 1e-9)
            .map(|h| crate::sources::Sources::canonical_symbol(&h.symbol))
            .filter(|sym| !tracked_symbols.contains(sym))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut latest_by_sym: BTreeSet<String> = BTreeSet::new();
        let mut triggered_conditions = Vec::new();
        let mut expired_conditions = Vec::new();
        let mut latest_sorted: Vec<&JournalEntry> = self.entries.iter().collect();
        latest_sorted.sort_by(|a, b| {
            b.session_date
                .cmp(&a.session_date)
                .then_with(|| b.revision.cmp(&a.revision))
        });
        for e in latest_sorted {
            let sym = crate::sources::Sources::canonical_symbol(&e.symbol);
            if !latest_by_sym.insert(sym) {
                continue;
            }
            if let Some(real) = self.realizations.get(&e.id) {
                for cond in &real.condition_evaluations {
                    match cond.status {
                        ConditionEvalStatus::Triggered => triggered_conditions.push(json!({
                            "symbol": e.symbol,
                            "entryId": e.id,
                            "claimId": cond.claim_id,
                            "role": cond.role,
                            "statement": cond.statement,
                            "triggerDate": cond.trigger_date,
                            "triggerValue": cond.trigger_value,
                            "priceBasis": cond.price_basis,
                        })),
                        ConditionEvalStatus::Expired => expired_conditions.push(json!({
                            "symbol": e.symbol,
                            "entryId": e.id,
                            "claimId": cond.claim_id,
                            "role": cond.role,
                            "validUntil": cond.valid_until,
                            "statement": cond.statement,
                        })),
                        _ => {}
                    }
                }
            }
        }

        Ok(json!({
            "asOfDate": self.as_of_date,
            "entries": matched_entries,
            "tickers": matched_tickers,
            "days": matched_days,
            "totalEntries": self.entries.len(),
            "stateSignals": {
                "asOfDate": self.as_of_date,
                "dueReviewCount": self.review_due_ids.len(),
                "triggeredConditions": triggered_conditions,
                "expiredConditions": expired_conditions,
                "untrackedHoldings": untracked_holdings,
            },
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

fn entry_view(
    e: &JournalEntry,
    review_due: bool,
    realization: Option<&JournalRealization>,
) -> Value {
    let mut v = json!({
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
        "anchorObservedAt": e.anchor_observed_at,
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
        "reviewDue": review_due,
        "catalysts": e.catalysts,
        "claims": e.claims,
        "tags": e.tags,
        "reviewVerdict": e.review_verdict,
        "updatedAt": e.updated_at,
    });
    if let Some(real) = realization {
        v["realization"] = json!(real);
    }
    v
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
            anchor_observed_at: String::new(),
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

    #[test]
    fn journal_bundle_loads_all_journal_links_beyond_global_default_page() {
        use crate::links::{CreateEntityLinkInput, EntityKind};
        let db = store::open(Path::new(":memory:")).unwrap();

        let oldest = db
            .create_entity_link(CreateEntityLinkInput {
                from_kind: EntityKind::JournalEntry,
                from_id: "entry-oldest".into(),
                from_rev: 1,
                to_kind: EntityKind::Method,
                to_id: "method-core".into(),
                to_rev: 1,
                relation: LinkRelation::AppliesMethod,
                note: "pinned oldest link".into(),
            })
            .unwrap();

        // Insert > 205 unrelated portfolio_plan links so a global LIMIT 200 query would drop `oldest`.
        for i in 0..210 {
            db.create_entity_link(CreateEntityLinkInput {
                from_kind: EntityKind::PortfolioPlan,
                from_id: format!("plan-{i}"),
                from_rev: 1,
                to_kind: EntityKind::News,
                to_id: format!("news-{i}"),
                to_rev: 0,
                relation: LinkRelation::CitesEvidence,
                note: String::new(),
            })
            .unwrap();
        }
        // Also insert > 205 journal_entry links to confirm journal links themselves are never truncated at 200.
        for i in 0..205 {
            db.create_entity_link(CreateEntityLinkInput {
                from_kind: EntityKind::JournalEntry,
                from_id: format!("entry-{i}"),
                from_rev: 1,
                to_kind: EntityKind::Method,
                to_id: format!("method-{i}"),
                to_rev: 1,
                relation: LinkRelation::AppliesMethod,
                note: String::new(),
            })
            .unwrap();
        }

        let bundle = db.journal_bundle().unwrap();
        assert_eq!(bundle.links.len(), 206);
        assert!(bundle.links.iter().any(|l| l.id == oldest.id));
    }

    #[tokio::test]
    async fn unified_review_rules_and_derived_tickers_cover_all_boundaries() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let wh = Warehouse::temporary();
        let dir = wh.test_directory().to_owned();

        // Seed stock_daily for NVDA on 2026-02-02 (so realization matures) and leave NO quote for NOQ.
        wh.with(|c| {
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,open,high,low,close,volume,source,observed_at)
                 VALUES('NVDA','2026-02-02',140.0,152.0,139.0,150.0,1000,'yahoo','2026-02-02T21:00:00Z')",
                [],
            )
        })
        .unwrap();

        let stamp_updated_at = |id: &str, rev: i64, ts: &str| {
            let conn = db.conn().unwrap();
            conn.execute_batch("DROP TRIGGER IF EXISTS freeze_journal_entry_versions_update;")
                .unwrap();
            conn.execute(
                "UPDATE journal_entry_versions
                 SET document = json_set(document, '$.updatedAt', ?1)
                 WHERE id=?2 AND revision=?3",
                params![ts, id, rev],
            )
            .unwrap();
        };

        // 1. Target matured (2026-02-01 <= today), empty review_date, verdict=Keep:
        //    review_due MUST be false, while objective realization remains Matured!
        let mut nvda = sample_entry("NVDA", "2026-01-01", Stance::Holding);
        nvda.target_horizon_days = None;
        nvda.target_date = "2026-02-01".into();
        nvda.review_date = String::new();
        nvda.review_verdict = Some(ReviewVerdict::Keep);
        let nvda = db.save_journal_entry(nvda, false).unwrap().unwrap();

        // 2. Legacy completed record with expired leftover review_date carried over untouched from rev 1:
        let mut legacy = sample_entry("LEG", "2026-01-02", Stance::Watching);
        legacy.target_horizon_days = None;
        legacy.target_date = String::new();
        legacy.review_date = "2026-01-15".into();
        legacy.review_verdict = None;
        let legacy_v1 = db.save_journal_entry(legacy, false).unwrap().unwrap();
        let mut legacy_v2_in = legacy_v1.clone();
        legacy_v2_in.review_verdict = Some(ReviewVerdict::Keep);
        // Old UI left already-expired review_date="2026-01-15" untouched on 2026-01-20!
        let legacy_v2 = db.save_journal_entry(legacy_v2_in, false).unwrap().unwrap();
        stamp_updated_at(&legacy_v1.id, legacy_v1.revision, "2026-01-02T15:00:00Z");
        stamp_updated_at(&legacy_v2.id, legacy_v2.revision, "2026-01-20T15:00:00Z");

        // 2b. Early Keep with far-future review_date="2028-04-01" preserved across completion
        //     (transition on US Eastern 2026-02-01 < 2028-04-01), plus later note edit after due date:
        //     MUST stay due on 2028-03-31, 2028-04-01, and 2028-04-02!
        let mut future_keep = sample_entry("FUT", "2026-01-10", Stance::Holding);
        future_keep.target_horizon_days = None;
        future_keep.target_date = String::new();
        future_keep.review_date = "2028-04-01".into();
        future_keep.review_verdict = None;
        let fut_v1 = db.save_journal_entry(future_keep, false).unwrap().unwrap();
        let mut fut_v2_in = fut_v1.clone();
        fut_v2_in.review_verdict = Some(ReviewVerdict::Keep);
        let fut_v2 = db.save_journal_entry(fut_v2_in, false).unwrap().unwrap();
        let mut fut_v3_in = fut_v2.clone();
        fut_v3_in.review_note = "Note edited after 2028-04-01 due date".into();
        let fut_v3 = db.save_journal_entry(fut_v3_in, false).unwrap().unwrap();
        stamp_updated_at(&fut_v1.id, fut_v1.revision, "2026-01-10T15:00:00Z");
        stamp_updated_at(&fut_v2.id, fut_v2.revision, "2026-02-01T15:00:00Z");
        stamp_updated_at(&fut_v3.id, fut_v3.revision, "2028-04-02T15:00:00Z");

        // 2c. US Eastern boundary + missing transition timestamp:
        //     2028-04-01T03:30:00Z is still 2028-03-31 23:30 EDT (< 2028-04-01) -> preserve reminder.
        let mut tz_keep = sample_entry("ETZ", "2026-01-10", Stance::Holding);
        tz_keep.target_horizon_days = None;
        tz_keep.target_date = String::new();
        tz_keep.review_date = "2028-04-01".into();
        let tz_v1 = db.save_journal_entry(tz_keep, false).unwrap().unwrap();
        let mut tz_v2_in = tz_v1.clone();
        tz_v2_in.review_verdict = Some(ReviewVerdict::Keep);
        let tz_v2 = db.save_journal_entry(tz_v2_in, false).unwrap().unwrap();
        stamp_updated_at(&tz_v1.id, tz_v1.revision, "2026-01-10T15:00:00Z");
        stamp_updated_at(&tz_v2.id, tz_v2.revision, "2028-04-01T03:30:00Z");

        let mut no_ts_keep = sample_entry("NTS", "2026-01-10", Stance::Holding);
        no_ts_keep.target_horizon_days = None;
        no_ts_keep.target_date = String::new();
        no_ts_keep.review_date = "2026-01-15".into();
        let nts_v1 = db.save_journal_entry(no_ts_keep, false).unwrap().unwrap();
        let mut nts_v2_in = nts_v1.clone();
        nts_v2_in.review_verdict = Some(ReviewVerdict::Keep);
        let nts_v2 = db.save_journal_entry(nts_v2_in, false).unwrap().unwrap();
        stamp_updated_at(&nts_v1.id, nts_v1.revision, "2026-01-10T15:00:00Z");
        stamp_updated_at(&nts_v2.id, nts_v2.revision, "");

        // 3. Completed record with explicitly set new reminder 2026-02-09, then ordinary note edit on 2026-02-10:
        let mut explicit = sample_entry("EXP", "2026-01-03", Stance::Holding);
        explicit.target_horizon_days = None;
        explicit.target_date = String::new();
        explicit.review_date = "2026-01-15".into();
        let exp_v1 = db.save_journal_entry(explicit, false).unwrap().unwrap();
        let mut exp_v2_in = exp_v1.clone();
        exp_v2_in.review_verdict = Some(ReviewVerdict::Keep);
        exp_v2_in.review_date = String::new();
        let exp_v2 = db.save_journal_entry(exp_v2_in, false).unwrap().unwrap();
        let mut exp_v3_in = exp_v2.clone();
        exp_v3_in.review_date = "2026-02-09".into();
        let exp_v3 = db.save_journal_entry(exp_v3_in, false).unwrap().unwrap();
        let mut exp_v4_in = exp_v3.clone();
        exp_v4_in.review_note = "Edited note after due date".into();
        let exp_v4 = db.save_journal_entry(exp_v4_in, false).unwrap().unwrap();

        // 4. Defer with user-selected future date 2026-03-15 (must NOT fire 30d early; fires on/after 2026-03-15):
        let mut deferred = sample_entry("DEF", "2026-02-01", Stance::Watching);
        deferred.target_horizon_days = None;
        deferred.target_date = String::new();
        deferred.review_verdict = Some(ReviewVerdict::Defer);
        deferred.review_date = "2026-03-15".into();
        let deferred = db.save_journal_entry(deferred, false).unwrap().unwrap();

        // 5. Legacy dateless Defer (must stay due):
        let mut legacy_defer = sample_entry("LDEF", "2026-02-01", Stance::Watching);
        legacy_defer.target_horizon_days = None;
        legacy_defer.target_date = String::new();
        legacy_defer.review_verdict = Some(ReviewVerdict::Defer);
        legacy_defer.review_date = String::new();
        let legacy_defer = db.save_journal_entry(legacy_defer, false).unwrap().unwrap();

        // 6. Multi-day symbol: older entry due, newer entry handled -> latest is NOT due!
        let mut old_multi = sample_entry("NOQ", "2026-01-05", Stance::Watching);
        old_multi.anchor_price = Some(100.0);
        old_multi.target_horizon_days = None;
        old_multi.target_date = String::new();
        old_multi.review_date = "2026-01-20".into();
        let _old_multi = db.save_journal_entry(old_multi, false).unwrap().unwrap();
        let mut new_multi = sample_entry("NOQ", "2026-02-05", Stance::Holding);
        new_multi.anchor_price = Some(100.0);
        new_multi.target_horizon_days = None;
        new_multi.target_date = String::new();
        new_multi.review_date = String::new();
        new_multi.review_verdict = Some(ReviewVerdict::Keep);
        let new_multi = db.save_journal_entry(new_multi, false).unwrap().unwrap();

        // Evaluate as of US Eastern 2026-02-10:
        let bundle_feb10 = enrich_bundle(db.journal_bundle_as_of("2026-02-10").unwrap(), &wh);
        let due_feb10: BTreeSet<&str> = bundle_feb10
            .review_due_ids
            .iter()
            .map(String::as_str)
            .collect();
        assert!(
            !due_feb10.contains(nvda.id.as_str()),
            "matured+Keep must not be due"
        );
        assert_eq!(
            bundle_feb10.realizations[&nvda.id].status,
            RealizationStatus::Matured,
            "objective realization must remain independent of verdict"
        );
        assert!(
            !due_feb10.contains(legacy_v2.id.as_str()),
            "legacy expired review_date carried over untouched must not revive"
        );
        assert_eq!(
            legacy_v2.review_date, "2026-01-15",
            "legacy record must not be rewritten in DB"
        );
        assert!(
            due_feb10.contains(exp_v4.id.as_str()),
            "note edit after due date must NOT swallow explicit reminder"
        );
        assert!(
            !due_feb10.contains(deferred.id.as_str()),
            "defer to 2026-03-15 must not trigger early on 2026-02-10"
        );
        assert!(
            due_feb10.contains(legacy_defer.id.as_str()),
            "legacy dateless defer must remain due"
        );
        assert!(!due_feb10.contains(new_multi.id.as_str()));

        // Evaluate defer across exact boundary: 2026-03-14 (false) -> 2026-03-15 (true)!
        let bundle_mar14 = db.journal_bundle_as_of("2026-03-14").unwrap();
        assert!(!bundle_mar14.review_due_ids.contains(&deferred.id));
        let bundle_mar15 = db.journal_bundle_as_of("2026-03-15").unwrap();
        assert!(bundle_mar15.review_due_ids.contains(&deferred.id));

        // Deterministic regression for far-future reviewDate kept early + US Eastern transition boundary + missing timestamp:
        assert!(
            due_feb10.contains(nts_v2.id.as_str()),
            "missing transition timestamp must conservatively preserve reminder"
        );
        assert!(
            !due_feb10.contains(fut_v3.id.as_str()),
            "far-future 2028-04-01 reminder must not fire in 2026"
        );
        for probe_date in ["2028-03-31", "2028-04-01", "2028-04-02"] {
            let b = db.journal_bundle_as_of(probe_date).unwrap();
            assert!(
                b.review_due_ids.contains(&fut_v3.id),
                "early Keep on far-future 2028-04-01 (plus later note edit) must remain due on {probe_date}"
            );
            assert!(
                b.review_due_ids.contains(&tz_v2.id),
                "transition at 2028-04-01T03:30:00Z (2028-03-31 EDT < 2028-04-01) must remain due on {probe_date}"
            );
        }

        // Check journal_entries tool: NOQ has no stock_daily -> live_price=null, price_source="missing",
        // and onlyDue=true with default onlyLatest=true excludes NOQ (latest is handled) & NVDA (Keep).
        let sources = crate::sources::Sources::with_warehouse(
            true,
            crate::sources::Config::default(),
            wh,
            &dir,
        )
        .unwrap()
        .with_store(db.clone());
        let noq_out = sources
            .run(
                crate::tools::Caller::Dashboard,
                "journal_entries",
                json!({"connection": "journal", "symbol": "NOQ", "onlyLatest": true}),
                "",
                0,
            )
            .await
            .unwrap();
        let noq_rows = noq_out["rows"].as_array().unwrap();
        assert_eq!(noq_rows.len(), 1);
        assert_eq!(noq_rows[0]["anchor_price"], 100.0);
        assert!(noq_rows[0]["live_price"].is_null());
        assert_eq!(noq_rows[0]["price_source"], "missing");
        assert!(noq_rows[0]["base_upside_pct"].is_null());

        let noq_hist = sources
            .run(
                crate::tools::Caller::Dashboard,
                "journal_entries",
                json!({"connection": "journal", "symbol": "NOQ", "onlyLatest": false}),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(noq_hist["rows"].as_array().unwrap().len(), 2);

        let noq_due = sources
            .run(
                crate::tools::Caller::Dashboard,
                "journal_entries",
                json!({"connection": "journal", "symbol": "NOQ", "onlyDue": true}),
                "",
                0,
            )
            .await
            .unwrap();
        assert!(noq_due["rows"].as_array().unwrap().is_empty());

        let nvda_due = sources
            .run(
                crate::tools::Caller::Dashboard,
                "journal_entries",
                json!({"connection": "journal", "symbol": "NVDA", "onlyDue": true}),
                "",
                0,
            )
            .await
            .unwrap();
        assert!(nvda_due["rows"].as_array().unwrap().is_empty());
    }

    #[test]
    fn journal_tickers_derive_latest_catalyst_without_writing_auto_placeholders() {
        let db = store::open(Path::new(":memory:")).unwrap();

        // Pre-existing legacy empty ticker row (unknown origin) & manual metadata ticker row.
        db.save_journal_ticker(
            JournalTicker {
                symbol: "LEGACY".into(),
                company_name: String::new(),
                pe: None,
                forward_pe: None,
                weight_pct: None,
                next_catalyst: String::new(),
                updated_at: String::new(),
            },
            false,
        )
        .unwrap();
        db.save_journal_ticker(
            JournalTicker {
                symbol: "MU".into(),
                company_name: "Micron Manual".into(),
                pe: Some(18.5),
                forward_pe: Some(11.2),
                weight_pct: Some(8.0),
                next_catalyst: "stale manual catalyst".into(),
                updated_at: String::new(),
            },
            false,
        )
        .unwrap();

        // Save new entry for brand-new symbol AMD -> must NOT insert placeholder into journal_tickers table.
        let amd_e1 = db
            .save_journal_entry(sample_entry("AMD", "2026-06-01", Stance::Watching), false)
            .unwrap()
            .unwrap();
        let stored_amd: i64 = db
            .conn()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM journal_tickers WHERE symbol='AMD'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored_amd, 0, "must not write automatic placeholder ticker");

        // Yet journal_bundle().tickers includes AMD with derived catalyst, preserves LEGACY, and merges MU!
        let mut mu_e1 = sample_entry("MU", "2026-06-01", Stance::Holding);
        mu_e1.catalysts = vec![JournalCatalyst {
            title: "Q3 Earnings".into(),
            date: "2026-06-25".into(),
            published_date: String::new(),
            kind: CatalystKind::Upcoming,
            note: String::new(),
            source_url: String::new(),
        }];
        db.save_journal_entry(mu_e1, false).unwrap();

        let bundle1 = db.journal_bundle().unwrap();
        assert!(bundle1.tickers.iter().any(|t| t.symbol == "LEGACY"));
        let amd_tk = bundle1.tickers.iter().find(|t| t.symbol == "AMD").unwrap();
        assert_eq!(amd_tk.next_catalyst, "01/15 行业 DRAM/NAND 合约价更新");
        let mu_tk = bundle1.tickers.iter().find(|t| t.symbol == "MU").unwrap();
        assert_eq!(mu_tk.company_name, "Micron Manual");
        assert_eq!(mu_tk.pe, Some(18.5));
        assert_eq!(mu_tk.forward_pe, Some(11.2));
        assert_eq!(mu_tk.next_catalyst, "06/25 Q3 Earnings");

        // Newer entry for MU updates derived next_catalyst automatically.
        let mut mu_e2 = sample_entry("MU", "2026-06-10", Stance::Holding);
        mu_e2.catalysts = vec![JournalCatalyst {
            title: "HBM4 Qualification".into(),
            date: "2026-07-08".into(),
            published_date: String::new(),
            kind: CatalystKind::Upcoming,
            note: String::new(),
            source_url: String::new(),
        }];
        db.save_journal_entry(mu_e2, false).unwrap();
        let bundle2 = db.journal_bundle().unwrap();
        let mu_tk2 = bundle2.tickers.iter().find(|t| t.symbol == "MU").unwrap();
        assert_eq!(mu_tk2.next_catalyst, "07/08 HBM4 Qualification");
        assert_eq!(mu_tk2.pe, Some(18.5));

        // Deleting the last entry of new symbol AMD leaves ZERO residual ticker in bundle or DB!
        db.save_journal_entry(amd_e1, true).unwrap();
        let bundle3 = db.journal_bundle().unwrap();
        assert!(!bundle3.tickers.iter().any(|t| t.symbol == "AMD"));
        assert!(bundle3.tickers.iter().any(|t| t.symbol == "LEGACY"));
    }

    #[test]
    fn journal_bundle_tolerates_corrupt_old_revisions_and_errors_on_corrupt_latest() {
        let db = store::open(Path::new(":memory:")).unwrap();

        // 1. Ordinary entry with an incompatible `{}` older revision must load cleanly.
        let mut normal = sample_entry("NVDA", "2026-01-10", Stance::Holding);
        normal.review_date = String::new();
        normal.target_horizon_days = None;
        normal.target_date = String::new();
        let normal_v1 = db.save_journal_entry(normal, false).unwrap().unwrap();
        let mut normal_v2 = normal_v1.clone();
        normal_v2.summary = "Updated thesis".into();
        let normal_v2 = db.save_journal_entry(normal_v2, false).unwrap().unwrap();

        // 2. Completed + expired candidate whose older revision is `{}` must NOT error and
        //    must conservatively preserve the due reminder rather than swallowing it.
        let mut cand = sample_entry("MU", "2026-01-05", Stance::Watching);
        cand.target_horizon_days = None;
        cand.target_date = String::new();
        cand.review_date = "2026-01-20".into();
        let cand_v1 = db.save_journal_entry(cand, false).unwrap().unwrap();
        let mut cand_v2 = cand_v1.clone();
        cand_v2.review_verdict = Some(ReviewVerdict::Keep);
        let cand_v2 = db.save_journal_entry(cand_v2, false).unwrap().unwrap();

        // Simulate legacy disk corruption by dropping the immutability trigger strictly in this test.
        db.conn()
            .unwrap()
            .execute_batch("DROP TRIGGER IF EXISTS freeze_journal_entry_versions_update;")
            .unwrap();
        // Overwrite rev 1 of both entries with incompatible valid JSON `{}`.
        db.conn()
            .unwrap()
            .execute(
                "UPDATE journal_entry_versions SET document='{}' WHERE id IN (?1, ?2) AND revision=1",
                params![normal_v1.id, cand_v1.id],
            )
            .unwrap();

        let bundle = db.journal_bundle_as_of("2026-02-10").unwrap();
        assert_eq!(bundle.entries.len(), 2);
        assert!(bundle.entries.iter().any(|e| e.id == normal_v2.id));
        assert!(
            bundle.review_due_ids.contains(&cand_v2.id),
            "ambiguous/corrupt past revision must conservatively preserve reminder"
        );

        // 3. Corrupt LATEST revision must still fail with error.journalEntryCorrupt.
        db.conn()
            .unwrap()
            .execute(
                "UPDATE journal_entry_versions SET document='{}' WHERE id=?1 AND revision=?2",
                params![normal_v2.id, normal_v2.revision],
            )
            .unwrap();
        let err = db.journal_bundle_as_of("2026-02-10").unwrap_err();
        assert_eq!(err, "error.journalEntryCorrupt");
    }

    #[test]
    fn evaluates_condition_claims_and_enforces_freeze_and_link_guards() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let wh = Warehouse::temporary();

        // Seed stock_daily bars for NVDA:
        // - 2026-04-01 has an intraday morning low of 94.0 (before the 16:00 ET close anchor at 100.0),
        //   which MUST NOT trigger a buy limit recorded at 2026-04-01 close.
        // - 2026-04-02 dips to 94.5 (subsequent session -> triggers <= 95 entry limit).
        // Meanwhile AMD stays at 150 (never triggers <= 120 limit, which expires after 2026-04-10).
        wh.with(|c| {
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,open,high,low,volume,source)
                 VALUES('NVDA','2026-04-01',100.0,'2026-04-01T20:00:00Z',96.0,101.0,94.0,1000,'yahoo'),
                       ('NVDA','2026-04-02',98.0,'2026-04-02T20:00:00Z',99.0,100.0,94.5,1000,'yahoo'),
                       ('AMD','2026-04-05',150.0,'2026-04-05T20:00:00Z',149.0,152.0,148.0,1000,'yahoo')",
                [],
            )?;
            Ok(())
        })
        .unwrap();

        let mut nvda = sample_entry("NVDA", "2026-04-01", Stance::Watching);
        nvda.anchor_price = Some(100.0);
        nvda.anchor_observed_at = "2026-04-01T20:00:00Z".into();
        nvda.target_horizon_days = None;
        nvda.target_date = String::new();
        nvda.claims = vec![ResearchClaim::Condition {
            id: "limit-1".into(),
            role: ConditionRole::EntryLimit,
            statement: "Buy pullback at $95".into(),
            metric: Some("price".into()),
            op: Some(PredicateOp::Lte),
            threshold: Some(95.0),
            valid_until: "2026-04-30".into(),
            fill_probability_pct: Some(40.0),
            status: ConditionStatus::Pending,
        }];
        let saved_nvda = db.save_journal_entry(nvda, false).unwrap().unwrap();

        let mut amd = sample_entry("AMD", "2026-04-01", Stance::Watching);
        amd.anchor_price = Some(150.0);
        amd.target_horizon_days = None;
        amd.target_date = String::new();
        amd.claims = vec![ResearchClaim::Condition {
            id: "limit-2".into(),
            role: ConditionRole::EntryLimit,
            statement: "Buy pullback at $120".into(),
            metric: Some("price".into()),
            op: Some(PredicateOp::Lte),
            threshold: Some(120.0),
            valid_until: "2026-04-10".into(),
            fill_probability_pct: Some(20.0),
            status: ConditionStatus::Pending,
        }];
        let saved_amd = db.save_journal_entry(amd, false).unwrap().unwrap();

        // Sync an untracked holding (MSFT) so stateSignals surfaces it.
        crate::portfolio::sync_batch(
            &wh,
            json!({
                "broker": "ibkr",
                "accountId": "U1",
                "asOf": "2026-04-15",
                "twrPct": 12.4,
                "netLiquidation": 100000.0,
                "positions": [
                    {"symbol": "MSFT", "quantity": 50.0, "marketPrice": 400.0, "marketValue": 20000.0}
                ]
            }),
            "codex",
        )
        .unwrap();

        // On the observation day itself (2026-04-01), morning low 94.0 must stay Pending (not Triggered or MissingPrice).
        let same_day = compute_realizations(std::slice::from_ref(&saved_nvda), &wh, "2026-04-01");
        let nvda_same_day = &same_day[&saved_nvda.id].condition_evaluations[0];
        assert_eq!(nvda_same_day.status, ConditionEvalStatus::Pending);
        assert_eq!(nvda_same_day.trigger_date, None);

        // If anchor_observed_at is on 2026-04-02 close, 2026-04-02 low 94.5 must also be excluded.
        let mut late_obs = saved_nvda.clone();
        late_obs.anchor_observed_at = "2026-04-02T20:00:00Z".into();
        let late_reals = compute_realizations(std::slice::from_ref(&late_obs), &wh, "2026-04-02");
        assert_eq!(
            late_reals[&late_obs.id].condition_evaluations[0].status,
            ConditionEvalStatus::Pending
        );

        let reals =
            compute_realizations(&[saved_nvda.clone(), saved_amd.clone()], &wh, "2026-04-15");
        let nvda_cond = &reals[&saved_nvda.id].condition_evaluations[0];
        assert_eq!(nvda_cond.status, ConditionEvalStatus::Triggered);
        assert_eq!(nvda_cond.trigger_date.as_deref(), Some("2026-04-02"));
        assert_eq!(nvda_cond.trigger_value, Some(94.5));
        assert_eq!(nvda_cond.price_basis.as_deref(), Some("daily_low"));

        let amd_cond = &reals[&saved_amd.id].condition_evaluations[0];
        assert_eq!(amd_cond.status, ConditionEvalStatus::Expired);

        // JournalContext::prepare_with_warehouse exposes stateSignals cleanly.
        let mut ctx = JournalContext::default();
        ctx.prepare_with_warehouse(&db, &wh).unwrap();
        let read = ctx.read(json!({})).unwrap();
        assert_eq!(
            read["stateSignals"]["triggeredConditions"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(read["stateSignals"]["untrackedHoldings"], json!(["MSFT"]));

        // Immutability trigger blocks direct UPDATE on journal_entry_versions.
        assert!(db
            .conn()
            .unwrap()
            .execute(
                "UPDATE journal_entry_versions SET document='{}' WHERE id=?1",
                [&saved_nvda.id]
            )
            .is_err());

        // Linking a journal entry blocks physical delete until unlinked.
        let link = db
            .create_entity_link(crate::links::CreateEntityLinkInput {
                from_kind: crate::links::EntityKind::JournalEntry,
                from_id: saved_nvda.id.clone(),
                from_rev: saved_nvda.revision,
                to_kind: crate::links::EntityKind::Method,
                to_id: "m-1".into(),
                to_rev: 1,
                relation: LinkRelation::AppliesMethod,
                note: "used".into(),
            })
            .unwrap();
        assert_eq!(
            db.save_journal_entry(saved_nvda.clone(), true).unwrap_err(),
            "error.journalDeleteBlockedByLinks"
        );
        db.delete_entity_link(&link.id).unwrap();
        assert!(db.save_journal_entry(saved_nvda, true).unwrap().is_none());
    }

    #[test]
    fn computes_input_staleness_for_method_updates_new_filings_and_price_moves() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let wh = Warehouse::open(Path::new(":memory:")).unwrap();

        let mut nvda = sample_entry("NVDA", "2026-01-10", Stance::Holding);
        nvda.anchor_price = Some(100.0);
        let nvda = db.save_journal_entry(nvda, false).unwrap().unwrap();

        let mut aband = sample_entry("MU", "2026-01-10", Stance::Abandoned);
        aband.anchor_price = Some(100.0);
        let aband = db.save_journal_entry(aband, false).unwrap().unwrap();

        // Populate warehouse with >=10% price move and a newer filing for NVDA, plus big move for MU (ignored because abandoned).
        wh.with(|c| {
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at) VALUES('NVDA','2026-02-01',116.5,'2026-02-01T00:00:00Z')",
                [],
            )?;
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at) VALUES('MU','2026-02-01',135.0,'2026-02-01T00:00:00Z')",
                [],
            )?;
            c.execute(
                "INSERT INTO _sec_submissions(symbol,accession,form,filed_date,report_date,primary_document,items,description,doc_url,observed_at)
                 VALUES('NVDA','0001-26-0001','10-Q','2026-02-05','2025-12-31','doc.htm','','Q4','https://www.sec.gov/doc.htm','2026-02-05T00:00:00Z')",
                [],
            )
        })
        .unwrap();

        // Enabled rule updated AFTER entry.updated_at triggers MethodUpdated.
        let rule = crate::methods::Method {
            id: "r1".into(),
            revision: 1,
            kind: crate::methods::Kind::Rule,
            title: "Margin rule".into(),
            body: "Check margin".into(),
            group: String::new(),
            tags: vec![],
            scope: String::new(),
            quote: String::new(),
            enabled: true,
            constraints: None,
            clauses: vec![],
            updated_at: "2099-01-01T00:00:00Z".into(),
        };

        let bundle = enrich_bundle_for_ui(
            db.journal_bundle_as_of("2026-02-10").unwrap(),
            &wh,
            &[rule],
            None,
        );
        let nvda_stale = bundle
            .stale_entries
            .get(&nvda.id)
            .expect("NVDA should be stale");
        assert!(nvda_stale.reasons.contains(&StalenessReason::MethodUpdated));
        assert!(nvda_stale.reasons.contains(&StalenessReason::NewFiling));
        assert!(nvda_stale.reasons.contains(&StalenessReason::PriceMove));
        assert_eq!(nvda_stale.price_move_pct, Some(16.5));
        assert_eq!(nvda_stale.latest_filing_date.as_deref(), Some("2026-02-05"));
        assert!(!bundle.stale_entries.contains_key(&aband.id));

        // Verify observation-date floor (anchor_observed_at > session_date), rule scope isolation,
        // and unchecked_symbols reporting when no fresh price exists after observation.
        let mut aapl = sample_entry("AAPL", "2026-06-01", Stance::Watching);
        aapl.anchor_price = Some(100.0);
        aapl.anchor_observed_at = "2026-06-05T20:00:00Z".into();
        let aapl = db.save_journal_entry(aapl, false).unwrap().unwrap();
        wh.with(|c| {
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at)
                 VALUES('AAPL','2026-06-03',80.0,'2026-06-03T20:00:00Z')",
                [],
            )
        })
        .unwrap();
        let scoped_biotech_rule = crate::methods::Method {
            id: "r-bio".into(),
            revision: 1,
            kind: crate::methods::Kind::Rule,
            title: "Biotech only".into(),
            body: "Clinical trials".into(),
            group: String::new(),
            tags: vec![],
            scope: "MRNA biotech".into(),
            quote: String::new(),
            enabled: true,
            constraints: None,
            clauses: vec![],
            updated_at: "2099-01-01T00:00:00Z".into(),
        };
        let bundle2 = enrich_bundle_for_ui(
            db.journal_bundle_as_of("2026-06-10").unwrap(),
            &wh,
            &[scoped_biotech_rule],
            None,
        );
        // 2026-06-03 close (80.0) preceded anchor_observed_at (2026-06-05), and biotech rule does not apply to AAPL.
        assert!(!bundle2.stale_entries.contains_key(&aapl.id));
        assert!(bundle2.stale_unchecked_symbols.contains(&"AAPL".to_owned()));

        // Pinned method version bump must STILL trigger MethodUpdated even if the entry text was
        // edited later (making entry.updated_at newer than method.updated_at).
        let mut pinned_entry = sample_entry("A", "2026-07-01", Stance::Watching);
        pinned_entry.tags = vec!["ai".into()];
        let pinned_entry = db.save_journal_entry(pinned_entry, false).unwrap().unwrap();
        db.create_entity_link(crate::links::CreateEntityLinkInput {
            from_kind: crate::links::EntityKind::JournalEntry,
            from_id: pinned_entry.id.clone(),
            from_rev: pinned_entry.revision,
            to_kind: crate::links::EntityKind::Method,
            to_id: "m-pinned".into(),
            to_rev: 1,
            relation: LinkRelation::AppliesMethod,
            note: "pinned v1".into(),
        })
        .unwrap();
        // Edit entry text later without re-linking the new method revision.
        let mut edited = pinned_entry.clone();
        edited.summary = "Fixed typo".into();
        let edited = db.save_journal_entry(edited, false).unwrap().unwrap();

        let older_ts_newer_rev_method = crate::methods::Method {
            id: "m-pinned".into(),
            revision: 2,
            kind: crate::methods::Kind::Rule,
            title: "Pinned rule".into(),
            body: "Updated rule".into(),
            group: String::new(),
            tags: vec![],
            scope: "Unrelated scope".into(),
            quote: String::new(),
            enabled: true,
            constraints: None,
            clauses: vec![],
            updated_at: "2020-01-01T00:00:00Z".into(),
        };
        let bundle_pinned = enrich_bundle_for_ui(
            db.journal_bundle_as_of("2026-07-10").unwrap(),
            &wh,
            std::slice::from_ref(&older_ts_newer_rev_method),
            None,
        );
        let a_stale = bundle_pinned
            .stale_entries
            .get(&edited.id)
            .expect("pinned revision lag must survive later entry edits");
        assert!(a_stale.reasons.contains(&StalenessReason::MethodUpdated));

        // Re-linking the entry to v2 of the same method must clear staleness even though the
        // immutable v1 link remains in entity_links; unpinned (to_rev = 0) links must not trigger lag.
        db.create_entity_link(crate::links::CreateEntityLinkInput {
            from_kind: crate::links::EntityKind::JournalEntry,
            from_id: edited.id.clone(),
            from_rev: edited.revision,
            to_kind: crate::links::EntityKind::Method,
            to_id: "m-pinned".into(),
            to_rev: 2,
            relation: LinkRelation::AppliesMethod,
            note: "re-linked v2".into(),
        })
        .unwrap();
        db.create_entity_link(crate::links::CreateEntityLinkInput {
            from_kind: crate::links::EntityKind::JournalEntry,
            from_id: edited.id.clone(),
            from_rev: edited.revision,
            to_kind: crate::links::EntityKind::Method,
            to_id: "m-unpinned".into(),
            to_rev: 0,
            relation: LinkRelation::AppliesMethod,
            note: "unpinned reference".into(),
        })
        .unwrap();
        let unpinned_method = crate::methods::Method {
            id: "m-unpinned".into(),
            revision: 3,
            kind: crate::methods::Kind::Rule,
            title: "Unpinned rule".into(),
            body: "Unpinned".into(),
            group: String::new(),
            tags: vec![],
            scope: "Unrelated scope".into(),
            quote: String::new(),
            enabled: true,
            constraints: None,
            clauses: vec![],
            updated_at: "2020-01-01T00:00:00Z".into(),
        };
        let bundle_relinked = enrich_bundle_for_ui(
            db.journal_bundle_as_of("2026-07-10").unwrap(),
            &wh,
            &[older_ts_newer_rev_method, unpinned_method],
            None,
        );
        assert!(
            !bundle_relinked.stale_entries.contains_key(&edited.id),
            "re-linking method v2 and unpinned rev=0 references must not remain stale"
        );

        // Short ticker "A" and short tag "ai" must NOT falsely match "AAPL retail valuation".
        let unrelated_rule = crate::methods::Method {
            id: "r-aapl-retail".into(),
            revision: 1,
            kind: crate::methods::Kind::Rule,
            title: "AAPL retail".into(),
            body: "Check AAPL retail".into(),
            group: String::new(),
            tags: vec![],
            scope: "AAPL retail valuation".into(),
            quote: String::new(),
            enabled: true,
            constraints: None,
            clauses: vec![],
            updated_at: "2099-01-01T00:00:00Z".into(),
        };
        let bundle_isolated = enrich_bundle_for_ui(
            db.journal_bundle_as_of("2026-07-10").unwrap(),
            &wh,
            &[unrelated_rule],
            None,
        );
        assert!(
            !bundle_isolated.stale_entries.contains_key(&edited.id),
            "short symbol 'A' and tag 'ai' must not match 'AAPL retail valuation'"
        );

        let matching_rule = crate::methods::Method {
            id: "r-a-exact".into(),
            revision: 1,
            kind: crate::methods::Kind::Rule,
            title: "Agilent / AI".into(),
            body: "Check A and AI".into(),
            group: String::new(),
            tags: vec![],
            scope: "A / AI".into(),
            quote: String::new(),
            enabled: true,
            constraints: None,
            clauses: vec![],
            updated_at: "2099-01-01T00:00:00Z".into(),
        };
        let bundle_matched = enrich_bundle_for_ui(
            db.journal_bundle_as_of("2026-07-10").unwrap(),
            &wh,
            &[matching_rule],
            None,
        );
        assert!(bundle_matched
            .stale_entries
            .get(&edited.id)
            .is_some_and(|s| s.reasons.contains(&StalenessReason::MethodUpdated)));

        // Cross-source permission scoping: disabling sec, financials, and price sources suppresses
        // NewFiling and PriceMove evidence from cached tables.
        let restricted = enrich_bundle_for_journal_tool(
            db.journal_bundle_as_of("2026-02-10").unwrap(),
            &wh,
            &[],
            None,
            &JournalEnrichScope {
                allow_portfolio: false,
                allow_sec: false,
                allow_financials: false,
                allowed_price_sources: Some(Vec::new()),
            },
        );
        assert!(
            !restricted.stale_entries.contains_key(&nvda.id),
            "disabled sec/financials/prices must not emit NewFiling or PriceMove for NVDA"
        );
        let stooq_only = enrich_bundle_for_journal_tool(
            db.journal_bundle_as_of("2026-02-10").unwrap(),
            &wh,
            &[],
            None,
            &JournalEnrichScope {
                allow_portfolio: false,
                allow_sec: true,
                allow_financials: false,
                allowed_price_sources: Some(vec!["stooq"]),
            },
        );
        let nvda_sec_only = stooq_only
            .stale_entries
            .get(&nvda.id)
            .expect("SEC enabled should still detect NewFiling");
        assert!(nvda_sec_only.reasons.contains(&StalenessReason::NewFiling));
        assert!(
            !nvda_sec_only.reasons.contains(&StalenessReason::PriceMove),
            "yahoo-sourced close must not trigger PriceMove when only stooq is enabled"
        );
    }
}
