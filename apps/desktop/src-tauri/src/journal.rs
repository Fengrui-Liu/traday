use crate::{
    store::Store,
    tools::{parse_validated, ToolSpec},
};
use chrono::{NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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

#[derive(
    Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS,
)]
#[serde(rename_all = "lowercase")]
pub enum Conviction {
    High,
    #[default]
    Medium,
    Low,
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
    pub kind: CatalystKind,
    #[serde(default)]
    pub note: String,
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
    pub conviction: Conviction,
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
    pub category: String,
    pub title: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub impact: String,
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

#[derive(Clone, Debug, Deserialize, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct JournalBundle {
    pub entries: Vec<JournalEntry>,
    pub days: Vec<JournalDay>,
    pub tickers: Vec<JournalTicker>,
}

const CHANGED: &str = "日记记录已经变化，请刷新后再试";

fn db(_: rusqlite::Error) -> String {
    "无法读写本机投资日记，请重试".into()
}

fn check_text(text: &str, limit: usize, required: bool, label: &str) -> Result<()> {
    if (required && text.trim().is_empty()) || text.chars().count() > limit || text.contains('\0') {
        return Err(format!("请检查{label}，必填项不能为空且不超过 {limit} 字"));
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
        return Err("请提供有效的标的代码（如 NVDA、MU、BRK-B、0700.HK）".into());
    }
    Ok(symbol)
}

fn check_date(raw: &str, required: bool, label: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        if required {
            return Err(format!("请填写{label}（格式 YYYY-MM-DD）"));
        }
        return Ok(String::new());
    }
    NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
        .map_err(|_| format!("{label}格式需为 YYYY-MM-DD"))?;
    Ok(trimmed.to_owned())
}

fn check_positive(v: Option<f64>, label: &str) -> Result<Option<f64>> {
    match v {
        None => Ok(None),
        Some(n) if n.is_finite() && n > 0.0 && n < 1_000_000_000.0 => Ok(Some(n)),
        _ => Err(format!("{label}必须是大于 0 的有效数字")),
    }
}

fn check_finite(v: Option<f64>, min: f64, max: f64, label: &str) -> Result<Option<f64>> {
    match v {
        None => Ok(None),
        Some(n) if n.is_finite() && (min..=max).contains(&n) => Ok(Some(n)),
        _ => Err(format!("{label}超出有效范围")),
    }
}

fn check_targets(bear: Option<f64>, base: Option<f64>, bull: Option<f64>) -> Result<()> {
    if let (Some(lo), Some(mid)) = (bear, base) {
        if lo > mid {
            return Err("三档目标价需满足：保守目标价 ≤ 基准目标价".into());
        }
    }
    if let (Some(mid), Some(hi)) = (base, bull) {
        if mid > hi {
            return Err("三档目标价需满足：基准目标价 ≤ 乐观目标价".into());
        }
    }
    if let (Some(lo), Some(hi)) = (bear, bull) {
        if lo > hi {
            return Err("三档目标价需满足：保守目标价 ≤ 乐观目标价".into());
        }
    }
    Ok(())
}

fn decode_entry(doc: String) -> Result<JournalEntry> {
    serde_json::from_str(&doc).map_err(|_| "日记记录无法解析".into())
}

fn decode_day(doc: String) -> Result<JournalDay> {
    serde_json::from_str(&doc).map_err(|_| "交易日分层记录无法解析".into())
}

