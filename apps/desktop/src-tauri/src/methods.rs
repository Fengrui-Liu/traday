use crate::{
    store::Store,
    tools::{
        context::{propose_method_spec, read_research_methods_spec, ReadMethodsArgs},
        i18n_err, parse_validated, ToolSpec,
    },
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Profile,
    Rule,
    Experience,
}

#[derive(
    Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS,
)]
#[serde(rename_all = "lowercase")]
pub enum ConstraintMode {
    #[default]
    None,
    Guidance,
    Strict,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum PolicyScope {
    Group,
    Portfolio,
    Research,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum PolicyOp {
    Lte,
    Gte,
    Between,
    Require,
}

/// Strongly-typed metric for declarative `PolicyClause` rules, kept strictly orthogonal to
/// `PortfolioConstraints` (position weight bounds, holdings/new/adjusted counts, turnover, cash).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
pub enum PolicyMetric {
    #[serde(rename = "group.weight_pct")]
    GroupWeightPct,
    #[serde(rename = "group.count")]
    GroupCount,
    #[serde(rename = "portfolio.ewma_volatility_pct")]
    PortfolioEwmaVolatilityPct,
    #[serde(rename = "research.require_claim")]
    ResearchRequireClaim,
}

impl PolicyMetric {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GroupWeightPct => "group.weight_pct",
            Self::GroupCount => "group.count",
            Self::PortfolioEwmaVolatilityPct => "portfolio.ewma_volatility_pct",
            Self::ResearchRequireClaim => "research.require_claim",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum GroupFilterKey {
    Market,
    AssetClass,
    Currency,
    Symbol,
}

impl GroupFilterKey {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Market => "market",
            Self::AssetClass => "asset_class",
            Self::Currency => "currency",
            Self::Symbol => "symbol",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum RequiredClaimKind {
    Distribution,
    #[serde(rename = "distribution_prob_100", alias = "distribution:prob_100")]
    DistributionProb100,
    #[serde(alias = "condition:invalidation")]
    ConditionInvalidation,
    #[serde(alias = "condition:entry_limit")]
    ConditionEntryLimit,
    #[serde(alias = "argument:bull")]
    ArgumentBull,
    #[serde(alias = "argument:bear")]
    ArgumentBear,
}

impl RequiredClaimKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Distribution => "distribution",
            Self::DistributionProb100 => "distribution_prob_100",
            Self::ConditionInvalidation => "condition_invalidation",
            Self::ConditionEntryLimit => "condition_entry_limit",
            Self::ArgumentBull => "argument_bull",
            Self::ArgumentBear => "argument_bear",
        }
    }
}

/// Composable declarative policy rule evaluated deterministically in Rust.
/// Saved `strict` clauses can never be waived or loosened by agent arguments.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PolicyClause {
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    #[schemars(length(min = 1, max = 120))]
    pub label: String,
    #[serde(default)]
    pub enforcement: ConstraintMode,
    pub scope: PolicyScope,
    pub metric: PolicyMetric,
    pub op: PolicyOp,
    #[serde(default)]
    pub threshold: Option<f64>,
    #[serde(default)]
    pub threshold_max: Option<f64>,
    #[serde(default)]
    pub filter_key: Option<GroupFilterKey>,
    #[serde(default)]
    #[schemars(length(max = 64))]
    pub filter_value: Option<String>,
    #[serde(default)]
    pub required_claim_kind: Option<RequiredClaimKind>,
}

