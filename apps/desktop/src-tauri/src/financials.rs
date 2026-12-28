//! AI-analyzed company financials warehouse: 33 preset accounting & guidance fields,
//! dynamic industry KPIs, automated unit/accounting guardrails, SEC XBRL cross-check,
//! Point-in-Time views, and atomic one-click batch undo.
use crate::{
    model::Result,
    sources::Sources,
    tools::{ConnectionSource, SourceTool, SHARED},
    warehouse::Warehouse,
};
use chrono::{NaiveDate, Utc};
use rusqlite::{named_params, params, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Single source of truth for public columns exposed by `company_financials`
/// (shared with `warehouse::query::PIT_VIEWS`; excludes internal `batch_id`).
pub(crate) const PUBLIC_FINANCIAL_COLUMNS: &[&str] = &[
    "symbol",
    "fiscal_year",
    "fiscal_period",
    "basis",
    "period_start",
    "period_end",
    "filed_date",
    "currency",
    "form",
    "revenue",
    "cost_of_revenue",
    "gross_profit",
    "r_and_d",
    "sga",
    "operating_income",
    "ebitda",
    "net_income",
    "eps_basic",
    "eps_diluted",
    "sbc",
    "operating_cash_flow",
    "capex",
    "free_cash_flow",
    "share_buybacks",
    "dividends_paid",
    "cash_and_short_term_investments",
    "total_debt",
    "accounts_receivable",
    "inventory",
    "deferred_revenue",
    "total_assets",
    "total_liabilities",
    "stockholders_equity",
    "shares_diluted",
    "gross_margin_pct",
    "operating_margin_pct",
    "net_margin_pct",
    "fcf_margin_pct",
    "guidance_revenue_low",
    "guidance_revenue_high",
    "guidance_eps_low",
    "guidance_eps_high",
    "accession",
    "source_url",
    "source_type",
    "reported_by",
    "verification",
    "notes",
    "observed_at",
];

const FINANCIAL_NUMERIC_COLUMNS: &[&str] = &[
    "revenue",
    "cost_of_revenue",
    "gross_profit",
    "r_and_d",
    "sga",
    "operating_income",
    "ebitda",
    "net_income",
    "eps_basic",
    "eps_diluted",
    "sbc",
    "operating_cash_flow",
    "capex",
    "free_cash_flow",
    "share_buybacks",
    "dividends_paid",
    "cash_and_short_term_investments",
    "total_debt",
    "accounts_receivable",
    "inventory",
    "deferred_revenue",
    "total_assets",
    "total_liabilities",
    "stockholders_equity",
    "shares_diluted",
    "gross_margin_pct",
    "operating_margin_pct",
    "net_margin_pct",
    "fcf_margin_pct",
    "guidance_revenue_low",
    "guidance_revenue_high",
    "guidance_eps_low",
    "guidance_eps_high",
];

const FINANCIAL_PROVENANCE_COLUMNS: &[&str] = &[
    "accession",
    "source_url",
    "source_type",
    "reported_by",
    "verification",
    "notes",
    "observed_at",
];

/// Single source of truth for public columns exposed by `company_financial_metrics`
/// (shared with `warehouse::query::PIT_VIEWS`; excludes internal `batch_id`).
pub(crate) const PUBLIC_METRIC_COLUMNS: &[&str] = &[
    "symbol",
    "fiscal_year",
    "fiscal_period",
    "basis",
    "metric_key",
    "filed_date",
    "metric_label",
    "metric_group",
    "value",
    "unit",
    "source_url",
    "note",
    "observed_at",
];

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, Default)]
#[serde(rename_all = "lowercase")]
pub enum AmountUnit {
    #[default]
    Ones,
    Thousands,
    Millions,
    Billions,
}

