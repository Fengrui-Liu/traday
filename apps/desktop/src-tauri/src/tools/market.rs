//! Market price history, multi-symbol comparison, and technical indicator tools.
use super::{indicators, SourceTool, SHARED};
use crate::{
    model::Result,
    sources::{classify_market_symbol, comparison, price_window, History, SYMBOLS},
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PricesArgs {
    days: Window,
    #[serde(default)]
    #[schemars(length(min = 2, max = 6))]
    symbols: Option<Vec<String>>,
}

#[derive(Deserialize, JsonSchema)]
enum Window {
    #[serde(rename = "5")]
    Five = 5,
    #[serde(rename = "20")]
    Twenty = 20,
    #[serde(rename = "60")]
    Sixty = 60,
}

#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum Period {
    Count(#[schemars(range(min = 2, max = 252))] u16),
    Label(
        #[schemars(regex(pattern = r"^(?:[2-9]|[1-9][0-9]|1[0-9]{2}|2[0-4][0-9]|25[0-2]|1y)$"))]
        String,
    ),
}

impl Default for Period {
    fn default() -> Self {
        Self::Count(60)
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SingleStockArgs {
    #[schemars(
        length(min = 1, max = 20),
        regex(pattern = r"^(?:\^[A-Za-z0-9]{2,10}|[A-Za-z0-9][A-Za-z0-9-]*(\.[A-Za-z]{1,4})?)$")
    )]
    pub(crate) symbol: String,
    #[serde(default)]
    #[schemars(default)]
    pub(crate) days: Period,
}

impl SingleStockArgs {
    pub(crate) fn parameters(self) -> Result<(String, Option<usize>)> {
        let (symbol, _) = classify_market_symbol(&self.symbol)?;
        let limit = match self.days {
            Period::Label(s) if s == "1y" => None,
            other => {
                let n = match other {
                    Period::Count(n) => Some(n),
                    Period::Label(s) => s.parse::<u16>().ok().filter(|n| n.to_string() == s),
                };
                Some(
                    n.filter(|n| (2..=252).contains(n))
                        .ok_or("error.sourceDaysRange")? as usize,
                )
            }
        };
        Ok((symbol, limit))
    }
}

fn market_tool() -> SourceTool {
    SourceTool::new(
        "market",
        "比较任意 2 至 6 只股票、ETF、指数或大宗商品的真实收盘走势（支持美股/ETF、^VIX/^GSPC/^HSI 等指数、0700.HK/7203.JP 等全球股票以及 XAUUSD/CL.F 等商品）。symbols 为代码数组，省略时默认比较 MU、NVDA、AMD、SPY。列名按传入的大写代码和对应的 代码_MA5 返回。共同交易日首日收盘价归一为 100，MA5 为同尺度五日均线。",
        SHARED,
        json!({"asOf":"date","rows":[{"date":"date","day":"MM-DD","MU":"number","NVDA":"number","AMD":"number","SPY":"number","MU_MA5":"number","NVDA_MA5":"number","AMD_MA5":"number","SPY_MA5":"number"}]}),
        |ctx, p: PricesArgs| {
            Box::pin(async move {
                let connection = ctx.connection.ok_or("error.sourceMissingConnection")?;
                let symbols = p
                    .symbols
                    .unwrap_or_else(|| SYMBOLS.map(String::from).to_vec())
                    .into_iter()
                    .map(|symbol| {
                        SingleStockArgs {
                            symbol,
                            days: Period::default(),
                        }
                        .parameters()
                        .map(|p| p.0)
                    })
                    .collect::<Result<Vec<_>>>()?;
                if !(2..=6).contains(&symbols.len())
                    || symbols.iter().collect::<BTreeSet<_>>().len() != symbols.len()
                {
                    return Err("error.sourceMarketSymbols".into());
                }
                let futs = symbols
                    .iter()
                    .map(|sym| {
                        let sources = ctx.sources;
                        let epoch = ctx.epoch;
                        let sym = sym.as_str();
                        Box::pin(async move { sources.history(sym, epoch).await })
                            as crate::warehouse::transport::BoxFuture<'_, Result<History>>
                    })
                    .collect();
                let histories = crate::warehouse::transport::try_join_all(futs).await?;
                let providers: BTreeSet<&'static str> = symbols
                    .iter()
                    .map(|s| ctx.sources.provider_for_symbol(s))
                    .collect();
                let rows = comparison(&symbols, &histories, p.days as usize)?;
                Ok(json!({
                    "asOf": rows.as_array().and_then(|r| r.last()).map(|r| &r["date"]),
                    "rows": rows,
                    "connection": connection.id,
                    "providers": providers.into_iter().collect::<Vec<_>>(),
                }))
            })
        },
    )
}

fn price_history_tool() -> SourceTool {
    SourceTool::new(
        "price_history",
        r#"统一的日线 OHLCV（open/high/low/close/volume）行情工具。支持美股与 ETF（如 NVDA、SPY、BRK-B）、主要指数（^VIX、^TNX、^GSPC、^NDX、^SOX、^HSI、^NKX、^DAX）、全球主要市场股票（如 0700.HK、7203.JP、AZN.UK、SAP.DE）及大宗商品/外汇（如 XAUUSD、CL.F、GC.F）。美股默认走 Yahoo Finance（失败时自动回退 Stooq），非美市场与商品自动路由 Stooq，统一落入本地 stock_daily。days 可选，默认 60 个交易日，支持 2 到 252 或 "1y"。可绘制 Candlestick K 线或 Chart("line", data.rows, "day", ["close"], "number", false, 210)。"#,
        SHARED,
        json!({"symbol":"string","currency":"string","asOf":"date",
              "quote":{"symbol":"string","currency":"string","close":"number","from":"date","changePct":"number","count":"integer","requested":"integer | null"},
              "rows":[{"date":"date","day":"MM-DD","open":"number | null","high":"number | null","low":"number | null","close":"number","volume":"integer | null","ma5":"number | null","ma20":"number | null"}]}),
        |ctx, p: SingleStockArgs| {
            Box::pin(async move {
                let (symbol, limit) = p.parameters()?;
                let prices = ctx.sources.history(&symbol, ctx.epoch).await?;
                let mut out = price_window(&symbol, &prices, limit)?;
                let provider = ctx.sources.provider_for_symbol(&symbol);
                out["providers"] = json!([provider]);
                Ok(out)
            })
        },
    )
}

pub(crate) fn price_tools() -> Vec<SourceTool> {
    vec![
        price_history_tool(),
        market_tool(),
        indicators::indicator_tool(),
    ]
}