impl PolicyClause {
    pub fn normalize_and_validate(&mut self) -> Result<()> {
        self.id = self.id.trim().to_owned();
        self.label = self.label.trim().to_owned();
        self.filter_value = self
            .filter_value
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        check(&self.id, 64, true)?;
        check(&self.label, 120, true)?;

        let metric_ok = matches!(
            (self.scope, self.metric),
            (
                PolicyScope::Group,
                PolicyMetric::GroupWeightPct | PolicyMetric::GroupCount
            ) | (
                PolicyScope::Portfolio,
                PolicyMetric::PortfolioEwmaVolatilityPct
            ) | (PolicyScope::Research, PolicyMetric::ResearchRequireClaim)
        );
        if !metric_ok {
            return Err(i18n_err(
                "error.policyInvalidMetric",
                json!({"metric": self.metric.as_str()}),
            ));
        }

        match self.scope {
            PolicyScope::Group => {
                if self.filter_key.is_none() || self.filter_value.is_none() {
                    return Err("error.policyGroupFilterRequired".into());
                }
                self.required_claim_kind = None;
            }
            PolicyScope::Portfolio => {
                self.filter_key = None;
                self.filter_value = None;
                self.required_claim_kind = None;
            }
            PolicyScope::Research => {
                if self.op != PolicyOp::Require {
                    return Err("error.policyResearchOpInvalid".into());
                }
                if self.required_claim_kind.is_none() {
                    return Err("error.policyResearchClaimRequired".into());
                }
                self.threshold = None;
                self.threshold_max = None;
                self.filter_key = None;
                self.filter_value = None;
                return Ok(());
            }
        }

        if self.op == PolicyOp::Require {
            return Err("error.policyNumericOpRequired".into());
        }
        let is_count = self.metric == PolicyMetric::GroupCount;
        let max_bound = match self.metric {
            PolicyMetric::GroupCount => 500.0,
            PolicyMetric::PortfolioEwmaVolatilityPct => 300.0,
            PolicyMetric::GroupWeightPct | PolicyMetric::ResearchRequireClaim => 100.0,
        };
        let lo = self.threshold.ok_or("error.policyThresholdRequired")?;
        if !lo.is_finite() || !(0.0..=max_bound).contains(&lo) {
            return Err(if is_count {
                "error.methodConstraintCountRange".into()
            } else {
                "error.methodConstraintPctRange".into()
            });
        }
        match self.op {
            PolicyOp::Lte | PolicyOp::Gte => {
                if self.threshold_max.is_some() {
                    return Err("error.policyThresholdMaxUnexpected".into());
                }
            }
            PolicyOp::Between => {
                let hi = self.threshold_max.ok_or("error.policyThresholdRequired")?;
                if !hi.is_finite() || !(0.0..=max_bound).contains(&hi) || lo > hi {
                    return Err("error.methodConstraintMinMax".into());
                }
            }
            PolicyOp::Require => unreachable!(),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PortfolioConstraints {
    #[serde(default)]
    pub mode: ConstraintMode,
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 100.0))]
    pub min_cash_weight_pct: Option<f64>,
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 100.0))]
    pub min_position_weight_pct: Option<f64>,
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 100.0))]
    pub max_position_weight_pct: Option<f64>,
    #[serde(default)]
    #[schemars(range(max = 500))]
    pub max_holdings: Option<u32>,
    #[serde(default)]
    #[schemars(range(max = 500))]
    pub max_new_positions: Option<u32>,
    #[serde(default)]
    #[schemars(range(max = 500))]
    pub max_adjusted_positions: Option<u32>,
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 100.0))]
    pub max_one_way_turnover_pct: Option<f64>,
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 100.0))]
    pub max_weight_change_pct_points: Option<f64>,
}

impl PortfolioConstraints {
    pub fn has_any_limit(&self) -> bool {
        self.min_cash_weight_pct.is_some()
            || self.min_position_weight_pct.is_some()
            || self.max_position_weight_pct.is_some()
            || self.max_holdings.is_some()
            || self.max_new_positions.is_some()
            || self.max_adjusted_positions.is_some()
            || self.max_one_way_turnover_pct.is_some()
            || self.max_weight_change_pct_points.is_some()
    }