fn decode_ticker(doc: String) -> Result<JournalTicker> {
    serde_json::from_str(&doc).map_err(|_| "标的元数据无法解析".into())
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

        Ok(JournalBundle {
            entries,
            days,
            tickers,
        })
    }

    pub fn journal_entry_history(&self, id: &str) -> Result<Vec<JournalEntry>> {
        Uuid::parse_str(id).map_err(|_| "无效的日记标识")?;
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
        Uuid::parse_str(&item.id).map_err(|_| "无效的日记标识")?;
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

        item.symbol = normalize_symbol(&item.symbol)?;
        item.session_date = check_date(&item.session_date, true, "交易日期")?;
        item.review_date = check_date(&item.review_date, false, "复核日期")?;
        item.company_name = item.company_name.trim().to_owned();
        item.summary = item.summary.trim().to_owned();
        item.analysis = item.analysis.trim().to_owned();
        item.invalidation = item.invalidation.trim().to_owned();
        item.review_note = item.review_note.trim().to_owned();
        item.source_quote = item.source_quote.trim().to_owned();

        check_text(&item.company_name, 80, false, "标的名称")?;
        check_text(&item.summary, 280, true, "核心判断摘要")?;
        check_text(&item.analysis, 6000, false, "分析详情")?;
        check_text(&item.invalidation, 600, false, "失效条件")?;
        check_text(&item.review_note, 80, false, "复核说明")?;
        check_text(&item.source_quote, 800, false, "用户原话")?;

        item.anchor_price = check_positive(item.anchor_price, "锚定现价")?;
        item.anchor_change_pct =
            check_finite(item.anchor_change_pct, -100.0, 1000.0, "当日涨跌幅")?;
        item.target_bear = check_positive(item.target_bear, "保守目标价")?;
        item.target_base = check_positive(item.target_base, "基准目标价")?;
        item.target_bull = check_positive(item.target_bull, "乐观目标价")?;
        check_targets(item.target_bear, item.target_base, item.target_bull)?;

        if item.tags.len() > 12 {
            return Err("最多 12 个标签".into());
        }
        for tag in &mut item.tags {
            *tag = tag.trim().to_owned();
            check_text(tag, 24, true, "标签")?;
        }
        if item.catalysts.len() > 12 {
            return Err("最多记录 12 条关键事件".into());
        }
        for c in &mut item.catalysts {
            c.title = c.title.trim().to_owned();
            c.date = check_date(&c.date, false, "事件日期")?;
            c.note = c.note.trim().to_owned();
            check_text(&c.title, 100, true, "事件标题")?;
            check_text(&c.note, 240, false, "事件备注")?;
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
            return Err(format!(
                "{} 在 {} 已有记录，请在原记录上修订以保留版本历史",
                item.symbol, item.session_date
            ));
        }

        if item.previous_stance.is_none() {
            item.previous_stance =
                infer_previous_stance(&tx, &item.symbol, &item.session_date, &item.id)?;
        }

        item.revision += 1;
        item.updated_at = Utc::now().to_rfc3339();
        let doc = serde_json::to_string(&item).map_err(|_| "无法序列化日记记录")?;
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
                    serde_json::to_string(&ticker).map_err(|_| "无法保存标的元数据")?
                ],
            )
            .map_err(db)?;
        }

        tx.commit().map_err(db)?;
        Ok(Some(item))
    }

    pub fn save_journal_day(&self, mut day: JournalDay) -> Result<JournalDay> {
        day.session_date = check_date(&day.session_date, true, "交易日期")?;
        day.headline = day.headline.trim().to_owned();
        day.market_note = day.market_note.trim().to_owned();
        check_text(&day.headline, 120, false, "当日概览标题")?;
        check_text(&day.market_note, 600, false, "市场摘要")?;
        if day.shared_events.len() > 12 {
            return Err("共享事件最多 12 条".into());
        }
        for ev in &mut day.shared_events {
            ev.category = ev.category.trim().to_owned();
            ev.title = ev.title.trim().to_owned();
            ev.date = check_date(&ev.date, false, "共享事件日期")?;
            ev.impact = ev.impact.trim().to_owned();
            check_text(&ev.category, 20, true, "事件分类")?;
            check_text(&ev.title, 100, true, "事件标题")?;
            check_text(&ev.impact, 300, false, "传导影响")?;
        }
        if day.macro_judgments.len() > 12 {
            return Err("宏观与板块判断最多 12 条".into());
        }
        for item in &mut day.macro_judgments {
            item.title = item.title.trim().to_owned();
            item.rationale = item.rationale.trim().to_owned();
            check_text(&item.title, 120, true, "判断标题")?;
            check_text(&item.rationale, 800, true, "判断依据")?;
        }
        day.updated_at = Utc::now().to_rfc3339();
        let conn = self.conn()?;
        let doc = serde_json::to_string(&day).map_err(|_| "无法序列化交易日记录")?;
        conn.execute(
            "INSERT INTO journal_days(session_date,document) VALUES(?1,?2)
             ON CONFLICT(session_date) DO UPDATE SET document=excluded.document",
            params![&day.session_date, doc],
        )
        .map_err(db)?;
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
        check_text(&ticker.company_name, 80, false, "公司名称")?;
        check_text(&ticker.next_catalyst, 100, false, "关键事件")?;
        ticker.pe = check_finite(ticker.pe, -10000.0, 100000.0, "PE")?;
        ticker.forward_pe = check_finite(ticker.forward_pe, -10000.0, 100000.0, "Fwd PE")?;
        ticker.weight_pct = check_finite(ticker.weight_pct, 0.0, 100.0, "仓位占比")?;
        ticker.updated_at = Utc::now().to_rfc3339();
        let doc = serde_json::to_string(&ticker).map_err(|_| "无法序列化标的元数据")?;
        conn.execute(
            "INSERT INTO journal_tickers(symbol,document) VALUES(?1,?2)
             ON CONFLICT(symbol) DO UPDATE SET document=excluded.document",
            params![&ticker.symbol, doc],
        )
        .map_err(db)?;
        Ok(Some(ticker))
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
    #[ts(optional = nullable)]
    pub conviction: Conviction,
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
    #[schemars(length(max = 800))]
    #[ts(optional = nullable)]
    pub quote: String,
}

