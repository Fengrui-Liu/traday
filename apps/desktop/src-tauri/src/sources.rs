mod feed;
mod mcp;
mod prices;
use crate::tools::{Caller, ConnectionSource, Registry, SourceTool, SHARED};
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
type History = BTreeMap<String, f64>;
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
        length(min = 1, max = 15),
        regex(pattern = r"^[A-Za-z][A-Za-z0-9]*(-[A-Za-z0-9]+)*$")
    )]
    symbol: String,
    #[serde(default)]
    #[schemars(default)]
    days: Period,
}
impl SingleStock {
    fn parameters(self) -> Result<(String, Option<usize>)> {
        let symbol = self.symbol.to_ascii_uppercase();
        // Only US Yahoo tickers. A path, query, or URL must never come from the model.
        let valid = symbol.len() <= 15
            && symbol
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_uppercase)
            && symbol.split('-').all(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            });
        if !valid {
            return Err("请提供有效的美股代码，类别股请使用连字符".into());
        }
        let limit = match self.days {
            Period::Label(s) if s == "1y" => None,
            other => {
                let n = match other {
                    Period::Count(n) => Some(n),
                    Period::Label(s) => s.parse::<u16>().ok().filter(|n| n.to_string() == s),
                };
                Some(
                    n.filter(|n| (2..=252).contains(n))
                        .ok_or("请选择 2 至 252 个交易日或近一年")? as usize,
                )
            }
        };
        Ok((symbol, limit))
    }
}
fn market() -> SourceTool {
    SourceTool::new(
        "market",
        "比较任意 2 至 6 只美股或 ETF 的真实收盘走势。symbols 为股票代码数组，省略时仅默认比较 MU、NVDA、AMD、SPY。列名按传入的大写代码和对应的 代码_MA5 返回。共同交易日首日收盘价归一为 100，MA5 为同尺度五日均线。",
        SHARED,
        json!({"asOf":"date","rows":[{"date":"date","day":"MM-DD","MU":"number","NVDA":"number","AMD":"number","SPY":"number","MU_MA5":"number","NVDA_MA5":"number","AMD_MA5":"number","SPY_MA5":"number"}]}),
        |ctx, p: Prices| Box::pin(async move {
            let connection=ctx.connection.ok_or("未指定行情连接")?;
            let symbols=p.symbols.unwrap_or_else(||SYMBOLS.map(String::from).to_vec())
                .into_iter().map(|symbol| SingleStock{symbol,days:Period::default()}.parameters().map(|p|p.0))
                .collect::<Result<Vec<_>>>()?;
            if !(2..=6).contains(&symbols.len()) || symbols.iter().collect::<BTreeSet<_>>().len()!=symbols.len(){
                return Err("请提供 2 至 6 个不重复的美股代码".into())
            }
            let mut histories=Vec::new();
            for pair in symbols.chunks(2) {
                if let [a,b]=pair {
                    let (a,b)=tokio::try_join!(ctx.sources.history(a,ctx.epoch),ctx.sources.history(b,ctx.epoch))?;
                    histories.extend([a,b]);
                }else{histories.push(ctx.sources.history(&pair[0],ctx.epoch).await?)}
            }
            let rows = comparison(&symbols,&histories, p.days as usize)?;
            Ok(json!({"asOf":rows.as_array().and_then(|r|r.last()).map(|r|&r["date"]),"rows":rows,"connection":connection.id}))
        })
    )
}
fn yahoo_finance() -> ConnectionSource {
    ConnectionSource {
        id: "yahoo".into(),
        name: "Yahoo Finance".into(),
        kind: "yahoo_finance",
        probe: json!({"name":"price_history","arguments":{"symbol":"SPY","days":2}}),
        summary: "美股和 ETF 日线 · 本地保存，收盘后增量更新",
        external: true,
        tools: vec![
            SourceTool::new(
                "price_history",
                r#"真实单只美股或 ETF 的收盘价，支持清单外的美股代码。days 可选，默认 60 个交易日，支持 2 到 252 的整数或对应字符串及 "1y"。走势默认给 20、60、120、1y 切换。quote 返回最近收盘价和区间涨跌幅。均线样本不足为 null。推荐 SegmentedControl 和 Chart("line", data.rows, "day", ["close"], "number", false, 210)。"#,
                SHARED,
                json!({"symbol":"string","currency":"USD","asOf":"date",
                      "quote":{"symbol":"string","currency":"USD","close":"number","from":"date","changePct":"number","count":"integer","requested":"integer | null"},
                      "rows":[{"date":"date","day":"MM-DD","close":"number","ma5":"number | null","ma20":"number | null"}]}),
                |ctx, p: SingleStock| {
                    Box::pin(async move {
                        let (symbol, limit) = p.parameters()?;
                        let prices = ctx.sources.history(&symbol, ctx.epoch).await?;
                        price_window(&symbol, &prices, limit)
                    })
                },
            ),
            market(),
        ],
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
        let mut sources = vec![yahoo_finance(), crate::sec::source()];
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
    pub(crate) connection_dir: std::path::PathBuf,
    session: Mutex<Session>,
    pub scripts: crate::scripts::Cache,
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
            connection_dir: connection_dir.to_owned(),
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
            return Err("数据授权已变化，请重新查询".into());
        }
        Ok((s.registry.clone(), s.online))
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
            return Err("请先开启公开数据".into());
        }
        let addr = input.validate()?;
        let _gate = self.warehouse.lock(&format!("new:{addr}")).await;
        self.access(epoch)?;
        {
            let s = self.session.lock().unwrap();
            if s.config.feeds.len() >= 12 {
                return Err("最多连接 12 个公开表".into());
            }
            if s.config
                .feeds
                .iter()
                .any(|f| f.url == addr.as_str() && f.path == input.path.trim())
            {
                return Err("这个地址和数组路径已接入，请直接使用已有连接".into());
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
                return Err("该 MCP 数据源未授权或已停用".into());
            }
            let found = s
                .config
                .mcps
                .iter()
                .find(|m| m.id == source_id)
                .cloned()
                .ok_or("未找到该 MCP 数据源")?;
            if found.external && !s.online {
                return Err("公开数据已关闭，无法访问远程 MCP 数据源".into());
            }
            found
        };
        let result = source
            .invoke(&self.connection_dir, remote_name, args, || {
                self.access(epoch).map(|_| ())
            })
            .await?;
        self.access(epoch)?;
        Ok(result)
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
            if !custom && !matches!(id.as_str(), "yahoo" | "sec") {
                return Err("找不到数据连接".into());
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
                None => return Err("内置连接只可停用".into()),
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
                return Err("该来源未授权".into());
            }
            s.config
                .feeds
                .iter()
                .find(|f| f.id == id)
                .cloned()
                .ok_or("未连接该来源")?
        };
        let plan = feed.sync(self, epoch).await?;
        self.access(epoch)?;
        Ok(plan)
    }
    pub(crate) fn authorized(&self, epoch: u64) -> Result<BTreeMap<String, String>> {
        let s = self.session.lock().unwrap();
        if s.epoch != epoch || !s.online {
            return Err("数据授权已变化".into());
        }
        let mut tables = BTreeMap::new();
        if !s.config.disabled.contains("yahoo") {
            tables.insert("stock_daily".into(), "Yahoo Finance".into());
        }
        if !s.config.disabled.contains("sec") {
            tables.insert("sec_filings".into(), "SEC EDGAR".into());
        }
        for f in &s.config.feeds {
            if !s.config.disabled.contains(&f.id) {
                tables.insert(f.id.clone(), f.name.clone());
            }
        }
        Ok(tables)
    }
    pub fn allow_market(&self, allow: bool) -> Value {
        let mut s = self.session.lock().unwrap();
        s.online = allow;
        s.reset();
        self.scripts.clear();
        drop(s);
        self.catalog()
    }
    pub fn access(&self, epoch: u64) -> Result<bool> {
        let s = self.session.lock().unwrap();
        if s.epoch != epoch {
            Err("公开数据权限已变化，请重试".into())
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
                return Err("行情未授权".into());
            }
            s.prices
                .retain(|_, entry| entry.0.elapsed() < Duration::from_secs(900));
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

    pub async fn journal_quotes(&self, symbols: Vec<String>, epoch: u64) -> Result<Value> {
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
            let mut results = Vec::new();
            for sym in chunk {
                let hist = if online {
                    match self.history(sym, epoch).await {
                        Ok(h) => Some(h),
                        Err(_) => self.local_bars(sym, since).ok(),
                    }
                } else {
                    self.local_bars(sym, since).ok()
                };
                results.push((sym.clone(), hist));
            }
            for (sym, hist) in results {
                let Some(h) = hist else { continue };
                if h.is_empty() {
                    continue;
                }
                let series: Vec<(&String, &f64)> = h.iter().collect();
                let start = series.len().saturating_sub(60);
                let slice = &series[start..];
                let round = |x: f64| (x * 10000.).round() / 10000.;
                let (as_of, last) = slice[slice.len() - 1];
                let prev = if slice.len() >= 2 {
                    *slice[slice.len() - 2].1
                } else {
                    *last
                };
                let change_pct = if prev > 0.0 {
                    round(((*last / prev) - 1.0) * 100.0)
                } else {
                    0.0
                };
                let sparkline: Vec<f64> = slice.iter().map(|(_, p)| round(**p)).collect();
                quotes.insert(
                    sym.clone(),
                    json!({
                        "symbol": sym,
                        "asOf": as_of,
                        "close": round(*last),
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
        return Err(format!("{symbol} 缺少足够的已收盘日线"));
    }
    let series: Vec<_> = history.iter().collect();
    let first = series.len().saturating_sub(limit.unwrap_or(series.len()));
    let round = |x: f64| (x * 10000.).round() / 10000.;
    let rows:Vec<_>=(first..series.len()).map(|i|{
        let (date,close)=series[i];
        let mean=|n:usize| (i+1>=n).then(||round(series[i+1-n..=i].iter().map(|(_,p)|**p).sum::<f64>()/n as f64));
        json!({"date":date,"day":&date[5..],"close":round(*close),"ma5":mean(5),"ma20":mean(20)})
    }).collect();
    let (as_of, last) = series[series.len() - 1];
    let (from, start) = series[first];
    Ok(json!({
        "symbol":symbol,"currency":"USD","asOf":as_of,
        "quote":{"symbol":symbol,"currency":"USD","close":round(*last),"from":from,
                 "changePct":round((last/start-1.)*100.),"count":rows.len(),"requested":limit},
        "rows":rows
    }))
}
fn comparison(symbols: &[String], histories: &[History], n: usize) -> Result<Value> {
    let dates: Vec<_> = histories[0]
        .keys()
        .filter(|d| histories.iter().all(|h| h.contains_key(*d)))
        .collect();
    if dates.len() < n + 4 {
        return Err("共同交易日不足，无法计算完整五日均线".into());
    }
    let first = dates.len() - n;
    let mut rows = vec![];
    for i in first..dates.len() {
        let mut row = json!({"date":dates[i],"day":&dates[i][5..]});
        for (ticker, h) in symbols.iter().zip(histories) {
            let scale = 10000. / h[dates[first]];
            row[ticker.as_str()] = json!((h[dates[i]] * scale).round() / 100.);
            let sum: f64 = dates[i - 4..=i].iter().map(|d| h[*d]).sum();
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
        return Err(format!("Yahoo Finance 未返回 {symbol} 的匹配行情"));
    }
    if meta["currency"] != "USD"
        || !matches!(meta["instrumentType"].as_str(), Some("EQUITY" | "ETF"))
    {
        return Err(format!("{symbol} 不是受支持的美元股票或 ETF"));
    }
    let timestamps = chart["timestamp"].as_array().ok_or("缺少行情日期")?;
    let closes = chart["indicators"]["quote"][0]["close"]
        .as_array()
        .ok_or("缺少收盘价")?;
    let mut prices = History::new();
    for (stamp, close) in timestamps.iter().zip(closes) {
        if let (Some(time), Some(price)) = (stamp.as_i64(), close.as_f64().filter(|x| *x > 0.)) {
            if let Some(day) = chrono::DateTime::from_timestamp(time, 0) {
                if day > now
                    || (day.date_naive() == now.date_naive()
                        && meta["currentTradingPeriod"]["regular"]["end"]
                            .as_i64()
                            .is_none_or(|end| end > now.timestamp()))
                {
                    continue;
                }
                prices.insert(day.date_naive().to_string(), price);
            }
        }
    }
    Ok(prices)
}

#[cfg(test)]
mod tests;
