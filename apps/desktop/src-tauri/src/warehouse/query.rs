//! SQLite adaptation of the OpenDashboards Postgres tools (MIT, Thesys).
//! lib/sources/postgres/{source,client}.ts at fb4d405ea49bd89138c652e19acebb38f8f1249e.
//! Keep the same caller split, bound parameters, columns/rows/truncated and row+1 check.
//! Do not hand the tool a writer, the app database or an unfiltered schema.
use super::{
    dataset::{bind, decode, ident},
    *,
};
use crate::{
    sources::Sources,
    tools::{Caller, ConnectionSource, Context, NoArgs, SourceTool, SHARED},
};
use rusqlite::{
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    params_from_iter, OpenFlags,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Query {
    #[schemars(length(min = 1, max = 8192))]
    sql: String,
    #[serde(default)]
    #[schemars(length(max = 64))]
    params: Vec<Value>,
    #[serde(default)]
    #[schemars(length(max = 6))]
    symbols: Vec<String>,
}
pub fn source() -> ConnectionSource {
    ConnectionSource {
        id: "warehouse".into(),
        name: "本地数据仓库".into(),
        kind: "sqlite",
        external: true,
        summary: "已授权的数据集",
        probe: Value::Null,
        tools: vec![
            SourceTool::new(
                "sqlite_tables",
                "列出已授权的本地表、列名、类型、主键和来源。仅供助手探索，业务数据用 sqlite_query。",
                &[Caller::Agent],
                json!({"rows":[{"schema":"string","table":"string","columns":"string","primaryKey":"string","provider":"string"}]}),
                |ctx, _:NoArgs| Box::pin(async move { describe(ctx) }),
            ),
            SourceTool::new(
                "sqlite_query",
                "查询本地数据仓库。仅一条 SQLite SELECT (含非递归 WITH)，仅限 sqlite_tables 列出的表。筛选值使用 ? 占位符和同序 params，计算列用 AS 取名。查询 stock_daily 或 sec_filings 时通过 symbols 指定要同步的代码（最多 6 个），留空仅读取已入仓记录。stock_daily 统一存储美股、指数、全球股票与商品日线 OHLCV（source 标明 yahoo 或 stooq）。sec_filings、sec_submissions、sec_insiders、company_financials、company_financial_metrics 均按披露日隔离未来信息；portfolio_holdings、portfolio_cash、portfolio_snapshots 存储用户同步的券商持仓、多币种现金和历史净值快照。先聚合，再返回展示需要的行。",
                SHARED,
                json!({"rows":[],"columns":[],"truncated":false,"asOf":"查询时刻"}),
                |ctx, q:Query| Box::pin(execute(ctx,q)),
            ),
        ],
    }
}

pub(super) struct PitView {
    pub(super) public: &'static str,
    pub(super) internal: &'static str,
    /// When `Some`, rows are filtered by `date_col <= cutoff` for Point-in-Time isolation.
    /// When `None`, the view exposes public columns while hiding internal columns without date cutoff.
    pub(super) date_col: Option<&'static str>,
    pub(super) columns: Option<&'static [&'static str]>,
    pub(super) hidden: &'static [&'static str],
    /// When set, keep only the latest disclosure version (`ORDER BY date_col DESC`)
    /// available on or before the PIT cutoff per partition key.
    pub(super) latest_by: Option<&'static [&'static str]>,
}

impl PitView {
    fn select_list(&self) -> String {
        match self.columns {
            Some(cols) => cols.join(","),
            None => "*".into(),
        }
    }
}