impl JournalProposal {
    pub fn validate(&mut self, default_date: &str) -> Result<()> {
        self.symbol = normalize_symbol(&self.symbol)?;
        self.company_name = self.company_name.trim().to_owned();
        if self.session_date.trim().is_empty() {
            self.session_date = if default_date.trim().is_empty() {
                Utc::now().format("%Y-%m-%d").to_string()
            } else {
                default_date.trim().to_owned()
            };
        }
        self.session_date = check_date(&self.session_date, true, "交易日期")?;
        self.review_date = check_date(&self.review_date, false, "复核日期")?;
        self.summary = self.summary.trim().to_owned();
        self.analysis = self.analysis.trim().to_owned();
        self.invalidation = self.invalidation.trim().to_owned();
        self.review_note = self.review_note.trim().to_owned();
        self.quote = self.quote.trim().to_owned();
        check_text(&self.company_name, 80, false, "标的名称")?;
        check_text(&self.summary, 280, true, "核心判断摘要")?;
        check_text(&self.analysis, 6000, false, "分析详情")?;
        check_text(&self.invalidation, 600, false, "失效条件")?;
        check_text(&self.review_note, 80, false, "复核说明")?;
        check_text(&self.quote, 800, false, "用户原话")?;
        self.anchor_price = check_positive(self.anchor_price, "锚定现价")?;
        self.anchor_change_pct =
            check_finite(self.anchor_change_pct, -100.0, 1000.0, "当日涨跌幅")?;
        self.target_bear = check_positive(self.target_bear, "保守目标价")?;
        self.target_base = check_positive(self.target_base, "基准目标价")?;
        self.target_bull = check_positive(self.target_bull, "乐观目标价")?;
        check_targets(self.target_bear, self.target_base, self.target_bull)?;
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
                "读取用户在 Traday 投资日记中的标的判断记录、三档目标价（保守/基准/乐观）、失效条件、复核日期、标的 PE/Fwd PE 与交易日分层分析。可按 symbol 或 sessionDate 筛选，支持复盘、对比历史判断或红队反驳。",
            ),
            ToolSpec::agent::<JournalProposal>(
                "propose_journal_entry",
                "当用户要求记录、更新某只标的的投资日记判断、立场（holding/focused/watching/abandoned）、三档目标价（targetBear/targetBase/targetBull）、失效条件或复核日期时调用。严禁编造非标准指标；仅供用户确认，不会直接写入数据库。",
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

    pub fn proposal(&self, args: Value, default_date: &str) -> Result<JournalProposal> {
        let mut draft: JournalProposal = parse_validated(args)?;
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
        "conviction": e.conviction,
        "anchorPrice": e.anchor_price,
        "anchorChangePct": e.anchor_change_pct,
        "targetBear": e.target_bear,
        "targetBase": e.target_base,
        "targetBull": e.target_bull,
        "summary": e.summary,
        "analysis": e.analysis,
        "invalidation": e.invalidation,
        "reviewDate": e.review_date,
        "reviewNote": e.review_note,
        "catalysts": e.catalysts,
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
            conviction: Conviction::High,
            anchor_price: Some(96.20),
            anchor_change_pct: Some(-11.3),
            target_bear: Some(84.0),
            target_base: Some(102.0),
            target_bull: Some(118.0),
            summary: "消费级 NAND 拖累毛利指引，放弃左侧抄底。".into(),
            analysis: "等待 1 月中旬合约价确认底部。".into(),
            invalidation: "毛利指引回升至 >= 38%".into(),
            review_date: "2027-01-15".into(),
            review_note: "01-15 合约价".into(),
            catalysts: vec![JournalCatalyst {
                title: "行业 DRAM/NAND 合约价更新".into(),
                date: "2027-01-15".into(),
                kind: CatalystKind::Upcoming,
                note: "核心复核锚点".into(),
            }],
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
            )
            .unwrap();
        assert_eq!(draft.symbol, "MU");
        assert_eq!(draft.session_date, "2026-12-23");
    }
}
