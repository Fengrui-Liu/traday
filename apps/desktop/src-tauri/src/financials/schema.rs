use rusqlite::types::FromSqlError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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

pub(super) const FINANCIAL_NUMERIC_COLUMNS: &[&str] = &[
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

pub(super) const FINANCIAL_PROVENANCE_COLUMNS: &[&str] = &[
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
    pub(super) fn multiplier(self) -> f64 {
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
    pub(super) fn multiplier(self) -> f64 {
        match self {
            Self::Ones => 1.0,
            Self::Thousands => 1_000.0,
            Self::Millions => 1_000_000.0,
        }
    }
}

#[derive(
    Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum Basis {
    #[serde(rename = "GAAP")]
    Gaap,
    #[serde(rename = "Non-GAAP")]
    NonGaap,
    #[serde(rename = "IFRS")]
    Ifrs,
}

impl Basis {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gaap => "GAAP",
            Self::NonGaap => "Non-GAAP",
            Self::Ifrs => "IFRS",
        }
    }

    pub(super) fn from_db(raw: &str) -> rusqlite::Result<Self> {
        match raw {
            "GAAP" => Ok(Self::Gaap),
            "Non-GAAP" => Ok(Self::NonGaap),
            "IFRS" => Ok(Self::Ifrs),
            other => Err(rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(FromSqlError::Other(
                    format!("unknown basis: {other}").into(),
                )),
            )),
        }
    }
}

#[derive(
    Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum FiscalPeriod {
    Q1,
    Q2,
    Q3,
    Q4,
    FY,
}