pub(super) const PIT_VIEWS: &[PitView] = &[
    PitView {
        public: "sec_filings",
        internal: "_filings",
        date_col: Some("filed"),
        columns: None,
        hidden: &[],
        latest_by: None,
    },
    PitView {
        public: "sec_submissions",
        internal: "_sec_submissions",
        date_col: Some("filed_date"),
        columns: None,
        hidden: &[],
        latest_by: None,
    },
    PitView {
        public: "sec_insiders",
        internal: "_sec_insiders",
        date_col: Some("filed_date"),
        columns: None,
        hidden: &[],
        latest_by: None,
    },
    PitView {
        public: "company_financials",
        internal: "_company_financials",
        date_col: Some("filed_date"),
        columns: Some(crate::financials::PUBLIC_FINANCIAL_COLUMNS),
        hidden: &["batch_id"],
        latest_by: Some(&["symbol", "fiscal_year", "fiscal_period", "basis"]),
    },
    PitView {
        public: "company_financial_metrics",
        internal: "_company_financial_metrics",
        date_col: Some("filed_date"),
        columns: Some(crate::financials::PUBLIC_METRIC_COLUMNS),
        hidden: &["batch_id"],
        latest_by: Some(&[
            "symbol",
            "fiscal_year",
            "fiscal_period",
            "basis",
            "metric_key",
        ]),
    },
    PitView {
        public: "portfolio_holdings",
        internal: "_portfolio_holdings",
        date_col: None,
        columns: Some(crate::portfolio::PUBLIC_HOLDING_COLUMNS),
        hidden: &["batch_id"],
        latest_by: None,
    },
    PitView {
        public: "portfolio_cash",
        internal: "_portfolio_cash",
        date_col: None,
        columns: Some(crate::portfolio::PUBLIC_CASH_COLUMNS),
        hidden: &["batch_id"],
        latest_by: None,
    },
    PitView {
        public: "portfolio_snapshots",
        internal: "_portfolio_snapshots",
        date_col: None,
        columns: Some(crate::portfolio::PUBLIC_SNAPSHOT_COLUMNS),
        hidden: &["batch_id"],
        latest_by: None,
    },
    PitView {
        public: "portfolio_plans",
        internal: "_portfolio_plans",
        date_col: None,
        columns: Some(crate::portfolio::PUBLIC_PLAN_COLUMNS),
        hidden: &[],
        latest_by: None,
    },
];

fn pit_view(table: &str) -> Option<&'static PitView> {
    PIT_VIEWS.iter().find(|v| v.public == table)
}

fn describe(ctx: Context<'_>) -> Result<Value> {
    let allowed = ctx.sources.authorized(ctx.epoch)?;
    ctx.sources.warehouse.with(|db| {
        let mut rows = vec![];
        for (table, name) in allowed {
            let pit = pit_view(&table);
            let internal = pit.map(|v| v.internal).unwrap_or(table.as_str());
            let hidden = pit.map(|v| v.hidden).unwrap_or(&[]);
            let mut stmt = db.prepare(&format!("PRAGMA table_info({})",ident(internal)))?;
            let mut cols = vec![];
            let mut keys = BTreeMap::new();
            let mut cursor = stmt.query([])?;
            while let Some(row) = cursor.next()? {
                let raw_col = row.get::<_, String>(1)?;
                if hidden.contains(&raw_col.as_str()) {
                    continue;
                }
                let column = ident(&raw_col);
                cols.push(format!("{} {}",column,row.get::<_,String>(2)?));
                let key = row.get::<_,u32>(5)?;
                if key > 0 { keys.insert(key, column); }
            }
            if !cols.is_empty() {
                rows.push(json!({"schema":"local","table":table,"provider":name,
                    "columns":cols.join(", "), "primaryKey":keys.into_values().collect::<Vec<_>>().join(", ")}));
            }
        }
        Ok(json!({"rows":rows}))
    })
}

