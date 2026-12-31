mod feed;
mod finnhub;
mod fred;
mod indicators;
mod mcp;
mod prices;
mod stooq;
mod treasury;
use crate::tools::{i18n_err, Caller, ConnectionSource, Registry, SourceTool, SHARED};
use crate::warehouse::{query, Warehouse};
use chrono::Utc;
pub use feed::Endpoint;
pub use mcp::McpInput;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::OnceCell;

type Result<T> = std::result::Result<T, String>;
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bar {
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub close: f64,
    pub volume: Option<i64>,
}

impl Bar {
    /// Builds a sanitized OHLCV bar: requires a positive finite `close`, filters non-positive
    /// prices, clears inverted `high < low` pairs, and discards negative volumes.
    pub(crate) fn sanitized(
        open: Option<f64>,
        high: Option<f64>,
        low: Option<f64>,
        close: f64,
        volume: Option<i64>,
    ) -> Option<Self> {
        if !close.is_finite() || close <= 0.0 {
            return None;
        }
        let pos = |v: Option<f64>| v.filter(|x| x.is_finite() && *x > 0.0);
        let open = pos(open);
        let (mut high, mut low) = (pos(high), pos(low));
        if let (Some(h), Some(l)) = (high, low) {
            if h < l {
                high = None;
                low = None;
            }
        }
        let volume = volume.filter(|v| *v >= 0);
        Some(Self {
            open,
            high,
            low,
            close,
            volume,
        })
    }
}
type History = BTreeMap<String, Bar>;
type CacheEntry = (Instant, Arc<OnceCell<Result<History>>>);
const SYMBOLS: [&str; 4] = ["MU", "NVDA", "AMD", "SPY"];

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Prices {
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
enum Period {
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
struct SingleStock {
    #[schemars(
        length(min = 1, max = 20),
        regex(pattern = r"^(?:\^[A-Za-z0-9]{2,10}|[A-Za-z0-9][A-Za-z0-9-]*(\.[A-Za-z]{1,4})?)$")
    )]
    symbol: String,
    #[serde(default)]
    #[schemars(default)]
    days: Period,
}
impl SingleStock {
    fn parameters(self) -> Result<(String, Option<usize>)> {
        let (symbol, _) = prices::classify_market_symbol(&self.symbol)?;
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
fn market() -> SourceTool {
    SourceTool::new(
        "market",
        "比较任意 2 至 6 只股票、ETF、指数或大宗商品的真实收盘走势（支持美股/ETF、^VIX/^GSPC/^HSI 等指数、0700.HK/7203.JP 等全球股票以及 XAUUSD/CL.F 等商品）。symbols 为代码数组，省略时默认比较 MU、NVDA、AMD、SPY。列名按传入的大写代码和对应的 代码_MA5 返回。共同交易日首日收盘价归一为 100，MA5 为同尺度五日均线。",
        SHARED,
        json!({"asOf":"date","rows":[{"date":"date","day":"MM-DD","MU":"number","NVDA":"number","AMD":"number","SPY":"number","MU_MA5":"number","NVDA_MA5":"number","AMD_MA5":"number","SPY_MA5":"number"}]}),
        |ctx, p: Prices| Box::pin(async move {
            let connection=ctx.connection.ok_or("error.sourceMissingConnection")?;
            let symbols=p.symbols.unwrap_or_else(||SYMBOLS.map(String::from).to_vec())
                .into_iter().map(|symbol| SingleStock{symbol,days:Period::default()}.parameters().map(|p|p.0))
                .collect::<Result<Vec<_>>>()?;
            if !(2..=6).contains(&symbols.len()) || symbols.iter().collect::<BTreeSet<_>>().len()!=symbols.len(){
                return Err("error.sourceMarketSymbols".into())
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
            let rows = comparison(&symbols,&histories, p.days as usize)?;
            Ok(json!({
                "asOf": rows.as_array().and_then(|r| r.last()).map(|r| &r["date"]),
                "rows": rows,
                "connection": connection.id,
                "providers": providers.into_iter().collect::<Vec<_>>(),
            }))
        })
    )
}
fn price_tools() -> Vec<SourceTool> {
    vec![
        SourceTool::new(
            "price_history",
            r#"统一的日线 OHLCV（open/high/low/close/volume）行情工具。支持美股与 ETF（如 NVDA、SPY、BRK-B）、主要指数（^VIX、^TNX、^GSPC、^NDX、^SOX、^HSI、^NKX、^DAX）、全球主要市场股票（如 0700.HK、7203.JP、AZN.UK、SAP.DE）及大宗商品/外汇（如 XAUUSD、CL.F、GC.F）。美股默认走 Yahoo Finance（失败时自动回退 Stooq），非美市场与商品自动路由 Stooq，统一落入本地 stock_daily。days 可选，默认 60 个交易日，支持 2 到 252 或 "1y"。可绘制 Candlestick K 线或 Chart("line", data.rows, "day", ["close"], "number", false, 210)。"#,
            SHARED,
            json!({"symbol":"string","currency":"string","asOf":"date",
                  "quote":{"symbol":"string","currency":"string","close":"number","from":"date","changePct":"number","count":"integer","requested":"integer | null"},
                  "rows":[{"date":"date","day":"MM-DD","open":"number | null","high":"number | null","low":"number | null","close":"number","volume":"integer | null","ma5":"number | null","ma20":"number | null"}]}),
            |ctx, p: SingleStock| {
                Box::pin(async move {
                    let (symbol, limit) = p.parameters()?;
                    let prices = ctx.sources.history(&symbol, ctx.epoch).await?;
                    let mut out = price_window(&symbol, &prices, limit)?;
                    let provider = ctx.sources.provider_for_symbol(&symbol);
                    out["providers"] = json!([provider]);
                    Ok(out)
                })
            },
        ),
        market(),
        indicators::indicator_tool(),
    ]
}

fn yahoo_finance(tools: Vec<SourceTool>) -> ConnectionSource {
    ConnectionSource {
        id: "yahoo".into(),
        name: "Yahoo Finance".into(),
        kind: "yahoo_finance",
        probe: json!({"name":"price_history","arguments":{"symbol":"SPY","days":2}}),
        summary: "美股、ETF 与主要指数日线 OHLCV（自动联动 Stooq 全球行情与备用源，统一入库 stock_daily）",
        external: true,
        tools,
    }
}
#[derive(Clone, Default, serde::Serialize, Deserialize)]
pub struct Config {
    disabled: BTreeSet<String>,
    feeds: Vec<feed::Feed>,
    #[serde(default)]
    mcps: Vec<mcp::McpSource>,
}
impl Config {
    fn registry(&self) -> (Arc<Registry>, Value) {
        let yahoo_enabled = !self.disabled.contains("yahoo");
        let stooq_enabled = !self.disabled.contains("stooq");
        let mut sources = vec![
            yahoo_finance(if yahoo_enabled { price_tools() } else { vec![] }),
            crate::sec::source(),
            crate::financials::source(),
            crate::portfolio::source(),
            crate::journal::source(),
            fred::source(),
            treasury::source(),
            finnhub::source(),
            stooq::source(if !yahoo_enabled && stooq_enabled {
                price_tools()
            } else {
                vec![]
            }),
        ];
        sources.extend(self.feeds.iter().map(feed::Feed::source));
        sources.extend(self.mcps.iter().map(mcp::McpSource::source));
        let available = Value::Array(
            sources
                .iter()
                .map(|s| {
                    let mut desc = json!(s);
                    desc["probe"] = s.probe.clone();
                    desc["summary"] = json!(s.summary);
                    desc["enabled"] = json!(!self.disabled.contains(&s.id));
                    if s.kind == "mcp" {
                        if let Some(m) = self.mcps.iter().find(|m| m.id == s.id) {
                            desc["mcp"] = m.metadata();
                        }
                    }
                    desc
                })
                .collect(),
        );
        sources.retain(|s| !self.disabled.contains(&s.id));
        if !sources.is_empty() {
            sources.push(query::source());
        }
        (Arc::new(Registry::new(sources)), available)
    }
}
struct Session {
    registry: Arc<Registry>,
    available: Value,
    config: Config,
    epoch: u64,
    online: bool,
    prices: HashMap<String, CacheEntry>,
}
impl Session {
    fn reset(&mut self) {
        self.epoch += 1;
        self.prices.clear();
    }
}
pub struct Sources {
    pub(crate) warehouse: Arc<Warehouse>,
    pub(crate) store: Option<crate::store::Store>,
    pub(crate) connection_dir: std::path::PathBuf,
    pub(crate) news: crate::news::NewsRuntime,
    pub(crate) http_yahoo: reqwest::Client,
    pub(crate) http_app: reqwest::Client,
    http_sec: Mutex<Option<(String, reqwest::Client)>>,
    pub(crate) mcp_cache: mcp::McpCache,
    session: Mutex<Session>,
    pub scripts: crate::scripts::Cache,
}
fn build_pooled_client(user_agent: &str, timeout_secs: u64) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(6)
        .user_agent(user_agent)
        .build()
        .map_err(|_| "error.httpClientInit".into())
}
#[cfg(test)]
impl Default for Sources {
    fn default() -> Self {
        Self::new(true)
    }
}
impl Sources {
    #[cfg(test)]
    pub fn new(online: bool) -> Self {
        Self::configured(online, Config::default())
    }
    #[cfg(test)]
    pub fn configured(online: bool, config: Config) -> Self {
        let warehouse = Warehouse::temporary();
        let dir = warehouse.test_directory().to_owned();
        Self::with_warehouse(online, config, warehouse, &dir).unwrap()
    }
    pub fn with_warehouse(
        online: bool,
        config: Config,
        warehouse: Warehouse,
        connection_dir: &std::path::Path,
    ) -> Result<Self> {
        let (registry, available) = config.registry();
        Ok(Self {
            warehouse: Arc::new(warehouse),
            store: None,
            connection_dir: connection_dir.to_owned(),
            news: crate::news::NewsRuntime::default(),
            http_yahoo: build_pooled_client("Mozilla/5.0 traday", 12)?,
            http_app: build_pooled_client("traday-desktop/0.1", 15)?,
            http_sec: Mutex::new(None),
            mcp_cache: mcp::McpCache::default(),
            scripts: Default::default(),
            session: Mutex::new(Session {
                registry,
                available,
                config,
                epoch: 0,
                online,
                prices: HashMap::new(),
            }),
        })
    }
    pub(crate) fn sec_client(&self, user_agent: &str) -> Result<reqwest::Client> {
        let mut guard = self.http_sec.lock().unwrap();
        if let Some((cached_ua, client)) = guard.as_ref() {
            if cached_ua == user_agent {
                return Ok(client.clone());
            }
        }
        let client = build_pooled_client(user_agent, 22).map_err(|_| "error.secClient")?;
        *guard = Some((user_agent.to_owned(), client.clone()));
        Ok(client)
    }
    pub fn with_news(mut self, news: crate::news::NewsRuntime) -> Self {
        self.news = news;
        self
    }
    pub fn with_store(mut self, store: crate::store::Store) -> Self {
        self.store = Some(store);
        self
    }
    pub(crate) fn finnhub_configured(&self) -> bool {
        self.news
            .resolve_finnhub_key(&self.connection_dir)
            .is_some()
    }
    pub fn catalog(&self) -> Value {
        let session = self.session.lock().unwrap();
        let mut available = session.available.clone();
        for entry in available.as_array_mut().unwrap() {
            if entry["enabled"] != true
                || (!session.online && entry["external"] == true)
                || entry["probe"].is_null()
            {
                entry.as_object_mut().unwrap().remove("probe");
            } else if entry["type"] == "https_json" {
                if let Some(id) = entry["id"].as_str() {
                    if let Ok(Some(plan)) = self.warehouse.plan(id) {
                        entry["schema"] = json!(plan);
                    }
                }
            }
        }
        json!({"epoch":session.epoch, "online":session.online,"available":available,
            "connections":session.registry.connections(Caller::Dashboard,session.online),
            "tools":session.registry.descriptors(Caller::Dashboard,session.online)})
    }
    fn active(&self, epoch: u64) -> Result<(Arc<Registry>, bool)> {
        let s = self.session.lock().unwrap();
        if s.epoch != epoch {
            return Err("error.sourceAuthChanged".into());
        }
        Ok((s.registry.clone(), s.online))
    }
    pub fn tool_specs(&self, caller: Caller, epoch: u64) -> Result<Vec<crate::tools::ToolSpec>> {
        let (registry, online) = self.active(epoch)?;
        Ok(registry.tool_specs(caller, online))
    }
    pub fn descriptors(&self, caller: Caller, epoch: u64) -> Result<Value> {
        let (registry, online) = self.active(epoch)?;
        Ok(registry.descriptors(caller, online))
    }
    pub fn connections(&self, caller: Caller, epoch: u64) -> Result<Value> {
        let (registry, online) = self.active(epoch)?;
        Ok(registry.connections(caller, online))
    }
    fn configure(
        &self,
        db: &crate::store::Store,
        epoch: u64,
        change: impl FnOnce(&mut Config) -> Result<()>,
    ) -> Result<Value> {
        let mut s = self.session.lock().unwrap();
        if s.epoch != epoch {
            return Err("error.connectionsChanged".into());
        }
        let mut next = s.config.clone();
        change(&mut next)?;
        let (registry, available) = next.registry();
        db.set_plane(&next)?;
        s.config = next;
        s.registry = registry;
        s.available = available;
        s.reset();
        self.scripts.clear();
        self.mcp_cache.clear();
        drop(s);
        Ok(self.catalog())
    }
    #[cfg(test)]
    pub async fn connect(
        &self,
        db: &crate::store::Store,
        epoch: u64,
        input: Endpoint,
    ) -> Result<Value> {
        self.connect_with(db, epoch, input, None).await
    }
    pub async fn connect_with(
        &self,
        db: &crate::store::Store,
        epoch: u64,
        input: Endpoint,
        designer: Option<crate::model::Designer>,
    ) -> Result<Value> {
        if !self.access(epoch)? {
            return Err("error.publicAccessOff".into());
        }
        let addr = input.validate()?;
        let _gate = self.warehouse.lock(&format!("new:{addr}")).await;
        self.access(epoch)?;
        {
            let s = self.session.lock().unwrap();
            if s.config.feeds.len() >= 12 {
                return Err("error.sourceTableLimit".into());
            }
            if s.config
                .feeds
                .iter()
                .any(|f| f.url == addr.as_str() && f.path == input.path.trim())
            {
                return Err("error.sourceTableDuplicate".into());
            }
        }
        let feed = feed::Feed::connect(self, epoch, input, designer).await?;
        let id = feed.id.clone();
        let result = self.configure(db, epoch, |config| {
            config.feeds.push(feed);
            Ok(())
        });
        if result.is_err() {
            self.warehouse.remove(&id)?
        }
        result
    }
    pub async fn connect_mcp(
        &self,
        db: &crate::store::Store,
        epoch: u64,
        input: McpInput,
    ) -> Result<Value> {
        let (url, external) = input.validate()?;
        let online = self.access(epoch)?;
        if external && !online {
            return Err("error.remoteOffline".into());
        }
        {
            let s = self.session.lock().unwrap();
            if s.config.mcps.len() >= mcp::MAX_SOURCES {
                return Err("error.mcpLimit".into());
            }
            if s.config.mcps.iter().any(|m| m.url == url.as_str()) {
                return Err("error.duplicate".into());
            }
        }
        let source = mcp::McpSource::connect(input, &self.connection_dir).await?;
        self.configure(db, epoch, |config| {
            config.mcps.push(source);
            Ok(())
        })
    }

    pub async fn refresh_mcp(
        &self,
        db: &crate::store::Store,
        epoch: u64,
        id: String,
    ) -> Result<Value> {
        let existing = {
            let s = self.session.lock().unwrap();
            if s.epoch != epoch {
                return Err("error.connectionsChanged".into());
            }
            let found = s
                .config
                .mcps
                .iter()
                .find(|m| m.id == id)
                .cloned()
                .ok_or("error.mcpMissing")?;
            if found.external && !s.online {
                return Err("error.refreshOffline".into());
            }
            found
        };
        let tools = existing.refresh_tools(&self.connection_dir).await?;
        self.configure(db, epoch, |config| {
            let entry = config
                .mcps
                .iter_mut()
                .find(|m| m.id == id)
                .ok_or("error.mcpMissing")?;
            entry.refresh(tools);
            Ok(())
        })
    }

    pub fn authorize_mcp(
        &self,
        db: &crate::store::Store,
        epoch: u64,
        id: &str,
        names: Vec<String>,
    ) -> Result<Value> {
        self.configure(db, epoch, |config| {
            config
                .mcps
                .iter_mut()
                .find(|m| m.id == id)
                .ok_or("mcp.changed")?
                .authorize(names.into_iter().collect())
        })
    }
    pub(crate) async fn run_mcp(
        &self,
        source_id: &str,
        remote_name: &str,
        args: Value,
        epoch: u64,
    ) -> Result<Value> {
        let source = {
            let s = self.session.lock().unwrap();
            if s.epoch != epoch || s.config.disabled.contains(source_id) {
                return Err("error.sourceMcpDisabled".into());
            }
            let found = s
                .config
                .mcps
                .iter()
                .find(|m| m.id == source_id)
                .cloned()
                .ok_or("error.mcpMissing")?;
            if found.external && !s.online {
                return Err("error.remoteOffline".into());
            }
            found
        };
        let cache_key = json!([epoch, source_id, remote_name, &args]).to_string();
        let cell = self.mcp_cache.result_cell(cache_key);
        let (_, result) = cell
            .get_or_try_init(|| async {
                let value = source
                    .invoke(
                        &self.connection_dir,
                        &self.mcp_cache,
                        epoch,
                        remote_name,
                        args,
                        || self.access(epoch).map(|_| ()),
                    )
                    .await?;
                Ok::<_, String>((Instant::now(), value))
            })
            .await?;
        self.access(epoch)?;
        Ok(result.clone())
    }

    pub fn set_source(
        &self,
        db: &crate::store::Store,
        epoch: u64,
        id: String,
        enabled: Option<bool>,
    ) -> Result<Value> {
        let mut removed_feed = false;
        let result = self.configure(db, epoch, |config| {
            let is_feed = config.feeds.iter().any(|f| f.id == id);
            let is_mcp = config.mcps.iter().any(|m| m.id == id);
            let custom = is_feed || is_mcp;
            if !custom
                && !matches!(
                    id.as_str(),
                    "yahoo"
                        | "sec"
                        | "fred"
                        | "treasury"
                        | "finnhub"
                        | "stooq"
                        | "financials"
                        | "portfolio"
                        | "journal"
                )
            {
                return Err("error.sourceNotFound".into());
            }
            match enabled {
                Some(false) => {
                    config.disabled.insert(id.clone());
                }
                Some(true) => {
                    config.disabled.remove(&id);
                }
                None if custom => {
                    if is_feed {
                        config.feeds.retain(|f| f.id != id);
                        removed_feed = true;
                    }
                    if is_mcp {
                        config.mcps.retain(|m| m.id != id);
                    }
                    config.disabled.remove(&id);
                }
                None => return Err("error.sourceBuiltinDisableOnly".into()),
            }
            Ok(())
        })?;
        if removed_feed {
            self.warehouse.remove(&id)?
        }
        Ok(result)
    }
    pub(crate) async fn sync_table(
        &self,
        id: &str,
        epoch: u64,
    ) -> Result<crate::warehouse::dataset::Plan> {
        let feed = {
            let s = self.session.lock().unwrap();
            if s.epoch != epoch || !s.online || s.config.disabled.contains(id) {
                return Err("error.sourceUnauthorized".into());
            }
            s.config
                .feeds
                .iter()
                .find(|f| f.id == id)
                .cloned()
                .ok_or("error.sourceNotConnected")?
        };
        let plan = feed.sync(self, epoch).await?;
        self.access(epoch)?;
        Ok(plan)
    }
    pub(crate) fn source_enabled(&self, id: &str, epoch: u64) -> Result<bool> {
        let s = self.session.lock().unwrap();
        if s.epoch != epoch || !s.online {
            return Err("error.sourceAuthChanged".into());
        }
        Ok(!s.config.disabled.contains(id))
    }

    pub(crate) fn enabled_price_sources(&self, epoch: u64) -> Result<Vec<&'static str>> {
        let s = self.session.lock().unwrap();
        if s.epoch != epoch || !s.online {
            return Err("error.sourceAuthChanged".into());
        }
        let mut out = Vec::with_capacity(2);
        if !s.config.disabled.contains("yahoo") {
            out.push("yahoo");
        }
        if !s.config.disabled.contains("stooq") {
            out.push("stooq");
        }
        Ok(out)
    }

    pub(crate) fn authorized(&self, epoch: u64) -> Result<BTreeMap<String, String>> {
        let s = self.session.lock().unwrap();
        if s.epoch != epoch || !s.online {
            return Err("error.sourceAuthChanged".into());
        }
        let mut tables = BTreeMap::new();
        let yahoo_on = !s.config.disabled.contains("yahoo");
        let stooq_on = !s.config.disabled.contains("stooq");
        match (yahoo_on, stooq_on) {
            (true, true) => {
                tables.insert("stock_daily".into(), "Yahoo Finance / Stooq".into());
            }
            (true, false) => {
                tables.insert("stock_daily".into(), "Yahoo Finance".into());
            }
            (false, true) => {
                tables.insert("stock_daily".into(), "Stooq".into());
            }
            (false, false) => {}
        }
        if !s.config.disabled.contains("sec") {
            tables.insert("sec_filings".into(), "SEC EDGAR".into());
            tables.insert("sec_submissions".into(), "SEC EDGAR".into());
            tables.insert("sec_insiders".into(), "SEC EDGAR".into());
        }
        if !s.config.disabled.contains("financials") {
            tables.insert("company_financials".into(), "公司财报库".into());
            tables.insert("company_financial_metrics".into(), "公司财报库".into());
        }
        if !s.config.disabled.contains("portfolio") {
            tables.insert("portfolio_holdings".into(), "持仓组合".into());
            tables.insert("portfolio_cash".into(), "持仓组合".into());
            tables.insert("portfolio_snapshots".into(), "持仓组合".into());
            tables.insert("portfolio_plans".into(), "持仓组合".into());
        }
        if !s.config.disabled.contains("fred") {
            tables.insert("macro_series".into(), "FRED".into());
        }
        if !s.config.disabled.contains("treasury") {
            tables.insert("treasury_data".into(), "US Treasury".into());
        }
        if !s.config.disabled.contains("finnhub") {
            tables.insert("finnhub_metrics".into(), "Finnhub".into());
            tables.insert("earnings_calendar".into(), "Finnhub".into());
            tables.insert("analyst_recommendations".into(), "Finnhub".into());
        }
        for f in &s.config.feeds {
            if !s.config.disabled.contains(&f.id) {
                tables.insert(f.id.clone(), f.name.clone());
            }
        }
        Ok(tables)
    }
    #[cfg(test)]
    pub fn allow_market(&self, allow: bool) -> Value {
        let mut s = self.session.lock().unwrap();
        s.online = allow;
        s.reset();
        self.scripts.clear();
        self.mcp_cache.clear();
        drop(s);
        self.catalog()
    }
    pub fn access(&self, epoch: u64) -> Result<bool> {
        let s = self.session.lock().unwrap();
        if s.epoch != epoch {
            Err("error.sourceAuthChanged".into())
        } else {
            Ok(s.online)
        }
    }
    pub async fn run(
        &self,
        caller: Caller,
        name: &str,
        args: Value,
        date: &str,
        epoch: u64,
    ) -> Result<Value> {
        self.active(epoch)?
            .0
            .run(self, caller, name, args, date, epoch)
            .await
    }
    pub(crate) async fn history(&self, symbol: &str, epoch: u64) -> Result<History> {
        let cell = {
            let mut s = self.session.lock().unwrap();
            if s.epoch != epoch || !s.online {
                return Err("error.sourceQuotesUnauthorized".into());
            }
            s.prices
                .retain(|_, entry| entry.0.elapsed() < Duration::from_secs(1800));
            s.prices
                .entry(symbol.into())
                .or_insert_with(|| (Instant::now(), Arc::default()))
                .1
                .clone()
        };
        let value = cell
            .get_or_init(|| self.sync_history(symbol, epoch))
            .await
            .clone();
        self.access(epoch)?;
        if value.is_err() {
            let mut s = self.session.lock().unwrap();
            if s.prices
                .get(symbol)
                .is_some_and(|v| Arc::ptr_eq(&v.1, &cell))
            {
                s.prices.remove(symbol);
            }
        }
        value
    }

    /// Loads daily closes for portfolio risk calculations. When online, refreshes via
    /// `history` (which honors `_sync` freshness stamps and skips HTTP when cached bars are
    /// already fresh) and falls back to cached local bars if synchronization fails.
    pub(crate) async fn closes_for_risk(
        &self,
        symbols: &[String],
        epoch: u64,
    ) -> BTreeMap<String, BTreeMap<String, f64>> {
        let online = self.access(epoch).unwrap_or(false);
        let since = Utc::now().date_naive() - chrono::Months::new(16);
        let mut out = BTreeMap::new();
        let mut unique = Vec::new();
        for raw in symbols {
            if let Ok(sym) = Self::validated_symbol(raw.clone()) {
                if !unique.contains(&sym) {
                    unique.push(sym);
                }
            }
        }
        for chunk in unique.chunks(4) {
            let futs = chunk
                .iter()
                .map(|sym| {
                    let sym = sym.clone();
                    Box::pin(async move {
                        let hist = if online {
                            match self.history(&sym, epoch).await {
                                Ok(h) => self
                                    .local_bars(&sym, since)
                                    .ok()
                                    .filter(|bars| !bars.is_empty())
                                    .or(Some(h)),
                                Err(_) => self.local_bars(&sym, since).ok(),
                            }
                        } else {
                            self.local_bars(&sym, since).ok()
                        };
                        (sym, hist)
                    })
                        as crate::warehouse::transport::BoxFuture<'_, (String, Option<History>)>
                })
                .collect();
            for (sym, hist) in crate::warehouse::transport::join_all(futs).await {
                if let Some(h) = hist {
                    let series: BTreeMap<String, f64> =
                        h.into_iter().map(|(d, b)| (d, b.close)).collect();
                    if !series.is_empty() {
                        out.insert(sym, series);
                    }
                }
            }
        }
        out
    }

    pub async fn journal_quotes(
        &self,
        symbols: Vec<String>,
        epoch: u64,
        cached_only: bool,
    ) -> Result<Value> {
        let online = self.access(epoch)?;
        let since = Utc::now().date_naive() - chrono::Months::new(6);
        let mut unique = Vec::new();
        for raw in symbols.into_iter().take(24) {
            if let Ok(sym) = Self::validated_symbol(raw) {
                if !unique.contains(&sym) {
                    unique.push(sym);
                }
            }
        }
        let mut quotes = serde_json::Map::new();
        for chunk in unique.chunks(4) {
            let results: Vec<(String, Option<History>)> = if online && !cached_only {
                let futs = chunk
                    .iter()
                    .map(|sym| {
                        let sym = sym.clone();
                        Box::pin(async move {
                            let hist = match self.history(&sym, epoch).await {
                                Ok(h) => Some(h),
                                Err(_) => self.local_bars(&sym, since).ok(),
                            };
                            (sym, hist)
                        })
                            as crate::warehouse::transport::BoxFuture<'_, (String, Option<History>)>
                    })
                    .collect();
                crate::warehouse::transport::join_all(futs).await
            } else {
                chunk
                    .iter()
                    .map(|sym| (sym.clone(), self.local_bars(sym, since).ok()))
                    .collect()
            };
            for (sym, hist) in results {
                let Some(h) = hist else { continue };
                if h.is_empty() {
                    continue;
                }
                let series: Vec<(&String, &Bar)> = h.iter().collect();
                let start = series.len().saturating_sub(60);
                let slice = &series[start..];
                let round = |x: f64| (x * 10000.).round() / 10000.;
                let (as_of, last) = slice[slice.len() - 1];
                let prev = if slice.len() >= 2 {
                    slice[slice.len() - 2].1.close
                } else {
                    last.close
                };
                let change_pct = if prev > 0.0 {
                    round(((last.close / prev) - 1.0) * 100.0)
                } else {
                    0.0
                };
                let sparkline: Vec<f64> = slice.iter().map(|(_, b)| round(b.close)).collect();
                quotes.insert(
                    sym.clone(),
                    json!({
                        "symbol": sym,
                        "asOf": as_of,
                        "close": round(last.close),
                        "prevClose": round(prev),
                        "changePct": change_pct,
                        "sparkline": sparkline,
                    }),
                );
            }
        }
        Ok(Value::Object(quotes))
    }
}
fn price_window(symbol: &str, history: &History, limit: Option<usize>) -> Result<Value> {
    if history.len() < 2 {
        return Err(i18n_err(
            "error.sourceInsufficientBars",
            json!({"symbol": symbol}),
        ));
    }
    let series: Vec<_> = history.iter().collect();
    let first = series.len().saturating_sub(limit.unwrap_or(series.len()));
    let round = |x: f64| (x * 10000.).round() / 10000.;
    let rows: Vec<_> = (first..series.len())
        .map(|i| {
            let (date, bar) = series[i];
            let mean = |n: usize| {
                (i + 1 >= n).then(|| {
                    round(
                        series[i + 1 - n..=i]
                            .iter()
                            .map(|(_, b)| b.close)
                            .sum::<f64>()
                            / n as f64,
                    )
                })
            };
            json!({
                "date": date,
                "day": &date[5..],
                "open": bar.open.map(round),
                "high": bar.high.map(round),
                "low": bar.low.map(round),
                "close": round(bar.close),
                "volume": bar.volume,
                "ma5": mean(5),
                "ma20": mean(20),
            })
        })
        .collect();
    let (as_of, last) = series[series.len() - 1];
    let (from, start) = series[first];
    let currency = prices::symbol_currency(symbol);
    Ok(json!({
        "symbol": symbol,
        "currency": currency,
        "asOf": as_of,
        "quote": {
            "symbol": symbol,
            "currency": currency,
            "close": round(last.close),
            "from": from,
            "changePct": round((last.close / start.close - 1.) * 100.),
            "count": rows.len(),
            "requested": limit,
        },
        "rows": rows
    }))
}
fn comparison(symbols: &[String], histories: &[History], n: usize) -> Result<Value> {
    let dates: Vec<_> = histories[0]
        .keys()
        .filter(|d| histories.iter().all(|h| h.contains_key(*d)))
        .collect();
    if dates.len() < n + 4 {
        return Err("error.sourceInsufficientCommonDays".into());
    }
    let first = dates.len() - n;
    let mut rows = vec![];
    for i in first..dates.len() {
        let mut row = json!({"date":dates[i],"day":&dates[i][5..]});
        for (ticker, h) in symbols.iter().zip(histories) {
            let scale = 10000. / h[dates[first]].close;
            row[ticker.as_str()] = json!((h[dates[i]].close * scale).round() / 100.);
            let sum: f64 = dates[i - 4..=i].iter().map(|d| h[*d].close).sum();
            row[format!("{ticker}_MA5")] = json!((sum / 5. * scale).round() / 100.);
        }
        rows.push(row)
    }
    Ok(json!(rows))
}
fn parse_yahoo(symbol: &str, data: &Value, now: chrono::DateTime<Utc>) -> Result<History> {
    let chart = &data["chart"]["result"][0];
    let meta = &chart["meta"];
    if meta["symbol"] != symbol {
        return Err(i18n_err(
            "error.sourceYahooMismatch",
            json!({"symbol": symbol}),
        ));
    }
    let is_index = prices::is_yahoo_index(symbol);
    let valid_type = if is_index {
        matches!(
            meta["instrumentType"].as_str(),
            Some("INDEX" | "EQUITY" | "ETF")
        )
    } else {
        meta["currency"] == "USD"
            && matches!(meta["instrumentType"].as_str(), Some("EQUITY" | "ETF"))
    };
    if !valid_type {
        return Err(i18n_err(
            "error.sourceUnsupportedSymbol",
            json!({"symbol": symbol}),
        ));
    }
    let timestamps = chart["timestamp"]
        .as_array()
        .ok_or("error.sourceMissingTimestamps")?;
    let quote = &chart["indicators"]["quote"][0];
    let closes = quote["close"]
        .as_array()
        .ok_or("error.sourceMissingCloses")?;
    let opens = quote["open"].as_array();
    let highs = quote["high"].as_array();
    let lows = quote["low"].as_array();
    let volumes = quote["volume"].as_array();
    let raw_f64 =
        |arr: Option<&Vec<Value>>, idx: usize| arr.and_then(|a| a.get(idx)).and_then(Value::as_f64);
    let mut prices = History::new();
    for (idx, (stamp, close)) in timestamps.iter().zip(closes).enumerate() {
        if let (Some(time), Some(close_v)) = (stamp.as_i64(), close.as_f64()) {
            if let Some(day) = chrono::DateTime::from_timestamp(time, 0) {
                if day > now
                    || (day.date_naive() == now.date_naive()
                        && meta["currentTradingPeriod"]["regular"]["end"]
                            .as_i64()
                            .is_none_or(|end| end > now.timestamp()))
                {
                    continue;
                }
                let volume = volumes.and_then(|a| a.get(idx)).and_then(|v| {
                    v.as_i64().or_else(|| {
                        v.as_f64()
                            .filter(|f| f.is_finite() && *f >= 0.0)
                            .map(|f| f.round() as i64)
                    })
                });
                if let Some(bar) = Bar::sanitized(
                    raw_f64(opens, idx),
                    raw_f64(highs, idx),
                    raw_f64(lows, idx),
                    close_v,
                    volume,
                ) {
                    prices.insert(day.date_naive().to_string(), bar);
                }
            }
        }
    }
    Ok(prices)
}

#[cfg(test)]
mod tests;