impl FiscalPeriod {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Q1 => "Q1",
            Self::Q2 => "Q2",
            Self::Q3 => "Q3",
            Self::Q4 => "Q4",
            Self::FY => "FY",
        }
    }

    pub const fn is_annual(self) -> bool {
        matches!(self, Self::FY)
    }

    pub(super) fn from_db(raw: &str) -> rusqlite::Result<Self> {
        match raw {
            "Q1" => Ok(Self::Q1),
            "Q2" => Ok(Self::Q2),
            "Q3" => Ok(Self::Q3),
            "Q4" => Ok(Self::Q4),
            "FY" => Ok(Self::FY),
            other => Err(rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(FromSqlError::Other(
                    format!("unknown fiscal_period: {other}").into(),
                )),
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceType {
    SecXbrl,
    SecFiling,
    EarningsRelease,
    InvestorPresentation,
    WebVerified,
}

impl SourceType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SecXbrl => "sec_xbrl",
            Self::SecFiling => "sec_filing",
            Self::EarningsRelease => "earnings_release",
            Self::InvestorPresentation => "investor_presentation",
            Self::WebVerified => "web_verified",
        }
    }

    pub(super) fn from_db(raw: &str) -> rusqlite::Result<Self> {
        match raw {
            "sec_xbrl" => Ok(Self::SecXbrl),
            "sec_filing" => Ok(Self::SecFiling),
            "earnings_release" => Ok(Self::EarningsRelease),
            "investor_presentation" => Ok(Self::InvestorPresentation),
            "web_verified" => Ok(Self::WebVerified),
            other => Err(rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(FromSqlError::Other(
                    format!("unknown source_type: {other}").into(),
                )),
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Verification {
    AiExtracted,
    SecMatched,
}

impl Verification {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::AiExtracted => "ai_extracted",
            Self::SecMatched => "sec_matched",
        }
    }

    pub(super) fn from_db(raw: &str) -> rusqlite::Result<Self> {
        match raw {
            "ai_extracted" => Ok(Self::AiExtracted),
            "sec_matched" => Ok(Self::SecMatched),
            other => Err(rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(FromSqlError::Other(
                    format!("unknown verification: {other}").into(),
                )),
            )),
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
    #[schemars(length(min = 1, max = 16))]
    pub symbol: String,
    #[schemars(range(min = 1990, max = 2100))]
    pub fiscal_year: i64,
    pub fiscal_period: FiscalPeriod,
    #[serde(default)]
    pub period_start: Option<String>,
    #[schemars(regex(pattern = r"^\d{4}-\d{2}-\d{2}$"))]
    pub period_end: String,
    #[schemars(regex(pattern = r"^\d{4}-\d{2}-\d{2}$"))]
    pub filed_date: String,
    #[serde(default = "default_currency")]
    #[schemars(length(min = 3, max = 3))]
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
pub(super) struct StoredFinancial {
    pub symbol: String,
    pub fiscal_year: i64,
    pub fiscal_period: FiscalPeriod,
    pub basis: Basis,
    pub period_start: Option<String>,
    pub period_end: String,
    pub filed_date: String,
    pub currency: String,
    pub form: String,
    pub revenue: Option<f64>,
    pub cost_of_revenue: Option<f64>,
    pub gross_profit: Option<f64>,
    pub r_and_d: Option<f64>,
    pub sga: Option<f64>,
    pub operating_income: Option<f64>,
    pub ebitda: Option<f64>,
    pub net_income: Option<f64>,
    pub eps_basic: Option<f64>,
    pub eps_diluted: Option<f64>,
    pub sbc: Option<f64>,
    pub operating_cash_flow: Option<f64>,
    pub capex: Option<f64>,
    pub free_cash_flow: Option<f64>,
    pub share_buybacks: Option<f64>,
    pub dividends_paid: Option<f64>,
    pub cash_and_short_term_investments: Option<f64>,
    pub total_debt: Option<f64>,
    pub accounts_receivable: Option<f64>,
    pub inventory: Option<f64>,
    pub deferred_revenue: Option<f64>,
    pub total_assets: Option<f64>,
    pub total_liabilities: Option<f64>,
    pub stockholders_equity: Option<f64>,
    pub shares_diluted: Option<f64>,
    pub gross_margin_pct: Option<f64>,
    pub operating_margin_pct: Option<f64>,
    pub net_margin_pct: Option<f64>,
    pub fcf_margin_pct: Option<f64>,
    pub guidance_revenue_low: Option<f64>,
    pub guidance_revenue_high: Option<f64>,
    pub guidance_eps_low: Option<f64>,
    pub guidance_eps_high: Option<f64>,
    pub accession: String,
    pub source_url: String,
    pub source_type: SourceType,
    pub reported_by: String,
    pub verification: Verification,
    pub notes: String,
    pub batch_id: String,
    pub observed_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct StoredMetric {
    pub symbol: String,
    pub fiscal_year: i64,
    pub fiscal_period: FiscalPeriod,
    pub basis: Basis,
    pub metric_key: String,
    pub filed_date: String,
    pub metric_label: String,
    pub metric_group: String,
    pub value: f64,
    pub unit: String,
    pub source_url: String,
    pub note: String,
    pub batch_id: String,
    pub observed_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FinancialKey {
    pub symbol: String,
    pub fiscal_year: i64,
    pub fiscal_period: String,
    pub basis: String,
    #[serde(default)]
    pub filed_date: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct MetricKey {
    pub symbol: String,
    pub fiscal_year: i64,
    pub fiscal_period: String,
    pub basis: String,
    pub metric_key: String,
    #[serde(default)]
    pub filed_date: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct BatchSnapshot {
    pub prior_financials: Vec<StoredFinancial>,
    pub prior_metrics: Vec<StoredMetric>,
    #[serde(default)]
    pub written_financials: Vec<FinancialKey>,
    #[serde(default)]
    pub written_metrics: Vec<MetricKey>,
}

#[derive(Deserialize, JsonSchema, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(super) enum PeriodFilter {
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
pub(super) struct QueryFinancialsArgs {
    #[schemars(length(min = 1, max = 6))]
    pub symbols: Vec<String>,
    #[serde(default)]
    pub basis: Option<Basis>,
    #[serde(default)]
    pub period_type: PeriodFilter,
    #[serde(default = "default_limit")]
    #[schemars(range(min = 1, max = 24))]
    pub limit: usize,
    #[serde(default = "default_true")]
    pub include_metrics: bool,
}