type Allowed = BTreeMap<String, String>;
async fn execute(ctx: Context<'_>, mut req: Query) -> Result<Value> {
    req.sql = req.sql.trim().trim_end_matches(';').trim().to_owned();
    if req.sql.is_empty()
        || req.sql.len() > 8192
        || req.sql.contains([';', '\0'])
        || req.params.len() > 64
        || req.symbols.len() > 6
    {
        return Err("请提交一条只读查询，最多 64 个参数和 6 个股票代码".into());
    }
    let cutoff = if ctx.date.is_empty() {
        Utc::now().date_naive()
    } else {
        ctx.date
            .parse::<chrono::NaiveDate>()
            .ok()
            .filter(|d| *d <= Utc::now().date_naive())
            .ok_or("无效的财报披露日")?
    };
    let allowed = ctx.sources.authorized(ctx.epoch)?;
    let price_sources = ctx.sources.enabled_price_sources(ctx.epoch)?;
    let request = Arc::new(req);
    let warehouse = &ctx.sources.warehouse;
    let run = |check_only: bool, target_tables: Option<BTreeSet<String>>| {
        let path = warehouse.path.clone();
        let request = request.clone();
        let allowed = allowed.clone();
        let price_sources = price_sources.clone();
        let slots = warehouse.queries.clone();
        let limit = if ctx.caller == Caller::Agent {
            250
        } else {
            4096
        };
        async move {
            let permit = slots.acquire_owned().await.map_err(|_| "查询队列已关闭")?;
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                select(
                    &path,
                    allowed,
                    &price_sources,
                    target_tables.as_ref(),
                    (!check_only).then_some(cutoff),
                    &request,
                    limit,
                    check_only,
                )
            })
            .await
            .map_err(|_| "本地查询已中断")?
        }
    };
    // Resolve dependencies with SQLite's own parser before doing any I/O.
    let (tables, _) = run(true, None).await?;
    let symbols = request
        .symbols
        .iter()
        .cloned()
        .map(Sources::validated_symbol)
        .collect::<Result<BTreeSet<_>>>()?;
    if !symbols.is_empty() && !tables.contains("stock_daily") && !tables.contains("sec_filings") {
        return Err("symbols 仅适用于行情或财报表".into());
    }
    let mut sec_cache = None;
    for t in &tables {
        match t.as_str() {
            "stock_daily" => {
                if !symbols.is_empty() {
                    let futs = symbols
                        .iter()
                        .map(|sym| {
                            let sources = ctx.sources;
                            let epoch = ctx.epoch;
                            let sym = sym.as_str();
                            Box::pin(async move { sources.history(sym, epoch).await.map(|_| ()) })
                                as crate::warehouse::transport::BoxFuture<'_, Result<()>>
                        })
                        .collect();
                    crate::warehouse::transport::try_join_all(futs).await?;
                }
            }
            "sec_filings" => {
                if !symbols.is_empty() {
                    let tickers: Vec<_> = symbols.iter().cloned().collect();
                    sec_cache = crate::sec::fetch(ctx.sources, ctx.epoch, &tickers)
                        .await?
                        .cache;
                }
            }
            "sec_submissions"
            | "sec_insiders"
            | "company_financials"
            | "company_financial_metrics"
            | "portfolio_holdings"
            | "portfolio_cash"
            | "portfolio_snapshots"
            | "portfolio_plans"
            | "macro_series"
            | "treasury_data"
            | "finnhub_metrics"
            | "earnings_calendar"
            | "analyst_recommendations" => {}
            _ => {
                ctx.sources.sync_table(t, ctx.epoch).await?;
            }
        }
    }
    ctx.sources.access(ctx.epoch)?;
    let (actual, mut data) = run(false, Some(tables.clone())).await?;
    if actual != tables {
        return Err("数据集结构已变化，请重新查询".into());
    }
    if let Some(cache) = sec_cache {
        data["asOf"] = cache["observedAt"].clone();
        data["secCache"] = cache;
    } else {
        data["asOf"] = json!(Utc::now().to_rfc3339());
    }
    data["providers"] = json!(tables.iter().map(|t| &allowed[t]).collect::<BTreeSet<_>>());
    Ok(data)
}

