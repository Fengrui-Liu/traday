//! Local SQLite warehouse discovery and bounded read-only SQL query tools.
use super::{Caller, ConnectionSource, NoArgs, SourceTool, SHARED};
use crate::warehouse::query::{describe, execute};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SqlQueryArgs {
    #[schemars(length(min = 1, max = 8192))]
    pub(crate) sql: String,
    #[serde(default)]
    #[schemars(length(max = 64))]
    pub(crate) params: Vec<Value>,
    #[serde(default)]
    #[schemars(length(max = 6))]
    pub(crate) symbols: Vec<String>,
}

pub(crate) fn source() -> ConnectionSource {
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
                |ctx, _: NoArgs| Box::pin(async move { describe(ctx) }),
            ),
            SourceTool::new(
                "sqlite_query",
                "查询本地数据仓库。仅一条 SQLite SELECT (含非递归 WITH)，仅限 sqlite_tables 列出的表。筛选值使用 ? 占位符和同序 params，计算列用 AS 取名。查询 stock_daily 或 sec_filings 时通过 symbols 指定要同步的代码（最多 6 个），留空仅读取已入仓记录。stock_daily 统一存储美股、指数、全球股票与商品日线 OHLCV（source 标明 yahoo 或 stooq）。sec_filings、sec_submissions、sec_insiders、company_financials、company_financial_metrics 均按披露日隔离未来信息；portfolio_holdings、portfolio_cash、portfolio_snapshots 存储用户同步的券商持仓、多币种现金和历史净值快照。先聚合，再返回展示需要的行。",
                SHARED,
                json!({"rows":[],"columns":[],"truncated":false,"asOf":"查询时刻"}),
                |ctx, q: SqlQueryArgs| Box::pin(execute(ctx, q)),
            ),
        ],
    }
}