    pub fn validate(&self) -> Result<()> {
        for v in [
            self.min_cash_weight_pct,
            self.min_position_weight_pct,
            self.max_position_weight_pct,
            self.max_one_way_turnover_pct,
            self.max_weight_change_pct_points,
        ]
        .into_iter()
        .flatten()
        {
            if !v.is_finite() || !(0.0..=100.0).contains(&v) {
                return Err("error.methodConstraintPctRange".into());
            }
        }
        for v in [
            self.max_holdings,
            self.max_new_positions,
            self.max_adjusted_positions,
        ]
        .into_iter()
        .flatten()
        {
            if v > 500 {
                return Err("error.methodConstraintCountRange".into());
            }
        }
        if let (Some(min_w), Some(max_w)) =
            (self.min_position_weight_pct, self.max_position_weight_pct)
        {
            if min_w > max_w {
                return Err("error.methodConstraintMinMax".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct EnabledPolicyBundle {
    pub constraints: Vec<PortfolioConstraints>,
    pub clauses: Vec<PolicyClause>,
    pub revisions: Vec<(String, i64)>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Debug, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct Method {
    pub id: String,
    pub revision: i64,
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub group: String,
    pub tags: Vec<String>,
    pub scope: String,
    pub quote: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constraints: Option<PortfolioConstraints>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clauses: Vec<PolicyClause>,
    pub updated_at: String,
}

fn check(text: &str, limit: usize, required: bool) -> Result<()> {
    if (required && text.trim().is_empty()) || text.chars().count() > limit || text.contains('\0') {
        return Err(i18n_err("error.methodTextInvalid", json!({"limit": limit})));
    }
    Ok(())
}

fn db(_: rusqlite::Error) -> String {
    "error.methodDb".into()
}
fn decode(document: String) -> Result<Method> {
    serde_json::from_str(&document).map_err(|_| "error.methodCorrupt".into())
}
const CHANGED: &str = "error.methodChanged";

fn current(conn: &Connection, id: &str) -> Result<Option<Method>> {
    conn.query_row(
        "SELECT document FROM method_versions WHERE id=?1 ORDER BY revision DESC LIMIT 1",
        [id],
        |r| r.get(0),
    )
    .optional()
    .map_err(db)?
    .map(decode)
    .transpose()
}

fn methods_with_conn(conn: &Connection, history: Option<&str>) -> Result<Vec<Method>> {
    let query = if history.is_some() {
        "SELECT document FROM method_versions WHERE id=?1 ORDER BY revision DESC"
    } else {
        "SELECT document FROM method_versions AS v
         WHERE revision=(SELECT max(revision) FROM method_versions WHERE id=v.id)
         ORDER BY rowid DESC"
    };
    let mut stmt = conn.prepare(query).map_err(db)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(history), |r| {
            r.get::<_, String>(0)
        })
        .map_err(db)?;
    rows.map(|row| decode(row.map_err(db)?)).collect()
}

pub(crate) fn enabled_policy_bundle_with_conn(conn: &Connection) -> Result<EnabledPolicyBundle> {
    let mut bundle = EnabledPolicyBundle::default();
    for m in methods_with_conn(conn, None)? {
        if !m.enabled {
            continue;
        }
        let mut contributes = false;
        if m.kind == Kind::Profile {
            if let Some(c) = m.constraints {
                if c.mode != ConstraintMode::None && c.has_any_limit() {
                    bundle.constraints.push(c);
                    contributes = true;
                }
            }
        }
        for clause in m.clauses {
            if clause.enforcement != ConstraintMode::None {
                bundle.clauses.push(clause);
                contributes = true;
            }
        }
        if contributes {
            bundle.revisions.push((m.id, m.revision));
        }
    }
    bundle.revisions.sort();
    Ok(bundle)
}

impl Store {
    pub fn methods(&self, history: Option<&str>) -> Result<Vec<Method>> {
        let conn = self.conn()?;
        methods_with_conn(&conn, history)
    }

    pub fn profile_constraints(&self) -> Result<Option<PortfolioConstraints>> {
        for m in self.methods(None)? {
            if m.kind == Kind::Profile && m.enabled && m.constraints.is_some() {
                return Ok(m.constraints);
            }
        }
        Ok(None)
    }

    /// Returns all active portfolio constraints and declarative policy clauses across enabled
    /// profiles and rules, plus sorted `(id, revision)` pairs for deterministic staleness hashing.
    pub fn enabled_policy_bundle(&self) -> Result<EnabledPolicyBundle> {
        let conn = self.conn()?;
        enabled_policy_bundle_with_conn(&conn)
    }

    pub fn method_exists(&self, id: &str, revision: i64) -> Result<bool> {
        let conn = self.conn()?;
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM method_versions WHERE id=?1 AND revision=?2)",
            params![id, revision],
            |r| r.get(0),
        )
        .map_err(db)
    }

    pub fn change_method(&self, mut item: Method, remove: bool) -> Result<Option<Method>> {
        Uuid::parse_str(&item.id).map_err(|_| "error.methodInvalidId")?;
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(db)?;
        let old = current(&tx, &item.id)?;
        if old.as_ref().map_or(0, |m| m.revision) != item.revision
            || old.as_ref().is_some_and(|m| m.kind != item.kind)
        {
            return Err(CHANGED.into());
        }
        if remove {
            if old.is_none() {
                return Err(CHANGED.into());
            }
            if crate::links::has_links_for_conn(&tx, crate::links::EntityKind::Method, &item.id)? {
                return Err("error.methodDeleteBlockedByLinks".into());
            }
            tx.execute("DELETE FROM method_versions WHERE id=?1", [&item.id])
                .map_err(db)?;
            tx.commit().map_err(db)?;
            return Ok(None);
        }
        item.title = item.title.trim().to_owned();
        item.body = item.body.trim().to_owned();
        item.group = item.group.trim().to_owned();
        item.scope = item.scope.trim().to_owned();
        if item.kind == Kind::Profile {
            if item.title.is_empty() {
                item.title = "投资画像".into();
            }
            if let Some(ref c) = item.constraints {
                c.validate()?;
                if c.mode == ConstraintMode::None && !c.has_any_limit() {
                    item.constraints = None;
                }
            }
        } else {
            item.constraints = None;
        }
        if item.clauses.len() > 16 {
            return Err("error.policyTooManyClauses".into());
        }
        let mut seen_clause_ids = std::collections::BTreeSet::new();
        for clause in &mut item.clauses {
            clause.normalize_and_validate()?;
            if !seen_clause_ids.insert(clause.id.clone()) {
                return Err("error.policyDuplicateClauseId".into());
            }
        }
        check(&item.title, 80, true)?;
        check(&item.body, 6000, true)?;
        check(&item.group, 40, false)?;
        check(&item.scope, 180, false)?;
        check(&item.quote, 800, false)?;
        if item.tags.len() > 12 {
            return Err("error.methodTooManyTags".into());
        }
        for tag in &item.tags {
            check(tag, 24, true)?;
        }
        item.revision += 1;
        item.updated_at = Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO method_versions(id,revision,document) VALUES(?1,?2,?3)",
            params![
                item.id,
                item.revision,
                serde_json::to_string(&item).map_err(|_| "error.methodSerialize")?
            ],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(Some(item))
    }
}

// A proposal has no authority to write, enable or choose an existing record.
#[derive(Deserialize, Serialize, JsonSchema, Clone, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct Suggestion {
    kind: Kind,
    #[schemars(length(min = 1, max = 80))]
    title: String,
    #[schemars(length(min = 1, max = 6000))]
    body: String,
    #[schemars(length(min = 1, max = 800))]
    quote: String,
    #[schemars(length(max = 180))]
    scope: String,
}
impl Suggestion {
    fn check(&self) -> Result<()> {
        check(&self.title, 80, true)?;
        check(&self.body, 6000, true)?;
        check(&self.quote, 800, true)?;
        check(&self.scope, 180, false)
    }
}
#[derive(Deserialize)]
pub struct Reference {
    id: String,
    revision: i64,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Research {
    enabled: bool,
    suggest: bool,
    reference: Option<Reference>,
    draft: Option<Suggestion>,
    #[serde(skip)]
    available: Vec<Value>,
    #[serde(skip)]
    selected: Option<Value>,
}

pub(crate) fn method_tool_view(m: &Method) -> Value {
    // Never send source quotes, unrelated versions or disabled items through a tool.
    let mut view = json!({
        "id": m.id,
        "kind": m.kind,
        "title": m.title,
        "body": m.body,
        "scope": m.scope,
        "group": m.group,
        "tags": m.tags,
        "revision": m.revision
    });
    if let Some(ref c) = m.constraints {
        view["constraints"] = json!(c);
    }
    if !m.clauses.is_empty() {
        view["clauses"] = json!(m.clauses);
    }
    view
}

pub(crate) fn read_enabled_methods_page(store: &Store, args: Value) -> Result<Value> {
    let ReadMethodsArgs { offset } = parse_validated(args)?;
    let available: Vec<Value> = store
        .methods(None)?
        .into_iter()
        .filter(|m| m.enabled)
        .map(|m| method_tool_view(&m))
        .collect();
    if available.is_empty() && offset == 0 {
        return Ok(json!({ "methods": [], "nextOffset": Value::Null }));
    }
    if offset >= available.len() {
        return Err("error.methodNoMore".into());
    }
    let mut end = offset;
    let mut size = 0;
    for item in &available[offset..] {
        size += item.to_string().len();
        if end > offset && size > 48000 {
            break;
        }
        end += 1;
    }
    Ok(json!({
        "methods": &available[offset..end],
        "nextOffset": (end < available.len()).then_some(end),
    }))
}

impl Research {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn prepare(&mut self, store: &Store) -> Result<()> {
        if let Some(ref draft) = self.draft {
            draft.check()?;
        }
        if !self.enabled && self.reference.is_none() {
            return Ok(());
        }
        for m in store.methods(None)? {
            let view = method_tool_view(&m);
            if self
                .reference
                .as_ref()
                .is_some_and(|r| r.id == m.id && r.revision == m.revision)
            {
                self.selected = Some(view);
            } else if self.enabled && m.enabled {
                self.available.push(view);
            }
        }
        if self.reference.is_some() && self.selected.is_none() {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub fn input(&self) -> Value {
        json!({"reference":self.selected,"previousDraft":self.draft})
    }
    pub fn tools(&self) -> Vec<ToolSpec> {
        self.definitions(false)
    }
    pub fn registration(&self) -> Vec<ToolSpec> {
        self.definitions(true)
    }
    fn definitions(&self, register: bool) -> Vec<ToolSpec> {
        let mut tools = vec![];
        if self.suggest || register {
            tools.push(propose_method_spec());
        }
        if !self.available.is_empty() || register && self.enabled {
            tools.push(read_research_methods_spec());
        }
        tools
    }
    pub fn read(&self, args: Value) -> Result<Value> {
        let ReadMethodsArgs { offset } = parse_validated(args)?;
        if offset >= self.available.len() {
            return Err("error.methodNoMore".into());
        }
        let mut end = offset;
        let mut size = 0;
        for item in &self.available[offset..] {
            size += item.to_string().len();
            if end > offset && size > 48000 {
                break;
            }
            end += 1;
        }
        Ok(
            json!({"methods":&self.available[offset..end],"nextOffset":(end<self.available.len()).then_some(end)}),
        )
    }
    pub fn proposal(&self, args: Value, question: &str) -> Result<Suggestion> {
        if !self.suggest {
            return Err("error.methodSuggestDisabled".into());
        }
        let mut draft: Suggestion = parse_validated(args)?;
        draft.check()?;
        if !question.contains(&draft.quote) {
            return Err("error.methodQuoteMismatch".into());
        }
        if draft.kind == Kind::Profile {
            draft.title = "投资画像".into();
            draft.scope.clear();
        }
        Ok(draft)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;
    use std::path::Path;
    fn item(kind: Kind) -> Method {
        Method {
            id: Uuid::new_v4().to_string(),
            revision: 0,
            title: "检查".into(),
            kind,
            body: "核对收入与现金流".into(),
            enabled: false,
            scope: String::new(),
            group: String::new(),
            tags: vec![],
            quote: "未授权发送的原话".into(),
            constraints: None,
            clauses: vec![],
            updated_at: String::new(),
        }
    }
    fn save(s: &Store, m: Method) -> Method {
        s.change_method(m, false).unwrap().unwrap()
    }

    #[test]
    fn independent_history_and_conflicts() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let first = save(&db, item(Kind::Rule));
        let mut next = first.clone();
        next.body = "增加回款核查".into();
        let second = save(&db, next);
        assert!(db.change_method(first.clone(), true).is_err());
        assert!(db.change_method(first.clone(), false).is_err());
        assert_eq!(
            db.methods(Some(&first.id)).unwrap(),
            vec![second.clone(), first]
        );
        assert_eq!(db.methods(None).unwrap(), vec![second.clone()]);
        assert_eq!(db.load().unwrap()["revision"], 0);
        db.change_method(second.clone(), true).unwrap();
        assert!(db.methods(Some(&second.id)).unwrap().is_empty());
    }

    #[test]
    fn multi_profile_policy_clauses_and_no_empty_records() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let mut profile = item(Kind::Profile);
        profile.title = "核心长线".into();
        let mut profile = save(&db, profile);
        let mut second_profile = item(Kind::Profile);
        second_profile.title = "事件波段".into();
        let saved_second = save(&db, second_profile);
        assert_eq!(saved_second.title, "事件波段");

        profile.body = " \t\n ".into();
        assert!(db.change_method(profile, false).is_err());
        let mut change = item(Kind::Rule);
        change.tags = vec!["foo".into(); 13];
        assert!(db.change_method(change, false).is_err());

        // Valid PolicyClauses (Portfolio + Group + Research) persist and appear in enabled_policy_bundle
        let mut rule = item(Kind::Rule);
        rule.enabled = true;
        rule.clauses = vec![
            PolicyClause {
                id: "max-vol".into(),
                label: "组合年化波动率不超过 25%".into(),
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
                id: "hk-count".into(),
                label: "港股持仓数量不超过 5 只".into(),
                enforcement: ConstraintMode::Guidance,
                scope: PolicyScope::Group,
                metric: PolicyMetric::GroupCount,
                op: PolicyOp::Lte,
                threshold: Some(5.0),
                threshold_max: None,
                filter_key: Some(GroupFilterKey::Market),
                filter_value: Some("HK".into()),
                required_claim_kind: None,
            },
            PolicyClause {
                id: "req-invalidation".into(),
                label: "每只持仓必须记录证伪条件".into(),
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
        let saved_rule = save(&db, rule);
        assert_eq!(saved_rule.clauses.len(), 3);
        let bundle = db.enabled_policy_bundle().unwrap();
        assert_eq!(bundle.clauses.len(), 3);

        // Scope/metric mismatch on PolicyClause rejected
        let mut bad_rule = item(Kind::Rule);
        bad_rule.clauses = vec![PolicyClause {
            id: "bad".into(),
            label: "bad".into(),
            enforcement: ConstraintMode::Strict,
            scope: PolicyScope::Portfolio,
            metric: PolicyMetric::GroupWeightPct,
            op: PolicyOp::Lte,
            threshold: Some(10.0),
            threshold_max: None,
            filter_key: None,
            filter_value: None,
            required_claim_kind: None,
        }];
        assert!(db.change_method(bad_rule, false).is_err());
    }

    #[test]
    fn context_never_sends_source_quotes_and_checks_reference_version() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let disabled = save(&db, item(Kind::Experience));
        let mut m = item(Kind::Rule);
        m.enabled = true;
        m.body = "已启用的规则".into();
        save(&db, m);
        let mut research = Research::default();
        research.prepare(&db).unwrap();
        assert!(research.read(json!({})).is_err());
        assert!(research.tools().is_empty());
        let mut allowed = Research {
            enabled: true,
            ..Default::default()
        };
        allowed.prepare(&db).unwrap();
        let page = allowed.read(json!({})).unwrap();
        assert_eq!(page["methods"].as_array().unwrap().len(), 1);
        assert_eq!(page["methods"][0]["body"], "已启用的规则");
        assert!(page["methods"][0].get("quote").is_none());
        assert!(allowed.read(json!({"caller":"dashboard"})).is_err());
        let mut explicit = Research {
            reference: Some(Reference {
                id: disabled.id.clone(),
                revision: 1,
            }),
            ..Default::default()
        };
        explicit.prepare(&db).unwrap();
        assert_eq!(explicit.input()["reference"]["body"], disabled.body);
        assert!(explicit.input()["reference"].get("quote").is_none());
        save(&db, disabled);
        let mut stale = Research {
            reference: explicit.reference,
            ..Default::default()
        };
        assert!(stale.prepare(&db).is_err());
    }

    #[test]
    fn proposal_requires_exact_words_and_cannot_activate() {
        let args = json!({"kind":"experience","title":"核对库存","scope":"制造业","body":"比较库存与收入","quote":"我要核对库存"});
        let question = "以后我要核对库存。";
        assert!(Research::default()
            .proposal(args.clone(), question)
            .is_err());
        let allowed = Research {
            suggest: true,
            ..Default::default()
        };
        let schema = &allowed.tools()[0].parameters;
        assert!(!schema.to_string().contains("$ref"));
        assert_eq!(
            schema["properties"]["kind"]["enum"],
            json!(["profile", "rule", "experience"])
        );
        assert!(allowed.proposal(args.clone(), question).is_ok());
        assert!(allowed.proposal(args.clone(), "没有这句原话").is_err());
        let mut forged = args;
        forged["enabled"] = json!(true);
        assert!(allowed.proposal(forged, question).is_err());
    }

    #[test]
    fn profile_constraints_validate_and_expose_only_on_enabled_profile() {
        let db = store::open(Path::new(":memory:")).unwrap();
        let mut profile = item(Kind::Profile);
        profile.enabled = true;
        profile.constraints = Some(PortfolioConstraints {
            mode: ConstraintMode::Strict,
            min_cash_weight_pct: Some(10.0),
            min_position_weight_pct: Some(5.0),
            max_position_weight_pct: Some(25.0),
            max_holdings: Some(12),
            max_new_positions: Some(2),
            max_adjusted_positions: Some(4),
            max_one_way_turnover_pct: Some(20.0),
            max_weight_change_pct_points: Some(10.0),
        });
        let saved = save(&db, profile);
        assert_eq!(db.profile_constraints().unwrap(), saved.constraints);

        // Min > Max is rejected.
        let mut invalid = saved.clone();
        invalid.constraints = Some(PortfolioConstraints {
            mode: ConstraintMode::Strict,
            min_position_weight_pct: Some(30.0),
            max_position_weight_pct: Some(20.0),
            ..Default::default()
        });
        assert!(db.change_method(invalid, false).is_err());

        // Non-profile methods strip constraints cleanly.
        let mut rule = item(Kind::Rule);
        rule.constraints = saved.constraints.clone();
        let saved_rule = save(&db, rule);
        assert!(saved_rule.constraints.is_none());
    }
}