fn scalar(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "abs"
            | "avg"
            | "coalesce"
            | "count"
            | "date"
            | "datetime"
            | "dense_rank"
            | "first_value"
            | "floor"
            | "ceil"
            | "ifnull"
            | "instr"
            | "julianday"
            | "lag"
            | "last_value"
            | "lead"
            | "length"
            | "like"
            | "lower"
            | "max"
            | "min"
            | "nullif"
            | "percent_rank"
            | "rank"
            | "round"
            | "row_number"
            | "strftime"
            | "substr"
            | "substring"
            | "sum"
            | "time"
            | "total"
            | "trim"
            | "typeof"
            | "unixepoch"
            | "upper"
            | "iif"
            | "ntile"
            | "cume_dist"
    )
}
#[allow(clippy::too_many_arguments)]
fn select(
    path: &Path,
    allowed: Allowed,
    price_sources: &[&'static str],
    target_tables: Option<&BTreeSet<String>>,
    cutoff: Option<chrono::NaiveDate>,
    q: &Query,
    limit: usize,
    check_only: bool,
) -> Result<(BTreeSet<String>, Value)> {
    let mut c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(db)?;
    c.busy_timeout(Duration::from_millis(500)).map_err(db)?;
    c.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")
        .map_err(db)?;
    let mut temp_only = BTreeSet::new();
    for v in PIT_VIEWS {
        if !allowed.contains_key(v.public) {
            continue;
        }
        // Preflight materializes empty schemas (instant); actual execution
        // materializes ONLY the PIT tables referenced by this query.
        if check_only {
            c.execute(
                &format!(
                    "CREATE TEMP TABLE {} AS SELECT {} FROM main.{} LIMIT 0",
                    ident(v.public),
                    v.select_list(),
                    ident(v.internal)
                ),
                [],
            )
            .map_err(db)?;
            temp_only.insert(v.public.to_owned());
        } else if target_tables.is_some_and(|t| t.contains(v.public)) {
            let cols = v.select_list();
            if let Some(date_col) = v.date_col {
                if let Some(day) = cutoff {
                    let stmt = if let Some(partition) = v.latest_by {
                        let part_sql = partition.join(",");
                        format!(
                            "CREATE TEMP TABLE {} AS SELECT {cols} FROM (SELECT {cols}, ROW_NUMBER() OVER (PARTITION BY {part_sql} ORDER BY {} DESC) AS _pit_rn FROM main.{} WHERE {}<=?1) WHERE _pit_rn = 1",
                            ident(v.public),
                            ident(date_col),
                            ident(v.internal),
                            ident(date_col),
                        )
                    } else {
                        format!(
                            "CREATE TEMP TABLE {} AS SELECT {cols} FROM main.{} WHERE {}<=?1",
                            ident(v.public),
                            ident(v.internal),
                            ident(date_col),
                        )
                    };
                    c.execute(&stmt, [day]).map_err(db)?;
                    temp_only.insert(v.public.to_owned());
                }
            } else {
                let stmt = format!(
                    "CREATE TEMP TABLE {} AS SELECT {cols} FROM main.{}",
                    ident(v.public),
                    ident(v.internal),
                );
                c.execute(&stmt, []).map_err(db)?;
                temp_only.insert(v.public.to_owned());
            }
        }
    }
    // When only one of Yahoo/Stooq is enabled, shadow stock_daily with a
    // source-filtered TEMP table and deny direct reads from main.stock_daily.
    if allowed.contains_key("stock_daily") && price_sources.len() == 1 {
        if check_only {
            c.execute(
                "CREATE TEMP TABLE \"stock_daily\" AS SELECT * FROM main.\"stock_daily\" LIMIT 0",
                [],
            )
            .map_err(db)?;
            temp_only.insert("stock_daily".to_owned());
        } else if target_tables.is_some_and(|t| t.contains("stock_daily")) {
            c.execute(
                "CREATE TEMP TABLE \"stock_daily\" AS SELECT * FROM main.\"stock_daily\" WHERE source=?1",
                [price_sources[0]],
            )
            .map_err(db)?;
            temp_only.insert("stock_daily".to_owned());
        }
    }
    c.execute_batch("PRAGMA query_only=ON").map_err(db)?;
    for (key, value) in [
        (Limit::SQLITE_LIMIT_ATTACHED, 0),
        (Limit::SQLITE_LIMIT_SQL_LENGTH, 8192),
        (Limit::SQLITE_LIMIT_LENGTH, 128 * 1024),
        (Limit::SQLITE_LIMIT_COLUMN, 64),
        (Limit::SQLITE_LIMIT_EXPR_DEPTH, 40),
        (Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 64),
        (Limit::SQLITE_LIMIT_COMPOUND_SELECT, 6),
        (Limit::SQLITE_LIMIT_VDBE_OP, 20000),
        (Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH, 256),
    ] {
        c.set_limit(key, value).map_err(db)?;
    }
    let reads = Arc::new(Mutex::new(BTreeSet::new()));
    let capture = reads.clone();
    c.authorizer(Some(move |ctx: AuthContext<'_>| {
        use Authorization::{Allow, Deny};
        match ctx.action {
            AuthAction::Select => Allow,
            AuthAction::Read { table_name, .. }
                if allowed.contains_key(table_name)
                    && !(temp_only.contains(table_name) && ctx.database_name == Some("main")) =>
            {
                capture.lock().unwrap().insert(table_name.to_owned());
                Allow
            }
            AuthAction::Function { function_name } if scalar(function_name) => Allow,
            _ => Deny,
        }
    }))
    .map_err(db)?;
    let start = Instant::now();
    let mut budget = 5000;
    c.progress_handler(
        1000,
        Some(move || {
            budget -= 1;
            budget <= 0 || start.elapsed() > Duration::from_millis(750)
        }),
    )
    .map_err(db)?;
    let mut stmt = c
        .prepare(&q.sql)
        .map_err(|e| format!("请检查数据源是否已停用或移除，并核对只读 SQL 和字段 · {e}"))?;
    let tables = reads.lock().unwrap().clone();
    if tables.is_empty()
        || !stmt.readonly()
        || stmt.is_explain() != 0
        || stmt.column_count() == 0
        || stmt.parameter_count() != q.params.len()
    {
        return Err("仅支持查询已授权数据表，请核对绑定参数".into());
    }
    let mut seen = BTreeSet::new();
    let columns = stmt
        .column_names()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    if columns.iter().any(|n| {
        n.is_empty()
            || n.len() > 128
            || matches!(n.as_str(), "__proto__" | "constructor" | "prototype")
            || !seen.insert(n.to_ascii_lowercase())
    }) {
        return Err("请用 AS 设置唯一、简短的列名".into());
    }
    let args = q.params.iter().map(bind).collect::<Result<Vec<_>>>()?;
    if check_only {
        return Ok((tables, Value::Null));
    }
    let mut cursor = stmt.query(params_from_iter(args)).map_err(db)?;
    let mut bytes = 0;
    let mut truncated = false;
    let mut rows = vec![];
    while let Some(row) = cursor
        .next()
        .map_err(|e| format!("查询中断，请检查 SQL 或缩小范围 · {e}"))?
    {
        if rows.len() == limit {
            truncated = true;
            break;
        }
        let mut out = json!({});
        for (i, n) in columns.iter().enumerate() {
            out[n] = decode(row.get_ref(i).map_err(db)?)?
        }
        bytes += out.to_string().len();
        if bytes > if limit == 250 { 56 * 1024 } else { 512 * 1024 } {
            if rows.is_empty() {
                return Err("单行数据过大，请缩小查询范围".into());
            }
            truncated = true;
            break;
        }
        rows.push(out)
    }
    Ok((
        tables,
        json!({"rows":rows,"columns":columns,"truncated":truncated}),
    ))
}
