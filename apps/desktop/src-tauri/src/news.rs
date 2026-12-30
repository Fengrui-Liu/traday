use crate::{
    store::Store,
    tools::{parse_validated, ToolSpec},
};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use rusqlite::{params, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, String>;

const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;
const MAX_FEEDS: usize = 12;
const NEWS_CACHE_TTL: Duration = Duration::from_secs(300);
const YAHOO_MARKET_RSS_URL: &str =
    "https://feeds.finance.yahoo.com/rss/2.0/headline?s=%5EGSPC,%5EIXIC,%5EDJI&region=US&lang=en-US";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CustomFeed {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewsConfig {
    #[serde(default)]
    pub feeds: Vec<CustomFeed>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewsStory {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    pub publisher: String,
    pub link: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub symbols: Vec<String>,
    pub provider: String,
    #[serde(default)]
    pub saved: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct NewsStatus {
    pub finnhub_configured: bool,
    pub feeds: Vec<CustomFeed>,
    pub saved: Vec<NewsStory>,
}

#[derive(Clone, Debug, Deserialize, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct NewsBatch {
    pub stories: Vec<NewsStory>,
    pub fetched_at: String,
    pub sources_used: Vec<String>,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewsFetchInput {
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(default = "default_true")]
    pub include_market: bool,
    #[serde(default = "default_days")]
    pub days: u8,
    pub epoch: u64,
    #[serde(default)]
    pub force: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewsTranslateStoryInput {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewsTranslateInput {
    pub locale: String,
    pub engine: String,
    #[serde(default)]
    pub provider: Option<crate::model::Provider>,
    #[serde(default)]
    pub http_id: Option<String>,
    #[serde(default)]
    pub cached_only: bool,
    #[serde(default)]
    pub stories: Vec<NewsTranslateStoryInput>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct NewsTranslationEntry {
    pub id: String,
    pub title: String,
    pub summary: String,
}

#[derive(Clone, Debug, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct NewsTranslateOutput {
    pub locale: String,
    pub engine: String,
    pub translations: Vec<NewsTranslationEntry>,
    pub warning: Option<String>,
}

fn default_days() -> u8 {
    14
}

type SourceCacheMap = HashMap<String, (Instant, Vec<NewsStory>)>;

/// In-memory session state for optional Finnhub key, cached news batch, per-feed
/// story cache (to fetch only missing tickers/feeds), and latest stories.
#[derive(Clone, Default)]
pub struct NewsRuntime {
    session_key: Arc<Mutex<Option<String>>>,
    latest: Arc<Mutex<Vec<NewsStory>>>,
    cached_batch: Arc<Mutex<Option<(Instant, String, NewsBatch)>>>,
    source_cache: Arc<Mutex<SourceCacheMap>>,
}

impl NewsRuntime {
    pub fn set_session_key(&self, key: Option<String>) -> Result<()> {
        let mut guard = self.session_key.lock().map_err(|_| "资讯状态繁忙")?;
        *guard = key;
        if let Ok(mut batch) = self.cached_batch.lock() {
            *batch = None;
        }
        if let Ok(mut map) = self.source_cache.lock() {
            map.clear();
        }
        Ok(())
    }

    fn cached_source(&self, epoch: u64, key: &str, force: bool) -> Option<Vec<NewsStory>> {
        if force {
            return None;
        }
        let mut map = self.source_cache.lock().ok()?;
        map.retain(|_, (at, _)| at.elapsed() < NEWS_CACHE_TTL);
        map.get(&format!("{epoch}:{key}"))
            .map(|(_, stories)| stories.clone())
    }

    fn put_source(&self, epoch: u64, key: &str, stories: Vec<NewsStory>) {
        if let Ok(mut map) = self.source_cache.lock() {
            map.retain(|_, (at, _)| at.elapsed() < NEWS_CACHE_TTL);
            if map.len() >= 128 {
                if let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest);
                }
            }
            map.insert(format!("{epoch}:{key}"), (Instant::now(), stories));
        }
    }

    pub fn session_key(&self) -> Option<String> {
        self.session_key.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_latest(&self, stories: Vec<NewsStory>) {
        if let Ok(mut guard) = self.latest.lock() {
            *guard = stories;
        }
    }

    pub fn latest(&self) -> Vec<NewsStory> {
        self.latest.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn resolve_finnhub_key(&self, app_dir: &Path) -> Option<(String, String, String)> {
        if let Some(k) = self.session_key() {
            return Some((k.clone(), "session".into(), mask_key(&k, "本次会话")));
        }
        if let Ok(k) = std::env::var("FINNHUB_API_KEY") {
            let trimmed = k.trim();
            if valid_api_key(trimmed) {
                return Some((
                    trimmed.to_owned(),
                    "env".into(),
                    mask_key(trimmed, "环境变量"),
                ));
            }
        }
        let env_file = app_dir.join("connection.env");
        if let Ok(iter) = dotenvy::from_path_iter(&env_file) {
            for item in iter.flatten() {
                if item.0 == "FINNHUB_API_KEY" {
                    let trimmed = item.1.trim();
                    if valid_api_key(trimmed) {
                        return Some((
                            trimmed.to_owned(),
                            "file".into(),
                            mask_key(trimmed, "connection.env"),
                        ));
                    }
                }
            }
        }
        None
    }
}

fn mask_key(key: &str, source: &str) -> String {
    let tail: String = key
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if key.len() >= 8 {
        format!("••••{tail} · {source}")
    } else {
        format!("已配置 · {source}")
    }
}

pub(crate) fn valid_api_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 512 && key.bytes().all(|b| (33..=126).contains(&b))
}

pub use crate::net::validate_public_https_url;

fn canonical_link(raw: &str) -> String {
    let Ok(mut url) = reqwest::Url::parse(raw.trim()) else {
        return raw.trim().to_owned();
    };
    url.set_fragment(None);
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| {
            let lower = k.to_ascii_lowercase();
            !lower.starts_with("utm_")
                && lower != "guccounter"
                && lower != "guce_referrer"
                && lower != ".tsrc"
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(kept);
    }
    url.to_string()
}

fn normalize_symbol(raw: &str) -> Option<String> {
    let sym = raw.trim().to_ascii_uppercase();
    if sym.is_empty() || sym.len() > 15 {
        return None;
    }
    if let Some((base, suffix)) = sym.split_once('.') {
        if matches!(suffix, "A" | "B" | "C" | "D")
            && (1..=5).contains(&base.len())
            && base.bytes().all(|b| b.is_ascii_uppercase())
        {
            return Some(format!("{base}-{suffix}"));
        }
        return None;
    }
    let ok = sym.as_bytes()[0].is_ascii_uppercase()
        && sym
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-');
    ok.then_some(sym)
}

fn db(_: rusqlite::Error) -> String {
    "无法读写本机资讯缓存，请重试".into()
}

impl Store {
    pub fn news_config(&self) -> Result<NewsConfig> {
        let conn = self.conn()?;
        let raw: Option<String> = conn
            .query_row("SELECT config FROM news_config WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()
            .map_err(db)?;
        match raw {
            None => Ok(NewsConfig::default()),
            Some(text) => serde_json::from_str(&text).map_err(|_| "资讯源配置无法解析".into()),
        }
    }

    pub fn save_news_config(&self, mut cfg: NewsConfig) -> Result<NewsConfig> {
        if cfg.feeds.len() > MAX_FEEDS {
            return Err(format!("自定义 RSS 源最多支持 {MAX_FEEDS} 个"));
        }
        let mut seen = HashSet::new();
        for f in &mut cfg.feeds {
            f.id = f.id.trim().to_owned();
            f.name = f.name.trim().to_owned();
            if f.id.is_empty() || f.name.is_empty() || f.name.chars().count() > 60 {
                return Err("请填写 1–60 字以内的资讯源名称".into());
            }
            f.url = validate_public_https_url(&f.url)?;
            if !seen.insert(f.url.clone()) {
                return Err("请不要重复添加相同的 RSS 地址".into());
            }
        }
        let conn = self.conn()?;
        let text = serde_json::to_string(&cfg).map_err(|_| "无法保存资讯源配置")?;
        conn.execute(
            "INSERT INTO news_config(id,config) VALUES(1,?1)
             ON CONFLICT(id) DO UPDATE SET config=excluded.config",
            [text],
        )
        .map_err(db)?;
        Ok(cfg)
    }

    pub fn saved_news(&self) -> Result<Vec<NewsStory>> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare("SELECT document FROM news_saved ORDER BY rowid DESC")
            .map_err(db)?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(db)?;
        let mut out = Vec::new();
        for r in rows {
            let text = r.map_err(db)?;
            if let Ok(mut s) = serde_json::from_str::<NewsStory>(&text) {
                s.saved = true;
                out.push(s);
            }
        }
        Ok(out)
    }

    pub fn save_news_item(&self, mut item: NewsStory, remove: bool) -> Result<Option<NewsStory>> {
        item.id = item.id.trim().to_owned();
        if item.id.is_empty() || item.id.len() > 240 {
            return Err("无效的资讯标识".into());
        }
        let conn = self.conn()?;
        if remove {
            conn.execute("DELETE FROM news_saved WHERE id=?1", [&item.id])
                .map_err(db)?;
            return Ok(None);
        }
        item.title = item.title.trim().to_owned();
        item.summary = item.summary.trim().to_owned();
        item.publisher = item.publisher.trim().to_owned();
        item.link = validate_public_https_url(&item.link)?;
        if item.title.is_empty() || item.title.chars().count() > 300 {
            return Err("资讯标题无效".into());
        }
        item.saved = true;
        let text = serde_json::to_string(&item).map_err(|_| "无法保存资讯收藏")?;
        conn.execute(
            "INSERT INTO news_saved(id,document) VALUES(?1,?2)
             ON CONFLICT(id) DO UPDATE SET document=excluded.document",
            params![&item.id, text],
        )
        .map_err(db)?;
        Ok(Some(item))
    }

    pub fn get_news_translations(
        &self,
        ids: &[String],
        locale: &str,
        engine: &str,
    ) -> Result<HashMap<String, NewsTranslationEntry>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT title, summary FROM news_translations
                 WHERE story_id=?1 AND locale=?2 AND engine=?3",
            )
            .map_err(db)?;
        let mut out = HashMap::new();
        for id in ids {
            if let Some((title, summary)) = stmt
                .query_row(params![id, locale, engine], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .optional()
                .map_err(db)?
            {
                out.insert(
                    id.clone(),
                    NewsTranslationEntry {
                        id: id.clone(),
                        title,
                        summary,
                    },
                );
            }
        }
        Ok(out)
    }

    pub fn save_news_translations(
        &self,
        locale: &str,
        engine: &str,
        entries: &[NewsTranslationEntry],
    ) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let now = Utc::now().timestamp();
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "INSERT INTO news_translations(story_id, locale, engine, title, summary, updated_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(story_id, locale, engine) DO UPDATE SET
                   title=excluded.title,
                   summary=excluded.summary,
                   updated_at=excluded.updated_at",
            )
            .map_err(db)?;
        for entry in entries {
            stmt.execute(params![
                &entry.id,
                locale,
                engine,
                &entry.title,
                &entry.summary,
                now
            ])
            .map_err(db)?;
        }
        // Keep the local translation cache bounded.
        conn.execute(
            "DELETE FROM news_translations
             WHERE rowid NOT IN (
               SELECT rowid FROM news_translations ORDER BY updated_at DESC LIMIT 1200
             )",
            [],
        )
        .map_err(db)?;
        Ok(())
    }
}

// =========================================================================
// Live Fetcher: Public Yahoo RSS + Custom RSS + Optional Finnhub
// =========================================================================

pub async fn verify_finnhub_key(client: &reqwest::Client, key: &str) -> Result<()> {
    let trimmed = key.trim();
    if !valid_api_key(trimmed) {
        return Err("finnhub.invalidKey".into());
    }
    let resp = client
        .get("https://finnhub.io/api/v1/news?category=general")
        .header("X-Finnhub-Token", trimmed)
        .send()
        .await
        .map_err(|_| "finnhub.connectFailed".to_string())?;
    match resp.status().as_u16() {
        200 => Ok(()),
        401 | 403 => Err("finnhub.unauthorized".into()),
        429 => Err("finnhub.rateLimited".into()),
        code => Err(json!({"key": "finnhub.httpStatus", "params": {"status": code}}).to_string()),
    }
}

fn warning_key(key: &str) -> Value {
    Value::String(key.to_owned())
}

fn warning_with_params(key: &str, params: Value) -> Value {
    json!({"key": key, "params": params})
}

fn format_warnings(warnings: &[Value]) -> String {
    match warnings {
        [Value::String(key)] => key.clone(),
        [single] => single.to_string(),
        many => Value::Array(many.to_vec()).to_string(),
    }
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String> {
    let mut resp = client.get(url).send().await.map_err(|e| {
        if e.is_timeout() {
            "news.warn.requestTimeout".to_owned()
        } else {
            e.to_string()
        }
    })?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let bytes = crate::net::read_capped(&mut resp, MAX_FEED_BYTES)
        .await
        .map_err(|err| match err {
            crate::net::ReadCappedError::TooLarge => "news.warn.feedTooLarge".to_owned(),
            crate::net::ReadCappedError::Interrupted => "news.warn.readResponseFailed".to_owned(),
        })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn fetch_yahoo_rss_paced(
    sources: &crate::sources::Sources,
    epoch: u64,
    url: &str,
) -> Result<String> {
    let req = sources.http_yahoo.get(url);
    match sources
        .paced_fetch(epoch, "feeds.finance.yahoo.com", req, MAX_FEED_BYTES)
        .await
    {
        crate::warehouse::transport::PacedOutcome::Ok(bytes) => {
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        }
        crate::warehouse::transport::PacedOutcome::Timeout => {
            Err("news.warn.requestTimeout".into())
        }
        crate::warehouse::transport::PacedOutcome::TooLarge => Err("news.warn.feedTooLarge".into()),
        crate::warehouse::transport::PacedOutcome::ReadFailed => {
            Err("news.warn.readResponseFailed".into())
        }
        crate::warehouse::transport::PacedOutcome::RateLimited => Err("HTTP 429".into()),
        crate::warehouse::transport::PacedOutcome::HttpStatus(code) => Err(format!("HTTP {code}")),
        crate::warehouse::transport::PacedOutcome::Network(e) => Err(e),
    }
}

async fn fetch_finnhub_endpoint(
    sources: &crate::sources::Sources,
    epoch: u64,
    key: &str,
    url: &str,
    tag: &str,
) -> std::result::Result<Vec<NewsStory>, crate::warehouse::transport::PacedOutcome> {
    let req = sources.http_app.get(url).header("X-Finnhub-Token", key);
    match sources
        .paced_fetch(epoch, "finnhub.io", req, MAX_FEED_BYTES)
        .await
    {
        crate::warehouse::transport::PacedOutcome::Ok(bytes) => {
            let items = serde_json::from_slice::<Vec<Value>>(&bytes).unwrap_or_default();
            Ok(items
                .into_iter()
                .take(40)
                .filter_map(|v| parse_finnhub_item(&v, tag))
                .collect())
        }
        other => Err(other),
    }
}

async fn fetch_finnhub(
    sources: &crate::sources::Sources,
    runtime: &NewsRuntime,
    key: &str,
    symbols: &[String],
    input: &NewsFetchInput,
) -> (Vec<NewsStory>, Vec<Value>) {
    let mut stories = Vec::new();
    let mut warnings = Vec::new();
    let now = Utc::now().date_naive();

    if input.include_market {
        if let Some(hit) = runtime.cached_source(input.epoch, "finnhub:market", input.force) {
            stories.extend(hit);
        } else {
            match fetch_finnhub_endpoint(
                sources,
                input.epoch,
                key,
                "https://finnhub.io/api/v1/news?category=general",
                "宏观",
            )
            .await
            {
                Ok(parsed) => {
                    runtime.put_source(input.epoch, "finnhub:market", parsed.clone());
                    stories.extend(parsed);
                }
                Err(crate::warehouse::transport::PacedOutcome::RateLimited) => {
                    warnings.push(warning_key("news.warn.finnhubRateLimited"));
                }
                Err(crate::warehouse::transport::PacedOutcome::HttpStatus(status)) => {
                    warnings.push(warning_with_params(
                        "news.warn.finnhubGeneralHttp",
                        json!({"status": status}),
                    ));
                }
                Err(_) => warnings.push(warning_key("news.warn.finnhubGeneralUnavailable")),
            }
        }
    }

    let lookback = i64::from(input.days.clamp(1, 30));
    let from = (now - ChronoDuration::days(lookback))
        .format("%Y-%m-%d")
        .to_string();
    let to = now.format("%Y-%m-%d").to_string();
    for sym in symbols.iter().take(10) {
        let cache_key = format!("finnhub:sym:{sym}:{lookback}");
        if let Some(hit) = runtime.cached_source(input.epoch, &cache_key, input.force) {
            stories.extend(hit);
            continue;
        }
        let url =
            format!("https://finnhub.io/api/v1/company-news?symbol={sym}&from={from}&to={to}");
        match fetch_finnhub_endpoint(sources, input.epoch, key, &url, sym).await {
            Ok(parsed) => {
                runtime.put_source(input.epoch, &cache_key, parsed.clone());
                stories.extend(parsed);
            }
            Err(crate::warehouse::transport::PacedOutcome::RateLimited) => {
                warnings.push(warning_key("news.warn.finnhubRateLimited"));
                break;
            }
            Err(_) => {}
        }
    }
    (stories, warnings)
}

fn parse_finnhub_item(v: &Value, tag: &str) -> Option<NewsStory> {
    let title = v["headline"].as_str()?.trim();
    let link_raw = v["url"].as_str()?.trim();
    if title.is_empty() || !link_raw.starts_with("https://") {
        return None;
    }
    let link = canonical_link(link_raw);
    let summary = strip_html(v["summary"].as_str().unwrap_or_default());
    let publisher = v["source"].as_str().unwrap_or("Finnhub").trim().to_owned();
    let published_at = v["datetime"]
        .as_i64()
        .and_then(|ts| DateTime::from_timestamp(ts, 0))
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default();
    Some(NewsStory {
        id: link.clone(),
        title: title.to_owned(),
        summary: truncate_chars(&summary, 280),
        publisher: if publisher.is_empty() {
            "Finnhub".into()
        } else {
            publisher
        },
        link,
        published_at,
        symbols: vec![tag.to_owned()],
        provider: "Finnhub".into(),
        saved: false,
    })
}

pub async fn fetch_batch(
    store: &Store,
    runtime: &NewsRuntime,
    app_dir: &Path,
    sources: &std::sync::Arc<crate::sources::Sources>,
    input: NewsFetchInput,
) -> Result<NewsBatch> {
    let online = sources.access(input.epoch)?;
    let saved = store.saved_news()?;
    let saved_ids: HashSet<String> = saved.iter().map(|s| s.id.clone()).collect();
    if !online {
        return Err("news.warn.publicAccessOff".into());
    }
    let symbols: Vec<String> = input
        .symbols
        .iter()
        .filter_map(|s| normalize_symbol(s))
        .fold(Vec::new(), |mut acc, s| {
            if !acc.contains(&s) && acc.len() < 16 {
                acc.push(s);
            }
            acc
        });

    let cfg = store.news_config()?;
    let finnhub_key = runtime.resolve_finnhub_key(app_dir);
    let enabled_feed_urls: Vec<&str> = cfg
        .feeds
        .iter()
        .filter(|f| f.enabled)
        .map(|f| f.url.as_str())
        .collect();
    let cache_key = json!([
        input.epoch,
        &symbols,
        input.include_market,
        input.days,
        finnhub_key.is_some(),
        enabled_feed_urls
    ])
    .to_string();
    if !input.force {
        let cached = runtime.cached_batch.lock().ok().and_then(|guard| {
            guard.as_ref().and_then(|(at, key, batch)| {
                (at.elapsed() < NEWS_CACHE_TTL && key == &cache_key).then(|| batch.clone())
            })
        });
        if let Some(mut batch) = cached {
            for s in &mut batch.stories {
                s.saved = saved_ids.contains(&s.id);
            }
            return Ok(batch);
        }
    }
    let mut raw = Vec::new();
    let mut sources_used = Vec::new();
    let mut warnings: Vec<Value> = Vec::new();

    // 1. Optional Finnhub source (fetches only missing tickers/market)
    if let Some((key, _, _)) = finnhub_key {
        let (fh, fh_warn) = fetch_finnhub(sources, runtime, &key, &symbols, &input).await;
        if !fh.is_empty() {
            sources_used.push("Finnhub".into());
            raw.extend(fh);
        }
        warnings.extend(fh_warn);
    }

    // 2. Built-in free Yahoo Finance RSS for tracked tickers (fetch only missing symbols)
    let mut yahoo_hits = 0usize;
    let mut missing_yahoo = Vec::new();
    for sym in &symbols {
        if let Some(hit) =
            runtime.cached_source(input.epoch, &format!("yahoo:sym:{sym}"), input.force)
        {
            yahoo_hits += hit.len();
            raw.extend(hit);
        } else {
            missing_yahoo.push(sym.clone());
        }
    }
    for chunk in missing_yahoo.chunks(4) {
        let mut set = tokio::task::JoinSet::new();
        for sym in chunk {
            let url = format!(
                "https://feeds.finance.yahoo.com/rss/2.0/headline?s={sym}&region=US&lang=en-US"
            );
            let src = sources.clone();
            let epoch = input.epoch;
            let s = sym.clone();
            set.spawn(async move { (s, fetch_yahoo_rss_paced(&src, epoch, &url).await) });
        }
        while let Some(joined) = set.join_next().await {
            if let Ok((sym, Ok(xml))) = joined {
                let parsed = parse_rss(&xml, &sym, "Yahoo Finance");
                runtime.put_source(input.epoch, &format!("yahoo:sym:{sym}"), parsed.clone());
                yahoo_hits += parsed.len();
                raw.extend(parsed);
            }
        }
    }

    // 3. Built-in free Market RSS when include_market is on
    if input.include_market {
        if let Some(hit) = runtime.cached_source(input.epoch, "yahoo:market", input.force) {
            yahoo_hits += hit.len();
            raw.extend(hit);
        } else {
            match fetch_yahoo_rss_paced(sources, input.epoch, YAHOO_MARKET_RSS_URL).await {
                Ok(xml) => {
                    let parsed: Vec<NewsStory> = parse_rss(&xml, "宏观", "Yahoo Finance")
                        .into_iter()
                        .take(40)
                        .collect();
                    runtime.put_source(input.epoch, "yahoo:market", parsed.clone());
                    yahoo_hits += parsed.len();
                    raw.extend(parsed);
                }
                Err(e) => warnings.push(warning_with_params(
                    "news.warn.yahooMarketUnavailable",
                    json!({"detail": e}),
                )),
            }
        }
    }
    if yahoo_hits > 0 {
        sources_used.push("Yahoo Finance RSS".into());
    }

    // 4. User custom HTTPS RSS/Atom/JSON feeds (fetch only missing feeds)
    for feed in cfg.feeds.into_iter().filter(|f| f.enabled) {
        let feed_key = format!("custom:{}", feed.url);
        if let Some(hit) = runtime.cached_source(input.epoch, &feed_key, input.force) {
            if !hit.is_empty() {
                sources_used.push(feed.name.clone());
                raw.extend(hit);
            }
            continue;
        }
        let fetched = async {
            let (url, external) =
                crate::net::validate_url(&feed.url, crate::net::UrlPolicy::PUBLIC_HTTPS_FEED)?;
            let safe_client = crate::net::pinned_client(
                &url,
                external,
                Duration::from_secs(15),
                "Mozilla/5.0 traday",
            )
            .await?;
            fetch_text(&safe_client, url.as_str()).await
        }
        .await;
        match fetched {
            Ok(xml) => {
                let parsed: Vec<NewsStory> = parse_rss(&xml, "自定义源", &feed.name)
                    .into_iter()
                    .take(40)
                    .collect();
                runtime.put_source(input.epoch, &feed_key, parsed.clone());
                if !parsed.is_empty() {
                    sources_used.push(feed.name.clone());
                    raw.extend(parsed);
                }
            }
            Err(e) => warnings.push(warning_with_params(
                "news.warn.customFeedFailed",
                json!({"name": feed.name, "detail": e}),
            )),
        }
    }

    let mut stories = group_stories(raw);
    for s in &mut stories {
        s.saved = saved_ids.contains(&s.id);
    }
    if stories.is_empty() && !warnings.is_empty() {
        return Err(format_warnings(&warnings));
    }

    runtime.set_latest(stories.clone());
    let batch = NewsBatch {
        stories,
        fetched_at: Utc::now().to_rfc3339(),
        sources_used,
        warning: (!warnings.is_empty()).then(|| format_warnings(&warnings)),
    };
    if let Ok(mut guard) = runtime.cached_batch.lock() {
        *guard = Some((Instant::now(), cache_key, batch.clone()));
    }
    Ok(batch)
}

pub fn group_stories(items: Vec<NewsStory>) -> Vec<NewsStory> {
    let mut by_key: BTreeMap<String, usize> = BTreeMap::new();
    let mut out: Vec<NewsStory> = Vec::new();
    for item in items {
        let key = canonical_link(&item.link);
        if let Some(&idx) = by_key.get(&key) {
            for sym in item.symbols {
                if !out[idx].symbols.contains(&sym) {
                    out[idx].symbols.push(sym);
                }
            }
            if out[idx].summary.is_empty() && !item.summary.is_empty() {
                out[idx].summary = item.summary;
            }
            if out[idx].published_at.is_empty() && !item.published_at.is_empty() {
                out[idx].published_at = item.published_at;
            }
        } else {
            let idx = out.len();
            by_key.insert(key.clone(), idx);
            out.push(NewsStory {
                id: key.clone(),
                link: key,
                ..item
            });
        }
    }
    out.sort_by(|a, b| {
        b.published_at
            .cmp(&a.published_at)
            .then(a.title.cmp(&b.title))
    });
    out.truncate(200);
    out
}

/// Parses RSS 1.0/2.0, Atom, and JSON Feed payloads via `feed-rs`.
pub fn parse_rss(xml: &str, default_tag: &str, default_provider: &str) -> Vec<NewsStory> {
    let Ok(feed) = feed_rs::parser::parse(xml.as_bytes()) else {
        return Vec::new();
    };
    let rss_sources = extract_rss_sources(xml);
    let mut out = Vec::new();
    for (idx, entry) in feed.entries.into_iter().enumerate() {
        let title = entry
            .title
            .map(|t| strip_html(&t.content))
            .unwrap_or_default();
        let raw_link = entry
            .links
            .iter()
            .find(|l| l.rel.as_deref().is_none_or(|r| r == "alternate"))
            .or_else(|| entry.links.first())
            .map(|l| l.href.trim())
            .unwrap_or_default();
        if title.is_empty() || !raw_link.starts_with("https://") {
            continue;
        }
        let link = canonical_link(raw_link);
        let raw_summary = entry
            .summary
            .map(|s| s.content)
            .or_else(|| entry.content.and_then(|c| c.body))
            .unwrap_or_default();
        let summary = truncate_chars(&strip_html(&raw_summary), 280);
        let publisher = entry
            .source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                entry
                    .authors
                    .first()
                    .and_then(|a| a.name.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| rss_sources.get(idx).and_then(|s| s.as_deref()))
            .unwrap_or(default_provider)
            .to_owned();
        // `feed-rs` v3 parses timestamps as `jiff::ZonedDateTime`; `Timestamp::to_string()`
        // always formats as UTC RFC 3339 (e.g. "2026-12-23T14:30:00Z"), not Unix seconds.
        let published_at = entry
            .published
            .or(entry.updated)
            .map(|dt| dt.timestamp().to_string())
            .unwrap_or_default();
        out.push(NewsStory {
            id: link.clone(),
            title,
            summary,
            publisher,
            link,
            published_at,
            symbols: vec![default_tag.to_owned()],
            provider: default_provider.to_owned(),
            saved: false,
        });
    }
    out
}

/// `feed-rs` ignores RSS 2.0 `<source>` elements on `<item>` nodes; extract
/// their text by item position via `quick-xml` so wire-service attribution
/// (e.g. Yahoo Finance `<source url="...">Reuters</source>`) is preserved.
fn extract_rss_sources(xml: &str) -> Vec<Option<String>> {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct RssDoc {
        channel: RssChannel,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct RssChannel {
        #[serde(rename = "item")]
        items: Vec<RssItem>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct RssItem {
        source: Option<RssText>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct RssText {
        #[serde(rename = "$text")]
        text: String,
    }
    quick_xml::de::from_str::<RssDoc>(xml)
        .map(|doc| {
            doc.channel
                .items
                .into_iter()
                .map(|item| {
                    item.source
                        .map(|s| strip_html(&s.text))
                        .filter(|s| !s.is_empty())
                })
                .collect()
        })
        .unwrap_or_default()
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after
            .bytes()
            .take(32)
            .position(|b| b == b';')
            .filter(|&n| n > 0)
        {
            let entity = &after[..semi];
            if entity
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'#')
            {
                if let Ok(Some(ch)) = quick_xml::events::BytesRef::new(entity).resolve_char_ref() {
                    out.push(ch);
                } else if let Some(s) = quick_xml::escape::resolve_html5_entity(entity) {
                    out.push_str(s);
                } else {
                    out.push('&');
                    out.push_str(entity);
                    out.push(';');
                }
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn strip_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut in_tag = false;
    while let Some(ch) = chars.next() {
        if !in_tag && ch == '<' {
            if matches!(chars.peek(), Some(c) if c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
            {
                in_tag = true;
                continue;
            }
            out.push(ch);
        } else if in_tag && ch == '>' {
            in_tag = false;
            out.push(' ');
        } else if !in_tag {
            out.push(ch);
        }
    }
    decode_html_entities(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

// =========================================================================
// News Auto-Translation (macOS Native Framework or Active AI Runtime)
// =========================================================================

pub fn normalize_locale(raw: &str) -> &'static str {
    if raw.to_ascii_lowercase().starts_with("en") {
        "en"
    } else {
        "zh-CN"
    }
}

fn is_cjk(ch: char) -> bool {
    matches!(ch, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}')
}

/// Decides whether a story's headline/summary is in a different language from `target_locale`.
/// Mixed Chinese headlines with English tickers/product names (e.g. "NVIDIA Blackwell 芯片出货超预期")
/// are recognized as Chinese so they are skipped in `zh-CN` mode and translated in `en` mode.
pub fn needs_translation(title: &str, summary: &str, target_locale: &str) -> bool {
    let mut cjk = 0usize;
    let mut latin = 0usize;
    for ch in title.chars() {
        if is_cjk(ch) {
            cjk += 1;
        } else if ch.is_ascii_alphabetic() {
            latin += 1;
        }
    }
    if cjk == 0 && latin < 4 {
        for ch in summary.chars() {
            if is_cjk(ch) {
                cjk += 1;
            } else if ch.is_ascii_alphabetic() {
                latin += 1;
            }
        }
    }
    if normalize_locale(target_locale) == "en" {
        cjk >= 2
    } else {
        if latin < 4 {
            return false;
        }
        !(cjk >= 4 && cjk * 4 >= latin)
    }
}

pub async fn translate_stories(
    store: &Store,
    translator: Option<crate::model::Translator>,
    input: NewsTranslateInput,
) -> Result<NewsTranslateOutput> {
    let locale = normalize_locale(&input.locale);
    let engine = match input.engine.as_str() {
        "macos" => "macos",
        "ai" => "ai",
        _ => return Err("不支持的资讯翻译引擎".into()),
    };

    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for s in input.stories.into_iter().take(40) {
        let id = s.id.trim().to_owned();
        let title = truncate_chars(s.title.trim(), 320);
        let summary = truncate_chars(s.summary.trim(), 320);
        if id.is_empty() || title.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        if needs_translation(&title, &summary, locale) {
            candidates.push((id, title, summary));
        }
    }

    if candidates.is_empty() {
        return Ok(NewsTranslateOutput {
            locale: locale.into(),
            engine: engine.into(),
            translations: Vec::new(),
            warning: None,
        });
    }

    let ids: Vec<String> = candidates.iter().map(|(id, _, _)| id.clone()).collect();
    let mut cached = store.get_news_translations(&ids, locale, engine)?;
    let mut translations: Vec<NewsTranslationEntry> = Vec::with_capacity(candidates.len());
    let mut misses: Vec<(String, String, String)> = Vec::new();
    for (id, title, summary) in candidates {
        if let Some(hit) = cached.remove(&id) {
            translations.push(hit);
        } else {
            misses.push((id, title, summary));
        }
    }

    if input.cached_only || misses.is_empty() {
        return Ok(NewsTranslateOutput {
            locale: locale.into(),
            engine: engine.into(),
            translations,
            warning: None,
        });
    }

    let (fresh, warning) = match engine {
        "macos" => {
            let (src_lang, dst_lang) = if locale == "en" {
                ("zh-Hans-CN", "en-US")
            } else {
                ("en-US", "zh-Hans-CN")
            };
            let mut batch_items: Vec<(String, String)> = Vec::with_capacity(misses.len() * 2);
            for (idx, (_, title, summary)) in misses.iter().enumerate() {
                batch_items.push((format!("t:{idx}"), title.clone()));
                if !summary.is_empty() {
                    batch_items.push((format!("s:{idx}"), summary.clone()));
                }
            }
            let src = src_lang.to_owned();
            let dst = dst_lang.to_owned();
            let res = tokio::task::spawn_blocking(move || {
                crate::macos_translate::translate_batch(&src, &dst, &batch_items)
            })
            .await;
            match res {
                Ok(Ok(mut map)) => {
                    let mut out = Vec::with_capacity(misses.len());
                    for (idx, (id, _, orig_summary)) in misses.iter().enumerate() {
                        if let Some(t) = map.remove(&format!("t:{idx}")) {
                            let title = t.trim().to_owned();
                            if title.is_empty() {
                                continue;
                            }
                            let summary = if orig_summary.is_empty() {
                                String::new()
                            } else {
                                map.remove(&format!("s:{idx}"))
                                    .map(|s| s.trim().to_owned())
                                    .unwrap_or_default()
                            };
                            out.push(NewsTranslationEntry {
                                id: id.clone(),
                                title,
                                summary,
                            });
                        }
                    }
                    (out, None)
                }
                Ok(Err(err)) => (Vec::new(), Some(err.localized_message(locale))),
                Err(_) => (
                    Vec::new(),
                    Some(if locale == "en" {
                        "macOS native translation worker failed.".into()
                    } else {
                        "macOS 原生翻译任务异常中断。".into()
                    }),
                ),
            }
        }
        "ai" => match translator {
            Some(tr) => {
                let capped: Vec<(String, String, String)> = misses.into_iter().take(16).collect();
                match tr.translate(locale, &capped).await {
                    Ok(items) => (
                        items
                            .into_iter()
                            .map(|(id, title, summary)| NewsTranslationEntry { id, title, summary })
                            .collect(),
                        None,
                    ),
                    Err(err) => (Vec::new(), Some(err)),
                }
            }
            None => (
                Vec::new(),
                Some(if locale == "en" {
                    "No AI runtime configured for news translation. Configure one in Settings or switch to macOS native translation."
                        .into()
                } else {
                    "尚未配置 AI 运行时，当前显示原文。可在「基础设置」配置 AI 模型或切换为 macOS 原生翻译。"
                        .into()
                }),
            ),
        },
        _ => (Vec::new(), None),
    };

    if !fresh.is_empty() {
        let _ = store.save_news_translations(locale, engine, &fresh);
        translations.extend(fresh);
    }

    Ok(NewsTranslateOutput {
        locale: locale.into(),
        engine: engine.into(),
        translations,
        warning,
    })
}

// =========================================================================
// AI Assistant News Context & read_news Tool
// =========================================================================

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReadNewsArgs {
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    saved_only: bool,
    #[serde(default)]
    #[schemars(range(min = 1, max = 40))]
    limit: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewsContext {
    #[serde(default)]
    pub quoted: Vec<NewsStory>,
    #[serde(skip)]
    recent: Vec<NewsStory>,
    #[serde(skip)]
    saved: Vec<NewsStory>,
}

impl NewsContext {
    pub fn prepare(&mut self, store: &Store, runtime: &NewsRuntime) -> Result<()> {
        self.saved = store.saved_news()?;
        self.recent = runtime.latest();
        Ok(())
    }

    pub fn input(&self) -> Value {
        if self.quoted.is_empty() {
            return Value::Null;
        }
        json!({ "quoted": self.quoted })
    }

    pub fn tools(&self) -> Vec<ToolSpec> {
        if self.recent.is_empty() && self.saved.is_empty() && self.quoted.is_empty() {
            return vec![];
        }
        vec![ToolSpec::agent::<ReadNewsArgs>(
            "read_news",
            "读取当前资讯流中已拉取或用户收藏的财经新闻标题、摘要、发布时间、来源和关联标的。可按 symbol 或 savedOnly 筛选，用于结合投资日记和研究方法解读催化事件。",
        )]
    }

    pub fn read(&self, args: Value) -> Result<Value> {
        let q: ReadNewsArgs = parse_validated(args)?;
        let sym = q
            .symbol
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_uppercase());
        let cap = q.limit.unwrap_or(20).clamp(1, 40);
        let pool: &[NewsStory] = if q.saved_only {
            &self.saved
        } else if !self.recent.is_empty() {
            &self.recent
        } else {
            &self.saved
        };
        let mut items = Vec::new();
        for s in pool {
            if let Some(ref target) = sym {
                if !s.symbols.iter().any(|t| t == target)
                    && !s.title.to_ascii_uppercase().contains(target)
                {
                    continue;
                }
            }
            items.push(s);
            if items.len() >= cap {
                break;
            }
        }
        Ok(json!({
            "count": items.len(),
            "stories": items
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;

    #[test]
    fn parses_rss_strips_html_and_groups_duplicates() {
        let xml = r#"
        <rss version="2.0"><channel>
          <item>
            <title><![CDATA[NVIDIA &amp; TSMC&#8217;s Blackwell &mdash; EPS < $2?]]></title>
            <link>https://finance.yahoo.com/news/nvda-tsmc-123.html?utm_source=rss&amp;guccounter=1&amp;.tsrc=rss#top</link>
            <description><![CDATA[<p>Strong <b>AI demand</b> drives 2027 orders &nbsp;&amp;&nbsp; CapEx.</p>]]></description>
            <pubDate>Wed, 23 Dec 2026 09:30:00 -0500</pubDate>
            <source url="https://www.reuters.com">Reuters &amp; Co</source>
          </item>
        </channel></rss>
        "#;
        let a = parse_rss(xml, "NVDA", "Yahoo Finance");
        let b = parse_rss(xml, "TSM", "Yahoo Finance");
        assert_eq!(a.len(), 1);
        assert_eq!(
            a[0].title,
            "NVIDIA & TSMC\u{2019}s Blackwell \u{2014} EPS < $2?"
        );
        assert_eq!(a[0].summary, "Strong AI demand drives 2027 orders & CapEx.");
        assert_eq!(a[0].publisher, "Reuters & Co");
        assert_eq!(
            a[0].link,
            "https://finance.yahoo.com/news/nvda-tsmc-123.html"
        );
        assert_eq!(a[0].published_at, "2026-12-23T14:30:00Z");

        let grouped = group_stories(a.into_iter().chain(b).collect());
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].symbols, vec!["NVDA", "TSM"]);
    }

    #[test]
    fn detects_story_language_and_caches_translations_by_engine_and_locale() {
        assert!(needs_translation(
            "NVIDIA beats Q4 estimates on Blackwell ramp",
            "",
            "zh-CN"
        ));
        assert!(!needs_translation(
            "NVIDIA beats Q4 estimates on Blackwell ramp",
            "",
            "en"
        ));
        assert!(!needs_translation(
            "NVIDIA Blackwell 芯片出货量超市场预期",
            "",
            "zh-CN"
        ));
        assert!(needs_translation(
            "NVIDIA Blackwell 芯片出货量超市场预期",
            "",
            "en"
        ));
        assert!(!needs_translation("12345", "", "zh-CN"));

        let db = store::open(Path::new(":memory:")).unwrap();
        let entry_ai = NewsTranslationEntry {
            id: "https://finance.yahoo.com/news/nvda-1.html".into(),
            title: "英伟达四季度业绩超预期".into(),
            summary: "Blackwell 机柜良率提升。".into(),
        };
        let entry_macos = NewsTranslationEntry {
            id: "https://finance.yahoo.com/news/nvda-1.html".into(),
            title: "NVIDIA 超过第四季度预期".into(),
            summary: "Blackwell 机架收益率提升。".into(),
        };
        db.save_news_translations("zh-CN", "ai", std::slice::from_ref(&entry_ai))
            .unwrap();
        db.save_news_translations("zh-CN", "macos", std::slice::from_ref(&entry_macos))
            .unwrap();

        let ids = vec![entry_ai.id.clone()];
        let hit_ai = db.get_news_translations(&ids, "zh-CN", "ai").unwrap();
        let hit_macos = db.get_news_translations(&ids, "zh-CN", "macos").unwrap();
        let hit_en = db.get_news_translations(&ids, "en", "ai").unwrap();
        assert_eq!(hit_ai.get(&entry_ai.id), Some(&entry_ai));
        assert_eq!(hit_macos.get(&entry_macos.id), Some(&entry_macos));
        assert!(hit_en.is_empty());
    }

    #[test]
    fn validates_public_https_and_persists_bookmarks_and_feeds() {
        assert!(validate_public_https_url("http://example.com/rss").is_err());
        assert!(validate_public_https_url("https://127.0.0.1/rss").is_err());
        assert!(validate_public_https_url("https://192.168.1.5/rss").is_err());
        assert!(validate_public_https_url("https://feeds.reuters.com/finance").is_ok());

        let db = store::open(Path::new(":memory:")).unwrap();
        let saved_cfg = db
            .save_news_config(NewsConfig {
                feeds: vec![CustomFeed {
                    id: "f1".into(),
                    name: "财经精选".into(),
                    url: "https://feeds.finance.yahoo.com/rss/2.0/headline?s=NVDA".into(),
                    enabled: true,
                }],
            })
            .unwrap();
        assert_eq!(saved_cfg.feeds.len(), 1);

        let story = NewsStory {
            id: "https://finance.yahoo.com/news/mu-q1.html".into(),
            title: "Micron guides lower gross margin".into(),
            summary: "Consumer NAND softness weighs on near-term margin.".into(),
            publisher: "Yahoo Finance".into(),
            link: "https://finance.yahoo.com/news/mu-q1.html".into(),
            published_at: "2026-12-23T12:00:00Z".into(),
            symbols: vec!["MU".into()],
            provider: "Yahoo Finance".into(),
            saved: false,
        };
        db.save_news_item(story.clone(), false).unwrap();
        assert_eq!(db.saved_news().unwrap().len(), 1);
        db.save_news_item(story, true).unwrap();
        assert!(db.saved_news().unwrap().is_empty());
    }

    #[test]
    fn formats_localized_news_warnings_without_hardcoded_locale_separators() {
        assert_eq!(
            format_warnings(&[warning_key("news.warn.finnhubRateLimited")]),
            "news.warn.finnhubRateLimited"
        );
        let single_param = format_warnings(&[warning_with_params(
            "news.warn.yahooMarketUnavailable",
            json!({"detail": "HTTP 503"}),
        )]);
        let parsed: Value = serde_json::from_str(&single_param).unwrap();
        assert_eq!(parsed["key"], "news.warn.yahooMarketUnavailable");
        assert_eq!(parsed["params"]["detail"], "HTTP 503");

        let multi = format_warnings(&[
            warning_key("news.warn.finnhubRateLimited"),
            warning_with_params(
                "news.warn.yahooMarketUnavailable",
                json!({"detail": "news.warn.feedTooLarge"}),
            ),
        ]);
        let arr: Vec<Value> = serde_json::from_str(&multi).unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0], "news.warn.finnhubRateLimited");
        assert_eq!(arr[1]["key"], "news.warn.yahooMarketUnavailable");
    }

    #[test]
    fn normalizes_us_share_class_symbols_and_skips_indices_or_futures() {
        assert_eq!(normalize_symbol("nvda").as_deref(), Some("NVDA"));
        assert_eq!(normalize_symbol("BRK.B").as_deref(), Some("BRK-B"));
        assert_eq!(normalize_symbol("BRK-B").as_deref(), Some("BRK-B"));
        assert_eq!(normalize_symbol("^GSPC"), None);
        assert_eq!(normalize_symbol("CL.F"), None);
    }
}