impl AmountUnit {
    fn multiplier(self) -> f64 {
        match self {
            Self::Ones => 1.0,
            Self::Thousands => 1_000.0,
            Self::Millions => 1_000_000.0,
            Self::Billions => 1_000_000_000.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, Default)]
#[serde(rename_all = "lowercase")]
pub enum SharesUnit {
    #[default]
    Ones,
    Thousands,
    Millions,
}

impl SharesUnit {
    fn multiplier(self) -> f64 {
        match self {
            Self::Ones => 1.0,
            Self::Thousands => 1_000.0,
            Self::Millions => 1_000_000.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum Basis {
    #[serde(rename = "GAAP")]
    Gaap,
    #[serde(rename = "Non-GAAP")]
    NonGaap,
    #[serde(rename = "IFRS")]
    Ifrs,
}

impl Basis {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gaap => "GAAP",
            Self::NonGaap => "Non-GAAP",
            Self::Ifrs => "IFRS",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum FiscalPeriod {
    Q1,
    Q2,
    Q3,
    Q4,
    FY,
}

impl FiscalPeriod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Q1 => "Q1",
            Self::Q2 => "Q2",
            Self::Q3 => "Q3",
            Self::Q4 => "Q4",
            Self::FY => "FY",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceType {
    SecXbrl,
    SecFiling,
    EarningsRelease,
    InvestorPresentation,
    WebVerified,
}

impl SourceType {
    fn as_str(self) -> &'static str {
        match self {
            Self::SecXbrl => "sec_xbrl",
            Self::SecFiling => "sec_filing",
            Self::EarningsRelease => "earnings_release",
            Self::InvestorPresentation => "investor_presentation",
            Self::WebVerified => "web_verified",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtraMetricInput {
    #[schemars(length(min = 1, max = 64))]
    pub key: String,
    #[schemars(length(min = 1, max = 96))]
    pub label: String,
    #[serde(default)]
    #[schemars(length(max = 48))]
    pub group: String,
    pub value: f64,
    #[serde(default)]
    #[schemars(length(max = 32))]
    pub unit: String,
    #[serde(default)]
    #[schemars(length(max = 240))]
    pub note: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinancialRecordInput {
    pub symbol: String,
    #[schemars(range(min = 1990, max = 2100))]
    pub fiscal_year: i64,
    pub fiscal_period: FiscalPeriod,
    #[serde(default)]
    pub period_start: Option<String>,
    pub period_end: String,
    pub filed_date: String,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default = "default_basis")]
    pub basis: Basis,
    #[serde(default)]
    pub form: String,
    #[serde(default)]
    pub amount_unit: AmountUnit,
    #[serde(default)]
    pub shares_unit: SharesUnit,

    // Income statement (11)
    #[serde(default)]
    pub revenue: Option<f64>,
    #[serde(default)]
    pub cost_of_revenue: Option<f64>,
    #[serde(default)]
    pub gross_profit: Option<f64>,
    #[serde(default)]
    pub r_and_d: Option<f64>,
    #[serde(default)]
    pub sga: Option<f64>,
    #[serde(default)]
    pub operating_income: Option<f64>,
    #[serde(default)]
    pub ebitda: Option<f64>,
    #[serde(default)]
    pub net_income: Option<f64>,
    #[serde(default)]
    pub eps_basic: Option<f64>,
    #[serde(default)]
    pub eps_diluted: Option<f64>,
    #[serde(default)]
    pub sbc: Option<f64>,

    // Cash flow & capital return (5)
    #[serde(default)]
    pub operating_cash_flow: Option<f64>,
    #[serde(default)]
    pub capex: Option<f64>,
    #[serde(default)]
    pub free_cash_flow: Option<f64>,
    #[serde(default)]
    pub share_buybacks: Option<f64>,
    #[serde(default)]
    pub dividends_paid: Option<f64>,

    // Balance sheet & cycle (9)
    #[serde(default)]
    pub cash_and_short_term_investments: Option<f64>,
    #[serde(default)]
    pub total_debt: Option<f64>,
    #[serde(default)]
    pub accounts_receivable: Option<f64>,
    #[serde(default)]
    pub inventory: Option<f64>,
    #[serde(default)]
    pub deferred_revenue: Option<f64>,
    #[serde(default)]
    pub total_assets: Option<f64>,
    #[serde(default)]
    pub total_liabilities: Option<f64>,
    #[serde(default)]
    pub stockholders_equity: Option<f64>,
    #[serde(default)]
    pub shares_diluted: Option<f64>,

    // Margins (4, auto-derived or cross-checked)
    #[serde(default)]
    pub gross_margin_pct: Option<f64>,
    #[serde(default)]
    pub operating_margin_pct: Option<f64>,
    #[serde(default)]
    pub net_margin_pct: Option<f64>,
    #[serde(default)]
    pub fcf_margin_pct: Option<f64>,

    // Next-period guidance (4)
    #[serde(default)]
    pub guidance_revenue_low: Option<f64>,
    #[serde(default)]
    pub guidance_revenue_high: Option<f64>,
    #[serde(default)]
    pub guidance_eps_low: Option<f64>,
    #[serde(default)]
    pub guidance_eps_high: Option<f64>,

    // Provenance
    #[serde(default)]
    pub accession: String,
    #[serde(default)]
    pub source_url: String,
    pub source_type: SourceType,
    #[serde(default)]
    pub notes: String,

    // Dynamic industry KPIs
    #[serde(default)]
    #[schemars(length(max = 24))]
    pub extra_metrics: Vec<ExtraMetricInput>,
}

fn default_currency() -> String {
    "USD".into()
}
fn default_basis() -> Basis {
    Basis::Gaap
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveBatchInput {
    #[schemars(length(min = 1, max = 8))]
    pub records: Vec<FinancialRecordInput>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredFinancial {
    symbol: String,
    fiscal_year: i64,
    fiscal_period: String,
    basis: String,
    period_start: Option<String>,
    period_end: String,
    filed_date: String,
    currency: String,
    form: String,
    revenue: Option<f64>,
    cost_of_revenue: Option<f64>,
    gross_profit: Option<f64>,
    r_and_d: Option<f64>,
    sga: Option<f64>,
    operating_income: Option<f64>,
    ebitda: Option<f64>,
    net_income: Option<f64>,
    eps_basic: Option<f64>,
    eps_diluted: Option<f64>,
    sbc: Option<f64>,
    operating_cash_flow: Option<f64>,
    capex: Option<f64>,
    free_cash_flow: Option<f64>,
    share_buybacks: Option<f64>,
    dividends_paid: Option<f64>,
    cash_and_short_term_investments: Option<f64>,
    total_debt: Option<f64>,
    accounts_receivable: Option<f64>,
    inventory: Option<f64>,
    deferred_revenue: Option<f64>,
    total_assets: Option<f64>,
    total_liabilities: Option<f64>,
    stockholders_equity: Option<f64>,
    shares_diluted: Option<f64>,
    gross_margin_pct: Option<f64>,
    operating_margin_pct: Option<f64>,
    net_margin_pct: Option<f64>,
    fcf_margin_pct: Option<f64>,
    guidance_revenue_low: Option<f64>,
    guidance_revenue_high: Option<f64>,
    guidance_eps_low: Option<f64>,
    guidance_eps_high: Option<f64>,
    accession: String,
    source_url: String,
    source_type: String,
    reported_by: String,
    verification: String,
    notes: String,
    batch_id: String,
    observed_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredMetric {
    symbol: String,
    fiscal_year: i64,
    fiscal_period: String,
    basis: String,
    metric_key: String,
    filed_date: String,
    metric_label: String,
    metric_group: String,
    value: f64,
    unit: String,
    source_url: String,
    note: String,
    batch_id: String,
    observed_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct FinancialKey {
    symbol: String,
    fiscal_year: i64,
    fiscal_period: String,
    basis: String,
    #[serde(default)]
    filed_date: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct MetricKey {
    symbol: String,
    fiscal_year: i64,
    fiscal_period: String,
    basis: String,
    metric_key: String,
    #[serde(default)]
    filed_date: String,
}

#[derive(Serialize, Deserialize)]
struct BatchSnapshot {
    prior_financials: Vec<StoredFinancial>,
    prior_metrics: Vec<StoredMetric>,
    #[serde(default)]
    written_financials: Vec<FinancialKey>,
    #[serde(default)]
    written_metrics: Vec<MetricKey>,
}

pub fn save_tool_definition() -> Value {
    json!({
        "name": "save_company_financials",
        "description": "将分析核实后的公司财报数据直接写入本地数据仓库（company_financials 预设宽表 + company_financial_metrics 动态行业指标表），供后续看板、SQL 查询、日记和回测零 Token 复用。支持一次提交 1 至 8 期财报。请务必通过 amountUnit 指定金额单位（如财报表头为 in millions 则传 millions），宿主会自动换算为标准原始币种数值并执行日期、量级连续性、现金流与利润率交叉校验；未披露的字段传 null，不得编造 0。",
        "parameters": crate::tools::parameters::<SaveBatchInput>(),
        "callers": ["agent"]
    })
}

#[derive(Deserialize, JsonSchema, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum PeriodFilter {
    #[default]
    Quarterly,
    Annual,
    All,
}

fn default_limit() -> usize {
    8
}
fn default_true() -> bool {
    true
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QueryFinancialsArgs {
    #[schemars(length(min = 1, max = 6))]
    symbols: Vec<String>,
    #[serde(default)]
    basis: Option<Basis>,
    #[serde(default)]
    period_type: PeriodFilter,
    #[serde(default = "default_limit")]
    #[schemars(range(min = 1, max = 24))]
    limit: usize,
    #[serde(default = "default_true")]
    include_metrics: bool,
}

pub fn source() -> ConnectionSource {
    ConnectionSource {
        id: "financials".into(),
        name: "公司财报库".into(),
        kind: "financials",
        external: true,
        summary: "本地结构化财报仓 · 33 项三表/指引预设字段 + 动态行业指标",
        probe: Value::Null,
        tools: vec![SourceTool::new(
            "company_financials",
            "读取已入仓的公司财报（含 33 项三表/现金流/指引预设字段及行业自定义指标 extraMetrics），严格按披露日 filed_date <= cutoff 过滤，支持 1 至 6 只美股/ADR 多期对比。",
            SHARED,
            json!({
                "asOf": "date",
                "rows": [{
                    "symbol": "string", "fiscal_year": "integer", "fiscal_period": "string",
                    "basis": "string", "period_end": "date", "filed_date": "date",
                    "currency": "string", "revenue": "number | null", "gross_profit": "number | null",
                    "operating_income": "number | null", "net_income": "number | null",
                    "eps_diluted": "number | null", "operating_cash_flow": "number | null",
                    "capex": "number | null", "free_cash_flow": "number | null",
                    "gross_margin_pct": "number | null", "operating_margin_pct": "number | null",
                    "net_margin_pct": "number | null", "fcf_margin_pct": "number | null",
                    "verification": "string"
                }]
            }),
            |ctx, args: QueryFinancialsArgs| {
                Box::pin(async move {
                    let mut tickers = Vec::new();
                    let mut seen = BTreeSet::new();
                    for raw in args.symbols {
                        let sym = Sources::validated_equity_symbol(raw.trim().replace('.', "-"))?;
                        if seen.insert(sym.clone()) {
                            tickers.push(sym);
                        }
                    }
                    if tickers.is_empty() || tickers.len() > 6 {
                        return Err("请提供 1 至 6 个不重复的股票代码".into());
                    }
                    let cutoff = if ctx.date.is_empty() {
                        Utc::now().date_naive().to_string()
                    } else {
                        NaiveDate::parse_from_str(ctx.date, "%Y-%m-%d")
                            .map_err(|_| "请选择有效的财报披露截止日")?
                            .to_string()
                    };
                    query_stored(
                        &ctx.sources.warehouse,
                        &tickers,
                        args.basis,
                        args.period_type,
                        args.limit.clamp(1, 24),
                        args.include_metrics,
                        &cutoff,
                    )
                })
            },
        )],
    }
}

fn finite(v: Option<f64>, field: &str) -> Result<Option<f64>> {
    match v {
        None => Ok(None),
        Some(n) if n.is_finite() => Ok(Some(n)),
        Some(_) => Err(format!("字段 {field} 包含非有限数值")),
    }
}

fn scale_opt(v: Option<f64>, mult: f64, field: &str) -> Result<Option<f64>> {
    Ok(finite(v, field)?.map(|n| n * mult))
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn check_or_derive_margin(
    provided: Option<f64>,
    num: Option<f64>,
    rev: Option<f64>,
    name: &str,
) -> Result<Option<f64>> {
    let provided = finite(provided, name)?;
    let computed = match (num, rev) {
        (Some(n), Some(r)) if r > 0.0 => Some(round2((n / r) * 100.0)),
        _ => None,
    };
    match (provided, computed) {
        (Some(p), Some(c)) if (p - c).abs() > 1.5 => Err(format!(
            "{name} 校验不一致：上报为 {p:.2}%，但按金额计算为 {c:.2}%，请核对分子/分母或 amountUnit 后重试"
        )),
        (Some(p), _) => Ok(Some(round2(p))),
        (None, Some(c)) => Ok(Some(c)),
        (None, None) => Ok(None),
    }
}

fn validate_metric_key(raw: &str) -> Result<String> {
    let key = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let ok = (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && key.as_bytes()[0].is_ascii_lowercase();
    if !ok {
        return Err(format!(
            "扩展指标 key 无效：{raw}（仅允许小写字母、数字和下划线，且以字母开头）"
        ));
    }
    Ok(key)
}

pub fn save_batch(warehouse: &Warehouse, args: Value, reported_by: &str) -> Result<Value> {
    let input: SaveBatchInput =
        serde_json::from_value(args).map_err(|e| format!("财报上报参数格式错误：{e}"))?;
    if input.records.is_empty() || input.records.len() > 8 {
        return Err("单次请提交 1 至 8 期财报记录".into());
    }
    let today = Utc::now().date_naive();
    let observed_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let batch_id = uuid::Uuid::new_v4().to_string();

    let mut prepared_rows: Vec<StoredFinancial> = Vec::with_capacity(input.records.len());
    let mut prepared_metrics: Vec<StoredMetric> = Vec::new();
    let mut seen_pks = BTreeSet::new();

    for rec in input.records {
        let symbol = Sources::validated_equity_symbol(rec.symbol.trim().replace('.', "-"))?;
        if !(1990..=2100).contains(&rec.fiscal_year) {
            return Err(format!(
                "{symbol} 的财年 fiscalYear 无效：{}",
                rec.fiscal_year
            ));
        }
        let period_end = NaiveDate::parse_from_str(rec.period_end.trim(), "%Y-%m-%d")
            .map_err(|_| format!("{symbol} 的 periodEnd 格式应为 YYYY-MM-DD"))?;
        let filed_date = NaiveDate::parse_from_str(rec.filed_date.trim(), "%Y-%m-%d")
            .map_err(|_| format!("{symbol} 的 filedDate 格式应为 YYYY-MM-DD"))?;
        if filed_date < period_end {
            return Err(format!(
                "{symbol} FY{} {} 的披露日 ({filed_date}) 早于财季结束日 ({period_end})",
                rec.fiscal_year,
                rec.fiscal_period.as_str()
            ));
        }
        if filed_date > today {
            return Err(format!(
                "{symbol} 的披露日 ({filed_date}) 不能晚于今天 ({today})"
            ));
        }
        let period_start = match rec
            .period_start
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(s) => {
                let d = NaiveDate::parse_from_str(s, "%Y-%m-%d")
                    .map_err(|_| format!("{symbol} 的 periodStart 格式应为 YYYY-MM-DD"))?;
                if d >= period_end {
                    return Err(format!("{symbol} 的 periodStart 必须早于 periodEnd"));
                }
                Some(d.to_string())
            }
            None => None,
        };
        let currency = rec.currency.trim().to_ascii_uppercase();
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(format!(
                "{symbol} 的币种 currency 须为 3 位字母代码（如 USD、TWD、EUR）"
            ));
        }
        let accession = rec.accession.trim().to_owned();
        let source_url = rec.source_url.trim().to_owned();
        let notes = rec.notes.trim().to_owned();
        if !source_url.is_empty()
            && !source_url.starts_with("https://")
            && !source_url.starts_with("http://")
        {
            return Err(format!("{symbol} 的 sourceUrl 必须为 http(s) 链接"));
        }
        if accession.is_empty() && source_url.is_empty() && notes.is_empty() {
            return Err(format!(
                "{symbol} FY{} {} 缺少溯源信息：请至少填写 accession、sourceUrl 或 notes",
                rec.fiscal_year,
                rec.fiscal_period.as_str()
            ));
        }
        let pk = (
            symbol.clone(),
            rec.fiscal_year,
            rec.fiscal_period.as_str().to_owned(),
            rec.basis.as_str().to_owned(),
        );
        if !seen_pks.insert(pk) {
            return Err(format!(
                "同批次包含重复期次：{symbol} FY{} {} ({})",
                rec.fiscal_year,
                rec.fiscal_period.as_str(),
                rec.basis.as_str()
            ));
        }

        let mult = rec.amount_unit.multiplier();
        let shares_mult = rec.shares_unit.multiplier();

        let revenue = scale_opt(rec.revenue, mult, "revenue")?;
        let cost_of_revenue = scale_opt(rec.cost_of_revenue, mult, "costOfRevenue")?;
        let gross_profit = scale_opt(rec.gross_profit, mult, "grossProfit")?;
        let r_and_d = scale_opt(rec.r_and_d, mult, "rAndD")?;
        let sga = scale_opt(rec.sga, mult, "sga")?;
        let operating_income = scale_opt(rec.operating_income, mult, "operatingIncome")?;
        let ebitda = scale_opt(rec.ebitda, mult, "ebitda")?;
        let net_income = scale_opt(rec.net_income, mult, "netIncome")?;
        let eps_basic = finite(rec.eps_basic, "epsBasic")?;
        let eps_diluted = finite(rec.eps_diluted, "epsDiluted")?;
        let sbc = scale_opt(rec.sbc, mult, "sbc")?;

        let operating_cash_flow = scale_opt(rec.operating_cash_flow, mult, "operatingCashFlow")?;
        // Normalize CapEx to positive outflow so FCF = OCF - CapEx stays consistent.
        let capex = scale_opt(rec.capex, mult, "capex")?.map(f64::abs);
        let free_cash_flow = match (
            scale_opt(rec.free_cash_flow, mult, "freeCashFlow")?,
            operating_cash_flow,
            capex,
        ) {
            (Some(fcf), Some(ocf), Some(cx)) => {
                let expected = ocf - cx;
                let tol = (ocf.abs() * 0.15).max(5_000_000.0);
                if (fcf - expected).abs() > tol {
                    return Err(format!(
                        "{symbol} FY{} {} 的自由现金流校验不一致：freeCashFlow={fcf:.0}，但 OCF({ocf:.0}) - CapEx({cx:.0}) = {expected:.0}，请核对符号或 amountUnit",
                        rec.fiscal_year,
                        rec.fiscal_period.as_str()
                    ));
                }
                Some(fcf)
            }
            (Some(fcf), _, _) => Some(fcf),
            (None, Some(ocf), Some(cx)) => Some(ocf - cx),
            (None, _, _) => None,
        };
        let share_buybacks = scale_opt(rec.share_buybacks, mult, "shareBuybacks")?.map(f64::abs);
        let dividends_paid = scale_opt(rec.dividends_paid, mult, "dividendsPaid")?.map(f64::abs);

        let cash_and_short_term_investments = scale_opt(
            rec.cash_and_short_term_investments,
            mult,
            "cashAndShortTermInvestments",
        )?;
        let total_debt = scale_opt(rec.total_debt, mult, "totalDebt")?;
        let accounts_receivable = scale_opt(rec.accounts_receivable, mult, "accountsReceivable")?;
        let inventory = scale_opt(rec.inventory, mult, "inventory")?;
        let deferred_revenue = scale_opt(rec.deferred_revenue, mult, "deferredRevenue")?;
        let total_assets = scale_opt(rec.total_assets, mult, "totalAssets")?;
        let total_liabilities = scale_opt(rec.total_liabilities, mult, "totalLiabilities")?;
        let stockholders_equity = scale_opt(rec.stockholders_equity, mult, "stockholdersEquity")?;
        let shares_diluted = scale_opt(rec.shares_diluted, shares_mult, "sharesDiluted")?;

        let guidance_revenue_low = scale_opt(rec.guidance_revenue_low, mult, "guidanceRevenueLow")?;
        let guidance_revenue_high =
            scale_opt(rec.guidance_revenue_high, mult, "guidanceRevenueHigh")?;
        if let (Some(lo), Some(hi)) = (guidance_revenue_low, guidance_revenue_high) {
            if lo > hi {
                return Err(format!(
                    "{symbol} 的 guidanceRevenueLow 不能大于 guidanceRevenueHigh"
                ));
            }
        }
        let guidance_eps_low = finite(rec.guidance_eps_low, "guidanceEpsLow")?;
        let guidance_eps_high = finite(rec.guidance_eps_high, "guidanceEpsHigh")?;
        if let (Some(lo), Some(hi)) = (guidance_eps_low, guidance_eps_high) {
            if lo > hi {
                return Err(format!(
                    "{symbol} 的 guidanceEpsLow 不能大于 guidanceEpsHigh"
                ));
            }
        }

        let gross_margin_pct = check_or_derive_margin(
            rec.gross_margin_pct,
            gross_profit,
            revenue,
            "grossMarginPct",
        )?;
        let operating_margin_pct = check_or_derive_margin(
            rec.operating_margin_pct,
            operating_income,
            revenue,
            "operatingMarginPct",
        )?;
        let net_margin_pct =
            check_or_derive_margin(rec.net_margin_pct, net_income, revenue, "netMarginPct")?;
        let fcf_margin_pct =
            check_or_derive_margin(rec.fcf_margin_pct, free_cash_flow, revenue, "fcfMarginPct")?;

        let numeric_fields = [
            // Income statement
            revenue,
            cost_of_revenue,
            gross_profit,
            r_and_d,
            sga,
            operating_income,
            ebitda,
            net_income,
            eps_basic,
            eps_diluted,
            sbc,
            // Cash flow & capital return
            operating_cash_flow,
            capex,
            free_cash_flow,
            share_buybacks,
            dividends_paid,
            // Balance sheet & cycle
            cash_and_short_term_investments,
            total_debt,
            accounts_receivable,
            inventory,
            deferred_revenue,
            total_assets,
            total_liabilities,
            stockholders_equity,
            shares_diluted,
            // Margins
            gross_margin_pct,
            operating_margin_pct,
            net_margin_pct,
            fcf_margin_pct,
            // Next-period guidance
            guidance_revenue_low,
            guidance_revenue_high,
            guidance_eps_low,
            guidance_eps_high,
        ];
        let has_any_metric =
            numeric_fields.iter().any(Option::is_some) || !rec.extra_metrics.is_empty();
        if !has_any_metric {
            return Err(format!(
                "{symbol} FY{} {} 至少需要提供一项有效财务或指引数值",
                rec.fiscal_year,
                rec.fiscal_period.as_str()
            ));
        }

        let mut seen_mkeys = BTreeSet::new();
        for m in rec.extra_metrics {
            if !m.value.is_finite() {
                return Err(format!("扩展指标 {} 的数值无效", m.key));
            }
            let mkey = validate_metric_key(&m.key)?;
            if !seen_mkeys.insert(mkey.clone()) {
                return Err(format!("同条财报中扩展指标 key 重复：{mkey}"));
            }
            prepared_metrics.push(StoredMetric {
                symbol: symbol.clone(),
                fiscal_year: rec.fiscal_year,
                fiscal_period: rec.fiscal_period.as_str().to_owned(),
                basis: rec.basis.as_str().to_owned(),
                metric_key: mkey,
                filed_date: filed_date.to_string(),
                metric_label: m.label.trim().to_owned(),
                metric_group: m.group.trim().to_owned(),
                value: m.value,
                unit: m.unit.trim().to_owned(),
                source_url: source_url.clone(),
                note: m.note.trim().to_owned(),
                batch_id: batch_id.clone(),
                observed_at: observed_at.clone(),
            });
        }

        prepared_rows.push(StoredFinancial {
            symbol,
            fiscal_year: rec.fiscal_year,
            fiscal_period: rec.fiscal_period.as_str().to_owned(),
            basis: rec.basis.as_str().to_owned(),
            period_start,
            period_end: period_end.to_string(),
            filed_date: filed_date.to_string(),
            currency,
            form: rec.form.trim().to_owned(),
            revenue,
            cost_of_revenue,
            gross_profit,
            r_and_d,
            sga,
            operating_income,
            ebitda,
            net_income,
            eps_basic,
            eps_diluted,
            sbc,
            operating_cash_flow,
            capex,
            free_cash_flow,
            share_buybacks,
            dividends_paid,
            cash_and_short_term_investments,
            total_debt,
            accounts_receivable,
            inventory,
            deferred_revenue,
            total_assets,
            total_liabilities,
            stockholders_equity,
            shares_diluted,
            gross_margin_pct,
            operating_margin_pct,
            net_margin_pct,
            fcf_margin_pct,
            guidance_revenue_low,
            guidance_revenue_high,
            guidance_eps_low,
            guidance_eps_high,
            accession,
            source_url,
            source_type: rec.source_type.as_str().to_owned(),
            reported_by: reported_by.to_owned(),
            verification: "ai_extracted".into(),
            notes,
            batch_id: batch_id.clone(),
            observed_at: observed_at.clone(),
        });
    }

    // Intra-batch magnitude continuity guard (same symbol + currency + quarterly/annual class).
    for i in 0..prepared_rows.len() {
        for j in (i + 1)..prepared_rows.len() {
            let a = &prepared_rows[i];
            let b = &prepared_rows[j];
            if a.symbol == b.symbol
                && a.currency == b.currency
                && (a.fiscal_period == "FY") == (b.fiscal_period == "FY")
            {
                if let (Some(ra), Some(rb)) = (a.revenue, b.revenue) {
                    if ra > 0.0 && rb > 0.0 && (ra.max(rb) / ra.min(rb)) > 50.0 {
                        return Err(format!(
                            "{} 同批次营收量级差异超过 50 倍（FY{} {}={ra:.0} vs FY{} {}={rb:.0}），请核对 amountUnit 是否混用了 millions 与 ones",
                            a.symbol, a.fiscal_year, a.fiscal_period, b.fiscal_year, b.fiscal_period
                        ));
                    }
                }
            }
        }
    }

    // Check against existing DB records for magnitude continuity & SEC XBRL verification, then commit atomically.
    let mut matched_sec_count = 0usize;
    let mut updated_count = 0usize;
    let mut inserted_count = 0usize;
    let mut symbols_touched = BTreeSet::new();
    let mut period_labels = Vec::new();

    warehouse.with(|db| {
        // 1. Magnitude check against stored quarters & SEC XBRL cross-check
        for row in &mut prepared_rows {
            if let Some(rev) = row.revenue.filter(|v| *v > 0.0) {
                let is_annual = row.fiscal_period == "FY";
                let existing_rev: Option<f64> = db
                    .query_row(
                        "SELECT revenue FROM _company_financials
                         WHERE symbol=?1 AND currency=?2 AND revenue > 0
                           AND (fiscal_period='FY') = ?3
                           AND NOT (fiscal_year=?4 AND fiscal_period=?5 AND basis=?6)
                         ORDER BY period_end DESC LIMIT 1",
                        params![
                            row.symbol,
                            row.currency,
                            is_annual,
                            row.fiscal_year,
                            row.fiscal_period,
                            row.basis
                        ],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(prev) = existing_rev {
                    if (rev.max(prev) / rev.min(prev)) > 50.0 {
                        return Err(rusqlite::Error::ToSqlConversionFailure(
                            format!(
                                "{} FY{} {} 上报营收 ({rev:.0}) 与库中已有期次 ({prev:.0}) 量级相差超过 50 倍，请核对 amountUnit",
                                row.symbol, row.fiscal_year, row.fiscal_period
                            )
                            .into(),
                        ));
                    }
                }
            }
            // Cross-verify against cached SEC XBRL _filings when accession matches
            if !row.accession.is_empty() && row.currency == "USD" && row.basis == "GAAP" {
                type SecAmounts = (Option<i64>, Option<i64>, Option<i64>, Option<i64>);
                let sec_row: Option<SecAmounts> = db
                    .query_row(
                        "SELECT revenue, gross_profit, cumulative_revenue, cumulative_gross_profit
                         FROM _filings WHERE symbol=?1 AND accession=?2",
                        params![row.symbol, row.accession],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                if let Some((d_rev, d_gp, c_rev, c_gp)) = sec_row {
                    let (target_rev, target_gp) = if row.fiscal_period == "FY" {
                        (c_rev.or(d_rev), c_gp.or(d_gp))
                    } else {
                        (d_rev, d_gp)
                    };
                    let rev_ok = match (row.revenue, target_rev) {
                        (Some(a), Some(b)) if b > 0 => ((a - b as f64).abs() / b as f64) <= 0.005,
                        _ => false,
                    };
                    let gp_ok = match (row.gross_profit, target_gp) {
                        (Some(a), Some(b)) if b != 0 => {
                            ((a - b as f64).abs() / (b as f64).abs()) <= 0.005
                        }
                        (None, _) => true,
                        _ => false,
                    };
                    if rev_ok && gp_ok {
                        row.verification = "sec_matched".into();
                        matched_sec_count += 1;
                    }
                }
            }
        }

        let tx = db.transaction()?;
        let mut prior_financials = Vec::new();
        let mut prior_metrics = Vec::new();
        let mut written_financials = Vec::with_capacity(prepared_rows.len());
        let mut written_metrics = Vec::with_capacity(prepared_metrics.len());

        for row in &prepared_rows {
            symbols_touched.insert(row.symbol.clone());
            period_labels.push(format!("{} FY{} {}", row.symbol, row.fiscal_year, row.fiscal_period));
            written_financials.push(FinancialKey {
                symbol: row.symbol.clone(),
                fiscal_year: row.fiscal_year,
                fiscal_period: row.fiscal_period.clone(),
                basis: row.basis.clone(),
                filed_date: row.filed_date.clone(),
            });
            if let Some(existing) = read_one_financial(
                &tx,
                &row.symbol,
                row.fiscal_year,
                &row.fiscal_period,
                &row.basis,
                &row.filed_date,
            )? {
                prior_financials.push(existing);
                updated_count += 1;
            } else {
                inserted_count += 1;
            }
            upsert_financial(&tx, row)?;
        }

        for m in &prepared_metrics {
            written_metrics.push(MetricKey {
                symbol: m.symbol.clone(),
                fiscal_year: m.fiscal_year,
                fiscal_period: m.fiscal_period.clone(),
                basis: m.basis.clone(),
                metric_key: m.metric_key.clone(),
                filed_date: m.filed_date.clone(),
            });
            if let Some(existing) = read_one_metric(
                &tx,
                &m.symbol,
                m.fiscal_year,
                &m.fiscal_period,
                &m.basis,
                &m.metric_key,
                &m.filed_date,
            )? {
                prior_metrics.push(existing);
            }
            upsert_metric(&tx, m)?;
        }

        let summary = format!(
            "{} ({} 期，{} 项扩展指标)",
            symbols_touched.iter().cloned().collect::<Vec<_>>().join(", "),
            prepared_rows.len(),
            prepared_metrics.len()
        );
        let snapshot = serde_json::to_string(&BatchSnapshot {
            prior_financials,
            prior_metrics,
            written_financials,
            written_metrics,
        })
        .unwrap_or_else(|_| "{}".into());
        tx.execute(
            "INSERT INTO _financial_batches(batch_id,created_at,reported_by,summary,snapshot,undone)
             VALUES(?1,?2,?3,?4,?5,0)",
            params![batch_id, observed_at, reported_by, summary, snapshot],
        )?;
        tx.commit()
    })?;

    let items: Vec<Value> = prepared_rows
        .iter()
        .map(|r| {
            json!({
                "symbol": r.symbol,
                "fiscalYear": r.fiscal_year,
                "fiscalPeriod": r.fiscal_period,
                "basis": r.basis,
                "periodEnd": r.period_end,
                "filedDate": r.filed_date,
                "currency": r.currency,
                "revenue": r.revenue,
                "grossMarginPct": r.gross_margin_pct,
                "operatingMarginPct": r.operating_margin_pct,
                "netMarginPct": r.net_margin_pct,
                "freeCashFlow": r.free_cash_flow,
                "verification": r.verification,
                "sourceUrl": r.source_url,
                "accession": r.accession,
            })
        })
        .collect();

    Ok(json!({
        "saved": true,
        "batchId": batch_id,
        "symbols": symbols_touched.into_iter().collect::<Vec<_>>(),
        "periods": period_labels,
        "inserted": inserted_count,
        "updated": updated_count,
        "secMatched": matched_sec_count,
        "extraMetricsCount": prepared_metrics.len(),
        "items": items,
    }))
}

fn localized_error(key: &str, params: Value) -> String {
    json!({"key": key, "params": params}).to_string()
}

pub fn undo_batch(warehouse: &Warehouse, batch_id: &str) -> Result<Value> {
    let id = batch_id.trim();
    if id.is_empty() {
        return Err("error.financialsBatchRequired".into());
    }
    warehouse.with(|db| -> rusqlite::Result<Result<Value>> {
        let tx = db.transaction()?;
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT snapshot, undone FROM _financial_batches WHERE batch_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((snap_str, undone)) = row else {
            return Ok(Err("error.financialsBatchNotFound".into()));
        };
        if undone != 0 {
            return Ok(Err("error.financialsBatchAlreadyUndone".into()));
        }
        let snapshot: BatchSnapshot = match serde_json::from_str(&snap_str) {
            Ok(s) => s,
            Err(e) => {
                return Ok(Err(localized_error(
                    "error.financialsBatchSnapshotCorrupt",
                    json!({"detail": e.to_string()}),
                )));
            }
        };

        // Fail closed if any row or metric written by this batch has since been
        // overwritten (or removed) by another batch, preventing out-of-order
        // undos from clobbering newer revisions with stale snapshots.
        let mut financial_keys: BTreeSet<FinancialKey> =
            snapshot.written_financials.iter().cloned().collect();
        for prior in &snapshot.prior_financials {
            financial_keys.insert(FinancialKey {
                symbol: prior.symbol.clone(),
                fiscal_year: prior.fiscal_year,
                fiscal_period: prior.fiscal_period.clone(),
                basis: prior.basis.clone(),
                filed_date: prior.filed_date.clone(),
            });
        }
        for key in &financial_keys {
            let current_batch: Option<String> = if key.filed_date.is_empty() {
                tx.query_row(
                    "SELECT batch_id FROM _company_financials
                     WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4
                     ORDER BY filed_date DESC LIMIT 1",
                    params![key.symbol, key.fiscal_year, key.fiscal_period, key.basis],
                    |r| r.get(0),
                )
                .optional()?
            } else {
                tx.query_row(
                    "SELECT batch_id FROM _company_financials
                     WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4 AND filed_date=?5",
                    params![
                        key.symbol,
                        key.fiscal_year,
                        key.fiscal_period,
                        key.basis,
                        key.filed_date
                    ],
                    |r| r.get(0),
                )
                .optional()?
            };
            if current_batch.as_deref() != Some(id) {
                return Ok(Err(localized_error(
                    "error.financialsRowOverwritten",
                    json!({
                        "symbol": key.symbol,
                        "year": key.fiscal_year,
                        "period": key.fiscal_period,
                        "basis": key.basis,
                    }),
                )));
            }
        }

        let mut metric_keys: BTreeSet<MetricKey> =
            snapshot.written_metrics.iter().cloned().collect();
        for prior in &snapshot.prior_metrics {
            metric_keys.insert(MetricKey {
                symbol: prior.symbol.clone(),
                fiscal_year: prior.fiscal_year,
                fiscal_period: prior.fiscal_period.clone(),
                basis: prior.basis.clone(),
                metric_key: prior.metric_key.clone(),
                filed_date: prior.filed_date.clone(),
            });
        }
        for key in &metric_keys {
            let current_batch: Option<String> = if key.filed_date.is_empty() {
                tx.query_row(
                    "SELECT batch_id FROM _company_financial_metrics
                     WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4 AND metric_key=?5
                     ORDER BY filed_date DESC LIMIT 1",
                    params![
                        key.symbol,
                        key.fiscal_year,
                        key.fiscal_period,
                        key.basis,
                        key.metric_key
                    ],
                    |r| r.get(0),
                )
                .optional()?
            } else {
                tx.query_row(
                    "SELECT batch_id FROM _company_financial_metrics
                     WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4 AND metric_key=?5 AND filed_date=?6",
                    params![
                        key.symbol,
                        key.fiscal_year,
                        key.fiscal_period,
                        key.basis,
                        key.metric_key,
                        key.filed_date
                    ],
                    |r| r.get(0),
                )
                .optional()?
            };
            if current_batch.as_deref() != Some(id) {
                return Ok(Err(localized_error(
                    "error.financialsMetricOverwritten",
                    json!({
                        "symbol": key.symbol,
                        "year": key.fiscal_year,
                        "period": key.fiscal_period,
                        "metric": key.metric_key,
                    }),
                )));
            }
        }

        let deleted_rows = tx.execute("DELETE FROM _company_financials WHERE batch_id=?1", [id])?;
        let deleted_metrics = tx.execute(
            "DELETE FROM _company_financial_metrics WHERE batch_id=?1",
            [id],
        )?;
        // Backwards-compatibility guard for legacy snapshots written before `written_*` keys were stored.
        if deleted_rows == 0 && deleted_metrics == 0 {
            return Ok(Err("error.financialsBatchOverwritten".into()));
        }
        for prior in &snapshot.prior_financials {
            upsert_financial(&tx, prior)?;
        }
        for prior in &snapshot.prior_metrics {
            upsert_metric(&tx, prior)?;
        }
        tx.execute(
            "UPDATE _financial_batches SET undone=1 WHERE batch_id=?1",
            [id],
        )?;
        tx.commit()?;
        Ok(Ok(json!({
            "undone": true,
            "batchId": id,
            "removedRows": deleted_rows,
            "removedMetrics": deleted_metrics,
            "restoredRows": snapshot.prior_financials.len(),
            "restoredMetrics": snapshot.prior_metrics.len(),
        })))
    })?
}

fn read_one_financial(
    c: &rusqlite::Connection,
    symbol: &str,
    fy: i64,
    fp: &str,
    basis: &str,
    filed_date: &str,
) -> rusqlite::Result<Option<StoredFinancial>> {
    let sql = format!(
        "SELECT {}, batch_id FROM _company_financials
         WHERE symbol=:symbol AND fiscal_year=:fy AND fiscal_period=:fp AND basis=:basis AND filed_date=:filed_date",
        PUBLIC_FINANCIAL_COLUMNS.join(",")
    );
    c.query_row(
        &sql,
        named_params! {
            ":symbol": symbol,
            ":fy": fy,
            ":fp": fp,
            ":basis": basis,
            ":filed_date": filed_date,
        },
        |r| {
            Ok(StoredFinancial {
                symbol: r.get("symbol")?,
                fiscal_year: r.get("fiscal_year")?,
                fiscal_period: r.get("fiscal_period")?,
                basis: r.get("basis")?,
                period_start: r.get("period_start")?,
                period_end: r.get("period_end")?,
                filed_date: r.get("filed_date")?,
                currency: r.get("currency")?,
                form: r.get("form")?,
                revenue: r.get("revenue")?,
                cost_of_revenue: r.get("cost_of_revenue")?,
                gross_profit: r.get("gross_profit")?,
                r_and_d: r.get("r_and_d")?,
                sga: r.get("sga")?,
                operating_income: r.get("operating_income")?,
                ebitda: r.get("ebitda")?,
                net_income: r.get("net_income")?,
                eps_basic: r.get("eps_basic")?,
                eps_diluted: r.get("eps_diluted")?,
                sbc: r.get("sbc")?,
                operating_cash_flow: r.get("operating_cash_flow")?,
                capex: r.get("capex")?,
                free_cash_flow: r.get("free_cash_flow")?,
                share_buybacks: r.get("share_buybacks")?,
                dividends_paid: r.get("dividends_paid")?,
                cash_and_short_term_investments: r.get("cash_and_short_term_investments")?,
                total_debt: r.get("total_debt")?,
                accounts_receivable: r.get("accounts_receivable")?,
                inventory: r.get("inventory")?,
                deferred_revenue: r.get("deferred_revenue")?,
                total_assets: r.get("total_assets")?,
                total_liabilities: r.get("total_liabilities")?,
                stockholders_equity: r.get("stockholders_equity")?,
                shares_diluted: r.get("shares_diluted")?,
                gross_margin_pct: r.get("gross_margin_pct")?,
                operating_margin_pct: r.get("operating_margin_pct")?,
                net_margin_pct: r.get("net_margin_pct")?,
                fcf_margin_pct: r.get("fcf_margin_pct")?,
                guidance_revenue_low: r.get("guidance_revenue_low")?,
                guidance_revenue_high: r.get("guidance_revenue_high")?,
                guidance_eps_low: r.get("guidance_eps_low")?,
                guidance_eps_high: r.get("guidance_eps_high")?,
                accession: r.get("accession")?,
                source_url: r.get("source_url")?,
                source_type: r.get("source_type")?,
                reported_by: r.get("reported_by")?,
                verification: r.get("verification")?,
                notes: r.get("notes")?,
                batch_id: r.get("batch_id")?,
                observed_at: r.get("observed_at")?,
            })
        },
    )
    .optional()
}

fn read_one_metric(
    c: &rusqlite::Connection,
    symbol: &str,
    fy: i64,
    fp: &str,
    basis: &str,
    key: &str,
    filed_date: &str,
) -> rusqlite::Result<Option<StoredMetric>> {
    let sql = format!(
        "SELECT {}, batch_id FROM _company_financial_metrics
         WHERE symbol=:symbol AND fiscal_year=:fy AND fiscal_period=:fp AND basis=:basis AND metric_key=:key AND filed_date=:filed_date",
        PUBLIC_METRIC_COLUMNS.join(",")
    );
    c.query_row(
        &sql,
        named_params! {
            ":symbol": symbol,
            ":fy": fy,
            ":fp": fp,
            ":basis": basis,
            ":key": key,
            ":filed_date": filed_date,
        },
        |r| {
            Ok(StoredMetric {
                symbol: r.get("symbol")?,
                fiscal_year: r.get("fiscal_year")?,
                fiscal_period: r.get("fiscal_period")?,
                basis: r.get("basis")?,
                metric_key: r.get("metric_key")?,
                filed_date: r.get("filed_date")?,
                metric_label: r.get("metric_label")?,
                metric_group: r.get("metric_group")?,
                value: r.get("value")?,
                unit: r.get("unit")?,
                source_url: r.get("source_url")?,
                note: r.get("note")?,
                batch_id: r.get("batch_id")?,
                observed_at: r.get("observed_at")?,
            })
        },
    )
    .optional()
}

fn upsert_financial(c: &rusqlite::Connection, r: &StoredFinancial) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO _company_financials(
           symbol,fiscal_year,fiscal_period,basis,period_start,period_end,filed_date,currency,form,
           revenue,cost_of_revenue,gross_profit,r_and_d,sga,operating_income,ebitda,net_income,
           eps_basic,eps_diluted,sbc,operating_cash_flow,capex,free_cash_flow,share_buybacks,
           dividends_paid,cash_and_short_term_investments,total_debt,accounts_receivable,
           inventory,deferred_revenue,total_assets,total_liabilities,stockholders_equity,
           shares_diluted,gross_margin_pct,operating_margin_pct,net_margin_pct,fcf_margin_pct,
           guidance_revenue_low,guidance_revenue_high,guidance_eps_low,guidance_eps_high,
           accession,source_url,source_type,reported_by,verification,notes,batch_id,observed_at
         ) VALUES (
           :symbol,:fiscal_year,:fiscal_period,:basis,:period_start,:period_end,:filed_date,:currency,:form,
           :revenue,:cost_of_revenue,:gross_profit,:r_and_d,:sga,:operating_income,:ebitda,:net_income,
           :eps_basic,:eps_diluted,:sbc,:operating_cash_flow,:capex,:free_cash_flow,:share_buybacks,
           :dividends_paid,:cash_and_short_term_investments,:total_debt,:accounts_receivable,
           :inventory,:deferred_revenue,:total_assets,:total_liabilities,:stockholders_equity,
           :shares_diluted,:gross_margin_pct,:operating_margin_pct,:net_margin_pct,:fcf_margin_pct,
           :guidance_revenue_low,:guidance_revenue_high,:guidance_eps_low,:guidance_eps_high,
           :accession,:source_url,:source_type,:reported_by,:verification,:notes,:batch_id,:observed_at
         )
         ON CONFLICT(symbol,fiscal_year,fiscal_period,basis,filed_date) DO UPDATE SET
           period_start=excluded.period_start, period_end=excluded.period_end,
           currency=excluded.currency, form=excluded.form,
           revenue=excluded.revenue, cost_of_revenue=excluded.cost_of_revenue,
           gross_profit=excluded.gross_profit, r_and_d=excluded.r_and_d, sga=excluded.sga,
           operating_income=excluded.operating_income, ebitda=excluded.ebitda,
           net_income=excluded.net_income, eps_basic=excluded.eps_basic,
           eps_diluted=excluded.eps_diluted, sbc=excluded.sbc,
           operating_cash_flow=excluded.operating_cash_flow, capex=excluded.capex,
           free_cash_flow=excluded.free_cash_flow, share_buybacks=excluded.share_buybacks,
           dividends_paid=excluded.dividends_paid,
           cash_and_short_term_investments=excluded.cash_and_short_term_investments,
           total_debt=excluded.total_debt, accounts_receivable=excluded.accounts_receivable,
           inventory=excluded.inventory, deferred_revenue=excluded.deferred_revenue,
           total_assets=excluded.total_assets, total_liabilities=excluded.total_liabilities,
           stockholders_equity=excluded.stockholders_equity, shares_diluted=excluded.shares_diluted,
           gross_margin_pct=excluded.gross_margin_pct,
           operating_margin_pct=excluded.operating_margin_pct,
           net_margin_pct=excluded.net_margin_pct, fcf_margin_pct=excluded.fcf_margin_pct,
           guidance_revenue_low=excluded.guidance_revenue_low,
           guidance_revenue_high=excluded.guidance_revenue_high,
           guidance_eps_low=excluded.guidance_eps_low,
           guidance_eps_high=excluded.guidance_eps_high,
           accession=excluded.accession, source_url=excluded.source_url,
           source_type=excluded.source_type, reported_by=excluded.reported_by,
           verification=excluded.verification, notes=excluded.notes,
           batch_id=excluded.batch_id, observed_at=excluded.observed_at",
        named_params! {
            ":symbol": r.symbol,
            ":fiscal_year": r.fiscal_year,
            ":fiscal_period": r.fiscal_period,
            ":basis": r.basis,
            ":period_start": r.period_start,
            ":period_end": r.period_end,
            ":filed_date": r.filed_date,
            ":currency": r.currency,
            ":form": r.form,
            ":revenue": r.revenue,
            ":cost_of_revenue": r.cost_of_revenue,
            ":gross_profit": r.gross_profit,
            ":r_and_d": r.r_and_d,
            ":sga": r.sga,
            ":operating_income": r.operating_income,
            ":ebitda": r.ebitda,
            ":net_income": r.net_income,
            ":eps_basic": r.eps_basic,
            ":eps_diluted": r.eps_diluted,
            ":sbc": r.sbc,
            ":operating_cash_flow": r.operating_cash_flow,
            ":capex": r.capex,
            ":free_cash_flow": r.free_cash_flow,
            ":share_buybacks": r.share_buybacks,
            ":dividends_paid": r.dividends_paid,
            ":cash_and_short_term_investments": r.cash_and_short_term_investments,
            ":total_debt": r.total_debt,
            ":accounts_receivable": r.accounts_receivable,
            ":inventory": r.inventory,
            ":deferred_revenue": r.deferred_revenue,
            ":total_assets": r.total_assets,
            ":total_liabilities": r.total_liabilities,
            ":stockholders_equity": r.stockholders_equity,
            ":shares_diluted": r.shares_diluted,
            ":gross_margin_pct": r.gross_margin_pct,
            ":operating_margin_pct": r.operating_margin_pct,
            ":net_margin_pct": r.net_margin_pct,
            ":fcf_margin_pct": r.fcf_margin_pct,
            ":guidance_revenue_low": r.guidance_revenue_low,
            ":guidance_revenue_high": r.guidance_revenue_high,
            ":guidance_eps_low": r.guidance_eps_low,
            ":guidance_eps_high": r.guidance_eps_high,
            ":accession": r.accession,
            ":source_url": r.source_url,
            ":source_type": r.source_type,
            ":reported_by": r.reported_by,
            ":verification": r.verification,
            ":notes": r.notes,
            ":batch_id": r.batch_id,
            ":observed_at": r.observed_at,
        },
    )?;
    Ok(())
}

fn upsert_metric(c: &rusqlite::Connection, m: &StoredMetric) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO _company_financial_metrics(
           symbol,fiscal_year,fiscal_period,basis,metric_key,filed_date,metric_label,
           metric_group,value,unit,source_url,note,batch_id,observed_at
         ) VALUES(
           :symbol,:fiscal_year,:fiscal_period,:basis,:metric_key,:filed_date,:metric_label,
           :metric_group,:value,:unit,:source_url,:note,:batch_id,:observed_at
         )
         ON CONFLICT(symbol,fiscal_year,fiscal_period,basis,metric_key,filed_date) DO UPDATE SET
           metric_label=excluded.metric_label,
           metric_group=excluded.metric_group, value=excluded.value, unit=excluded.unit,
           source_url=excluded.source_url, note=excluded.note, batch_id=excluded.batch_id,
           observed_at=excluded.observed_at",
        named_params! {
            ":symbol": m.symbol,
            ":fiscal_year": m.fiscal_year,
            ":fiscal_period": m.fiscal_period,
            ":basis": m.basis,
            ":metric_key": m.metric_key,
            ":filed_date": m.filed_date,
            ":metric_label": m.metric_label,
            ":metric_group": m.metric_group,
            ":value": m.value,
            ":unit": m.unit,
            ":source_url": m.source_url,
            ":note": m.note,
            ":batch_id": m.batch_id,
            ":observed_at": m.observed_at,
        },
    )?;
    Ok(())
}

fn query_stored(
    warehouse: &Warehouse,
    tickers: &[String],
    basis: Option<Basis>,
    period_type: PeriodFilter,
    limit: usize,
    include_metrics: bool,
    cutoff: &str,
) -> Result<Value> {
    warehouse.with(|db| {
        let mut all_rows = Vec::new();
        let mut as_of = String::new();
        let cols_sql = PUBLIC_FINANCIAL_COLUMNS.join(",");
        for sym in tickers {
            let period_clause = match period_type {
                PeriodFilter::Quarterly => "AND fiscal_period != 'FY'",
                PeriodFilter::Annual => "AND fiscal_period = 'FY'",
                PeriodFilter::All => "",
            };
            let basis_clause = if basis.is_some() {
                "AND basis = ?3"
            } else {
                ""
            };
            let sql = format!(
                "SELECT {cols_sql}
                 FROM (
                   SELECT {cols_sql},
                          ROW_NUMBER() OVER (
                            PARTITION BY symbol, fiscal_year, fiscal_period, basis
                            ORDER BY filed_date DESC
                          ) AS _pit_rn
                   FROM _company_financials
                   WHERE symbol=?1 AND filed_date<=?2 {basis_clause} {period_clause}
                 )
                 WHERE _pit_rn = 1
                 ORDER BY period_end DESC, fiscal_year DESC, fiscal_period DESC
                 LIMIT {limit}"
            );
            let mut stmt = db.prepare(&sql)?;
            let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Value> {
                let mut m = serde_json::Map::with_capacity(PUBLIC_FINANCIAL_COLUMNS.len() + 1);
                m.insert("symbol".into(), json!(r.get::<_, String>("symbol")?));
                m.insert("fiscal_year".into(), json!(r.get::<_, i64>("fiscal_year")?));
                m.insert("fiscal_period".into(), json!(r.get::<_, String>("fiscal_period")?));
                m.insert("basis".into(), json!(r.get::<_, String>("basis")?));
                m.insert("period_start".into(), json!(r.get::<_, Option<String>>("period_start")?));
                m.insert("period_end".into(), json!(r.get::<_, String>("period_end")?));
                m.insert("filed_date".into(), json!(r.get::<_, String>("filed_date")?));
                m.insert("currency".into(), json!(r.get::<_, String>("currency")?));
                m.insert("form".into(), json!(r.get::<_, String>("form")?));
                for &name in FINANCIAL_NUMERIC_COLUMNS {
                    m.insert(name.into(), json!(r.get::<_, Option<f64>>(name)?));
                }
                for &name in FINANCIAL_PROVENANCE_COLUMNS {
                    m.insert(name.into(), json!(r.get::<_, String>(name)?));
                }
                Ok(Value::Object(m))
            };
            let mut fetched: Vec<Value> = if let Some(b) = basis {
                stmt.query_map(params![sym, cutoff, b.as_str()], map_row)?
                    .collect::<rusqlite::Result<_>>()?
            } else {
                stmt.query_map(params![sym, cutoff], map_row)?
                    .collect::<rusqlite::Result<_>>()?
            };
            fetched.reverse(); // chronological order for charts
            for row in &mut fetched {
                if let Some(fd) = row["filed_date"].as_str() {
                    if fd > as_of.as_str() {
                        as_of = fd.to_owned();
                    }
                }
                if include_metrics {
                    let fy = row["fiscal_year"].as_i64().unwrap_or(0);
                    let fp = row["fiscal_period"].as_str().unwrap_or("");
                    let b = row["basis"].as_str().unwrap_or("");
                    let mut mstmt = db.prepare(
                        "SELECT metric_key,metric_label,metric_group,value,unit,note
                         FROM (
                           SELECT metric_key,metric_label,metric_group,value,unit,note,
                                  ROW_NUMBER() OVER (
                                    PARTITION BY metric_key
                                    ORDER BY filed_date DESC
                                  ) AS _pit_rn
                           FROM _company_financial_metrics
                           WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4 AND filed_date<=?5
                         )
                         WHERE _pit_rn = 1
                         ORDER BY metric_key",
                    )?;
                    let extras: BTreeMap<String, Value> = mstmt
                        .query_map(params![sym, fy, fp, b, cutoff], |mr| {
                            Ok((
                                mr.get::<_, String>("metric_key")?,
                                json!({
                                    "label": mr.get::<_, String>("metric_label")?,
                                    "group": mr.get::<_, String>("metric_group")?,
                                    "value": mr.get::<_, f64>("value")?,
                                    "unit": mr.get::<_, String>("unit")?,
                                    "note": mr.get::<_, String>("note")?,
                                }),
                            ))
                        })?
                        .collect::<rusqlite::Result<_>>()?;
                    if !extras.is_empty() {
                        row["extra_metrics"] = json!(extras);
                    }
                }
            }
            all_rows.extend(fetched);
        }
        Ok(json!({"asOf": as_of, "rows": all_rows}))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_units_derives_margins_detects_unit_mismatch_and_supports_undo() {
        let w = Warehouse::temporary();
        let saved = save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "NVDA",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q2",
                    "periodStart": "2025-04-28",
                    "periodEnd": "2025-07-27",
                    "filedDate": "2025-08-27",
                    "currency": "USD",
                    "basis": "GAAP",
                    "form": "10-Q",
                    "amountUnit": "millions",
                    "sharesUnit": "millions",
                    "revenue": 35082,
                    "grossProfit": 26156,
                    "operatingIncome": 21869,
                    "netIncome": 19309,
                    "epsDiluted": 0.78,
                    "operatingCashFlow": 17627,
                    "capex": -813,
                    "sharesDiluted": 24774,
                    "guidanceRevenueLow": 36750,
                    "guidanceRevenueHigh": 38250,
                    "accession": "0001045810-25-000100",
                    "sourceType": "sec_filing",
                    "extraMetrics": [
                        {"key": "data_center_revenue", "label": "Data Center Revenue", "group": "Segment", "value": 30771, "unit": "millions USD"}
                    ]
                }]
            }),
            "codex",
        )
        .unwrap();
        assert_eq!(saved["saved"], true);
        assert_eq!(saved["inserted"], 1);
        assert_eq!(saved["extraMetricsCount"], 1);
        let batch_id = saved["batchId"].as_str().unwrap().to_owned();

        // Read back with Point-in-Time filtering
        let before = query_stored(
            &w,
            &["NVDA".into()],
            None,
            PeriodFilter::Quarterly,
            8,
            true,
            "2025-08-26",
        )
        .unwrap();
        assert_eq!(before["rows"].as_array().unwrap().len(), 0);
        let after = query_stored(
            &w,
            &["NVDA".into()],
            None,
            PeriodFilter::Quarterly,
            8,
            true,
            "2025-08-27",
        )
        .unwrap();
        let row = &after["rows"][0];
        assert_eq!(row["revenue"], 35_082_000_000.0);
        assert_eq!(row["capex"], 813_000_000.0);
        assert_eq!(row["free_cash_flow"], 16_814_000_000.0);
        assert_eq!(row["gross_margin_pct"], 74.56);
        assert_eq!(row["shares_diluted"], 24_774_000_000.0);
        assert_eq!(
            row["extra_metrics"]["data_center_revenue"]["value"],
            30771.0
        );

        // Magnitude continuity guard catches forgotten amountUnit="millions" on next quarter
        let bad_unit = save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "NVDA",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q3",
                    "periodEnd": "2025-10-26",
                    "filedDate": "2025-11-20",
                    "amountUnit": "ones",
                    "revenue": 39331,
                    "sourceType": "sec_filing",
                    "notes": "Q3 10-Q"
                }]
            }),
            "codex",
        );
        assert!(bad_unit.is_err());
        assert!(bad_unit.unwrap_err().contains("50 倍"));

        // Margin mismatch guard catches bad AI math
        let bad_margin = save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "MSFT",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q1",
                    "periodEnd": "2025-09-30",
                    "filedDate": "2025-10-30",
                    "amountUnit": "millions",
                    "revenue": 65000,
                    "grossProfit": 45500,
                    "grossMarginPct": 85.0,
                    "sourceType": "sec_filing",
                    "notes": "10-Q"
                }]
            }),
            "codex",
        );
        assert!(bad_margin.is_err());
        assert!(bad_margin.unwrap_err().contains("校验不一致"));

        // Undo cleanly removes inserted records and metrics
        let undone = undo_batch(&w, &batch_id).unwrap();
        assert_eq!(undone["undone"], true);
        assert_eq!(undone["removedRows"], 1);
        assert_eq!(undone["removedMetrics"], 1);
        let empty = query_stored(
            &w,
            &["NVDA".into()],
            None,
            PeriodFilter::All,
            8,
            true,
            "2026-12-31",
        )
        .unwrap();
        assert_eq!(empty["rows"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn cross_verifies_against_sec_filings_and_restores_previous_row_on_undo() {
        let w = Warehouse::temporary();
        w.with(|db| {
            db.execute(
                "INSERT INTO _filings(
                    symbol,accession,filed,period_end,fy,fp,
                    period_start,revenue,gross_profit,revenue_tag,
                    cumulative_start,cumulative_revenue,cumulative_gross_profit,cumulative_tag,observed_at
                 ) VALUES(
                    'NVDA','0001045810-26-000088','2026-08-26','2026-07-26',2027,'Q2',
                    '2026-04-27',96221000000,72142000000,'Revenues',
                    NULL,NULL,NULL,NULL,'2026-08-26T22:00:00Z'
                 )",
                [],
            )
        })
        .unwrap();

        let first = save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "NVDA",
                    "fiscalYear": 2027,
                    "fiscalPeriod": "Q2",
                    "periodEnd": "2026-07-26",
                    "filedDate": "2026-08-26",
                    "currency": "USD",
                    "basis": "GAAP",
                    "amountUnit": "millions",
                    "revenue": 96221,
                    "grossProfit": 72142,
                    "accession": "0001045810-26-000088",
                    "sourceType": "sec_filing"
                }]
            }),
            "codex",
        )
        .unwrap();
        assert_eq!(first["secMatched"], 1);
        assert_eq!(first["items"][0]["verification"], "sec_matched");

        // Overwrite with an updated note/EPS in a second batch, then undo second batch
        let second = save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "NVDA",
                    "fiscalYear": 2027,
                    "fiscalPeriod": "Q2",
                    "periodEnd": "2026-07-26",
                    "filedDate": "2026-08-26",
                    "currency": "USD",
                    "basis": "GAAP",
                    "amountUnit": "millions",
                    "revenue": 96221,
                    "grossProfit": 72142,
                    "epsDiluted": 1.45,
                    "accession": "0001045810-26-000088",
                    "sourceType": "sec_filing",
                    "notes": "Updated with EPS"
                }]
            }),
            "codex",
        )
        .unwrap();
        assert_eq!(second["updated"], 1);
        let second_id = second["batchId"].as_str().unwrap().to_owned();
        let undone = undo_batch(&w, &second_id).unwrap();
        assert_eq!(undone["restoredRows"], 1);

        let restored = query_stored(
            &w,
            &["NVDA".into()],
            Some(Basis::Gaap),
            PeriodFilter::Quarterly,
            4,
            false,
            "2026-08-26",
        )
        .unwrap();
        assert_eq!(restored["rows"].as_array().unwrap().len(), 1);
        assert!(restored["rows"][0]["eps_diluted"].is_null());
        assert_eq!(restored["rows"][0]["verification"], "sec_matched");
    }

    #[test]
    fn rejects_out_of_order_undo_for_financials_and_metrics_without_corrupting_newer_batch() {
        let w = Warehouse::temporary();
        let submit = |rev: f64, dc: f64, note: &str| {
            save_batch(
                &w,
                json!({
                    "records": [{
                        "symbol": "NVDA",
                        "fiscalYear": 2027,
                        "fiscalPeriod": "Q2",
                        "periodEnd": "2026-07-26",
                        "filedDate": "2026-08-26",
                        "currency": "USD",
                        "basis": "GAAP",
                        "amountUnit": "millions",
                        "revenue": rev,
                        "sourceType": "sec_filing",
                        "notes": note,
                        "extraMetrics": [
                            {"key": "data_center_revenue", "label": "Data Center", "group": "Segment", "value": dc, "unit": "millions USD"}
                        ]
                    }]
                }),
                "codex",
            )
            .unwrap()["batchId"]
                .as_str()
                .unwrap()
                .to_owned()
        };

        let batch_a = submit(90_000.0, 80_000.0, "batch A");
        let batch_b = submit(95_000.0, 85_000.0, "batch B");
        let batch_c = submit(98_000.0, 88_000.0, "batch C");

        // Disjoint batch on another symbol can still be undone independently.
        let batch_d = save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "MSFT",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q1",
                    "periodEnd": "2025-09-30",
                    "filedDate": "2025-10-30",
                    "amountUnit": "millions",
                    "revenue": 65_000,
                    "sourceType": "earnings_release",
                    "notes": "disjoint MSFT"
                }]
            }),
            "codex",
        )
        .unwrap()["batchId"]
            .as_str()
            .unwrap()
            .to_owned();

        // Out-of-order undo of B (update) and A (insert) must fail closed with localized error payloads and preserve C intact.
        for stale_id in [&batch_b, &batch_a] {
            let err = undo_batch(&w, stale_id).unwrap_err();
            let parsed: Value = serde_json::from_str(&err)
                .unwrap_or_else(|_| panic!("expected localized JSON error, got: {err}"));
            assert_eq!(parsed["key"], "error.financialsRowOverwritten");
            assert_eq!(parsed["params"]["symbol"], "NVDA");
            assert_eq!(parsed["params"]["year"], 2027);
            assert_eq!(parsed["params"]["period"], "Q2");
            assert_eq!(parsed["params"]["basis"], "GAAP");
            let current = query_stored(
                &w,
                &["NVDA".into()],
                Some(Basis::Gaap),
                PeriodFilter::Quarterly,
                4,
                true,
                "2026-08-26",
            )
            .unwrap();
            assert_eq!(current["rows"][0]["revenue"], 98_000_000_000.0);
            assert_eq!(current["rows"][0]["notes"], "batch C");
            assert_eq!(
                current["rows"][0]["extra_metrics"]["data_center_revenue"]["value"],
                88_000.0
            );
            let undone_flag: i64 = w
                .with(|db| {
                    db.query_row(
                        "SELECT undone FROM _financial_batches WHERE batch_id=?1",
                        [stale_id],
                        |r| r.get(0),
                    )
                })
                .unwrap();
            assert_eq!(undone_flag, 0);
        }

        // Legacy snapshot (without written_financials/written_metrics) also refuses out-of-order undo.
        w.with(|db| {
            let raw: String = db.query_row(
                "SELECT snapshot FROM _financial_batches WHERE batch_id=?1",
                [&batch_b],
                |r| r.get(0),
            )?;
            let mut val: Value = serde_json::from_str(&raw).unwrap();
            val.as_object_mut().unwrap().remove("written_financials");
            val.as_object_mut().unwrap().remove("written_metrics");
            db.execute(
                "UPDATE _financial_batches SET snapshot=?1 WHERE batch_id=?2",
                params![val.to_string(), &batch_b],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&undo_batch(&w, &batch_b).unwrap_err()).unwrap()["key"],
            "error.financialsRowOverwritten"
        );
        // Legacy insert snapshot (no prior_financials/prior_metrics and no written_* keys) triggers batch-level fallback key.
        let batch_legacy_err = {
            let w2 = Warehouse::temporary();
            let first = save_batch(
                &w2,
                json!({
                    "records": [{
                        "symbol": "AAPL",
                        "fiscalYear": 2026,
                        "fiscalPeriod": "Q1",
                        "periodEnd": "2025-12-27",
                        "filedDate": "2026-01-30",
                        "amountUnit": "millions",
                        "revenue": 124_000,
                        "sourceType": "sec_filing",
                        "notes": "legacy batch 1"
                    }]
                }),
                "codex",
            )
            .unwrap()["batchId"]
                .as_str()
                .unwrap()
                .to_owned();
            save_batch(
                &w2,
                json!({
                    "records": [{
                        "symbol": "AAPL",
                        "fiscalYear": 2026,
                        "fiscalPeriod": "Q1",
                        "periodEnd": "2025-12-27",
                        "filedDate": "2026-01-30",
                        "amountUnit": "millions",
                        "revenue": 125_000,
                        "sourceType": "sec_filing",
                        "notes": "legacy batch 2"
                    }]
                }),
                "codex",
            )
            .unwrap();
            w2.with(|db| {
                db.execute(
                    "UPDATE _financial_batches SET snapshot=?1 WHERE batch_id=?2",
                    params![r#"{"prior_financials":[],"prior_metrics":[]}"#, &first],
                )?;
                Ok(())
            })
            .unwrap();
            let legacy_err = undo_batch(&w2, &first).unwrap_err();
            w2.with(|db| {
                db.execute(
                    r#"UPDATE _financial_batches SET snapshot='{"prior_financials":"bad"}' WHERE batch_id=?1"#,
                    [&first],
                )?;
                Ok(())
            })
            .unwrap();
            let corrupt_err: Value =
                serde_json::from_str(&undo_batch(&w2, &first).unwrap_err()).unwrap();
            assert_eq!(corrupt_err["key"], "error.financialsBatchSnapshotCorrupt");
            assert!(corrupt_err["params"]["detail"]
                .as_str()
                .is_some_and(|s| !s.is_empty()));
            legacy_err
        };
        assert_eq!(batch_legacy_err, "error.financialsBatchOverwritten");

        // Metric-only overwrite returns the localized metric overwrite error key.
        w.with(|db| {
            db.execute(
                "UPDATE _company_financial_metrics SET batch_id='newer_metric_batch' WHERE batch_id=?1",
                [&batch_c],
            )?;
            Ok(())
        })
        .unwrap();
        let metric_err: Value =
            serde_json::from_str(&undo_batch(&w, &batch_c).unwrap_err()).unwrap();
        assert_eq!(metric_err["key"], "error.financialsMetricOverwritten");
        assert_eq!(metric_err["params"]["metric"], "data_center_revenue");
        w.with(|db| {
            db.execute(
                "UPDATE _company_financial_metrics SET batch_id=?1 WHERE batch_id='newer_metric_batch'",
                [&batch_c],
            )?;
            Ok(())
        })
        .unwrap();

        // Standard undo error paths also return clean i18n keys without SQLite prefixes.
        assert_eq!(
            undo_batch(&w, "   ").unwrap_err(),
            "error.financialsBatchRequired"
        );
        assert_eq!(
            undo_batch(&w, "missing_batch_id").unwrap_err(),
            "error.financialsBatchNotFound"
        );

        // Disjoint batch D can still be undone cleanly at any time, and repeating returns already-undone key.
        assert_eq!(undo_batch(&w, &batch_d).unwrap()["undone"], true);
        assert_eq!(
            undo_batch(&w, &batch_d).unwrap_err(),
            "error.financialsBatchAlreadyUndone"
        );

        // Undoing in reverse order C -> B -> A succeeds and restores each prior revision cleanly.
        assert_eq!(undo_batch(&w, &batch_c).unwrap()["restoredRows"], 1);
        let after_c = query_stored(
            &w,
            &["NVDA".into()],
            Some(Basis::Gaap),
            PeriodFilter::Quarterly,
            4,
            true,
            "2026-08-26",
        )
        .unwrap();
        assert_eq!(after_c["rows"][0]["revenue"], 95_000_000_000.0);
        assert_eq!(
            after_c["rows"][0]["extra_metrics"]["data_center_revenue"]["value"],
            85_000.0
        );

        assert_eq!(undo_batch(&w, &batch_b).unwrap()["restoredRows"], 1);
        let after_b = query_stored(
            &w,
            &["NVDA".into()],
            Some(Basis::Gaap),
            PeriodFilter::Quarterly,
            4,
            true,
            "2026-08-26",
        )
        .unwrap();
        assert_eq!(after_b["rows"][0]["revenue"], 90_000_000_000.0);
        assert_eq!(
            after_b["rows"][0]["extra_metrics"]["data_center_revenue"]["value"],
            80_000.0
        );

        assert_eq!(undo_batch(&w, &batch_a).unwrap()["removedRows"], 1);
        let empty = query_stored(
            &w,
            &["NVDA".into()],
            Some(Basis::Gaap),
            PeriodFilter::All,
            4,
            true,
            "2026-08-26",
        )
        .unwrap();
        assert!(empty["rows"].as_array().unwrap().is_empty());
    }

    #[test]
    fn accepts_every_source_type_variant_against_sqlite_check() {
        let w = Warehouse::temporary();
        let variants = [
            ("sec_xbrl", 2022, "Q1", "2022-03-31", "2022-05-01"),
            ("sec_filing", 2022, "Q2", "2022-06-30", "2022-08-01"),
            ("earnings_release", 2022, "Q3", "2022-09-30", "2022-11-01"),
            (
                "investor_presentation",
                2022,
                "Q4",
                "2022-12-31",
                "2023-02-01",
            ),
            ("web_verified", 2022, "FY", "2022-12-31", "2023-02-15"),
        ];
        let records: Vec<Value> = variants
            .iter()
            .map(|(st, fy, fp, end, filed)| {
                json!({
                    "symbol": "AAPL",
                    "fiscalYear": fy,
                    "fiscalPeriod": fp,
                    "periodEnd": end,
                    "filedDate": filed,
                    "amountUnit": "millions",
                    "revenue": if *fp == "FY" { 394_000 } else { 95_000 },
                    "sourceType": st,
                    "notes": format!("source_type={st}")
                })
            })
            .collect();

        let saved = save_batch(&w, json!({ "records": records }), "codex").unwrap();
        assert_eq!(saved["saved"], true);
        assert_eq!(saved["inserted"], variants.len());

        let stored = query_stored(
            &w,
            &["AAPL".into()],
            Some(Basis::Gaap),
            PeriodFilter::All,
            10,
            false,
            "2024-01-01",
        )
        .unwrap();
        let actual: BTreeSet<&str> = stored["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["source_type"].as_str().unwrap())
            .collect();
        let expected: BTreeSet<&str> = variants.iter().map(|(st, ..)| *st).collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn preserves_prior_disclosures_across_amended_filings_for_pit_queries() {
        let w = Warehouse::temporary();
        save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "NVDA",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q2",
                    "periodEnd": "2025-07-27",
                    "filedDate": "2025-08-27",
                    "currency": "USD",
                    "basis": "GAAP",
                    "form": "10-Q",
                    "amountUnit": "millions",
                    "revenue": 35082,
                    "sourceType": "sec_filing",
                    "notes": "Original 10-Q",
                    "extraMetrics": [
                        {"key": "data_center_revenue", "label": "Data Center", "value": 30771, "unit": "millions USD"}
                    ]
                }]
            }),
            "codex",
        )
        .unwrap();

        let amended = save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "NVDA",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q2",
                    "periodEnd": "2025-07-27",
                    "filedDate": "2026-02-26",
                    "currency": "USD",
                    "basis": "GAAP",
                    "form": "10-Q/A",
                    "amountUnit": "millions",
                    "revenue": 35200,
                    "sourceType": "sec_filing",
                    "notes": "Amended 10-Q/A",
                    "extraMetrics": [
                        {"key": "data_center_revenue", "label": "Data Center", "value": 30900, "unit": "millions USD"}
                    ]
                }]
            }),
            "codex",
        )
        .unwrap();
        assert_eq!(amended["inserted"], 1);
        let amended_id = amended["batchId"].as_str().unwrap().to_owned();

        // Cutoff between original and amended returns the original 10-Q version.
        let between = query_stored(
            &w,
            &["NVDA".into()],
            Some(Basis::Gaap),
            PeriodFilter::Quarterly,
            8,
            true,
            "2025-10-01",
        )
        .unwrap();
        assert_eq!(between["rows"].as_array().unwrap().len(), 1);
        assert_eq!(between["rows"][0]["filed_date"], "2025-08-27");
        assert_eq!(between["rows"][0]["revenue"], 35_082_000_000.0);
        assert_eq!(
            between["rows"][0]["extra_metrics"]["data_center_revenue"]["value"],
            30771.0
        );

        // Cutoff on/after amended returns only the latest amended version (no duplicates).
        let latest = query_stored(
            &w,
            &["NVDA".into()],
            Some(Basis::Gaap),
            PeriodFilter::Quarterly,
            8,
            true,
            "2026-03-01",
        )
        .unwrap();
        assert_eq!(latest["rows"].as_array().unwrap().len(), 1);
        assert_eq!(latest["rows"][0]["filed_date"], "2026-02-26");
        assert_eq!(latest["rows"][0]["revenue"], 35_200_000_000.0);
        assert_eq!(
            latest["rows"][0]["extra_metrics"]["data_center_revenue"]["value"],
            30900.0
        );

        // Undoing the amended batch restores the latest view to the original 10-Q.
        undo_batch(&w, &amended_id).unwrap();
        let after_undo = query_stored(
            &w,
            &["NVDA".into()],
            Some(Basis::Gaap),
            PeriodFilter::Quarterly,
            8,
            true,
            "2026-03-01",
        )
        .unwrap();
        assert_eq!(after_undo["rows"].as_array().unwrap().len(), 1);
        assert_eq!(after_undo["rows"][0]["filed_date"], "2025-08-27");
        assert_eq!(after_undo["rows"][0]["revenue"], 35_082_000_000.0);
    }

    #[test]
    fn accepts_balance_sheet_and_other_preset_numeric_fields_without_income_metrics() {
        let w = Warehouse::temporary();
        let saved = save_batch(
            &w,
            json!({
                "records": [
                    {
                        "symbol": "AAPL",
                        "fiscalYear": 2026,
                        "fiscalPeriod": "Q2",
                        "periodEnd": "2026-03-28",
                        "filedDate": "2026-05-01",
                        "amountUnit": "millions",
                        "totalAssets": 360_000,
                        "totalLiabilities": 290_000,
                        "stockholdersEquity": 70_000,
                        "totalDebt": 100_000,
                        "sourceType": "sec_filing",
                        "notes": "Balance-sheet-only filing extract"
                    },
                    {
                        "symbol": "MSFT",
                        "fiscalYear": 2026,
                        "fiscalPeriod": "Q3",
                        "periodEnd": "2026-03-31",
                        "filedDate": "2026-04-30",
                        "epsBasic": 3.46,
                        "sourceType": "earnings_release",
                        "notes": "EPS basic only"
                    },
                    {
                        "symbol": "NVDA",
                        "fiscalYear": 2027,
                        "fiscalPeriod": "Q1",
                        "periodEnd": "2026-04-26",
                        "filedDate": "2026-05-20",
                        "amountUnit": "millions",
                        "guidanceRevenueHigh": 45_000,
                        "sourceType": "earnings_release",
                        "notes": "Guidance high only"
                    }
                ]
            }),
            "codex",
        )
        .unwrap();
        assert_eq!(saved["inserted"], 3);

        let aapl = query_stored(
            &w,
            &["AAPL".into()],
            Some(Basis::Gaap),
            PeriodFilter::Quarterly,
            4,
            false,
            "2026-05-02",
        )
        .unwrap();
        assert_eq!(aapl["rows"][0]["total_assets"], 360_000_000_000.0);
        assert_eq!(aapl["rows"][0]["stockholders_equity"], 70_000_000_000.0);

        // Completely empty numeric/extra payload is still rejected.
        let empty_err = save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "AAPL",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q3",
                    "periodEnd": "2026-06-27",
                    "filedDate": "2026-08-01",
                    "sourceType": "sec_filing",
                    "notes": "No numeric metrics supplied"
                }]
            }),
            "codex",
        )
        .unwrap_err();
        assert!(
            empty_err.contains("至少需要提供一项有效财务或指引数值"),
            "{empty_err}"
        );
    }
}
