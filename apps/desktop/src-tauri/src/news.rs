use crate::{store::Store, tools::parameters};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use rusqlite::{params, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

type Result<T> = std::result::Result<T, String>;

const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;
const MAX_FEEDS: usize = 12;
const YAHOO_MARKET_RSS_URL: &str =
    "https://feeds.finance.yahoo.com/rss/2.0/headline?s=%5EGSPC,%5EIXIC,%5EDJI&region=US&lang=en-US";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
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

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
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

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewsStatus {
    pub finnhub_configured: bool,
    pub finnhub_source: String,
    pub finnhub_hint: String,
    pub feeds: Vec<CustomFeed>,
    pub saved: Vec<NewsStory>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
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
}

fn default_days() -> u8 {
    3
}

/// In-memory session state for optional Finnhub key and latest fetched stories.
#[derive(Clone, Default)]
pub struct NewsRuntime {
    session_key: std::sync::Arc<Mutex<Option<String>>>,
    latest: std::sync::Arc<Mutex<Vec<NewsStory>>>,
}

impl NewsRuntime {
    pub fn set_session_key(&self, key: Option<String>) -> Result<()> {
        let mut guard = self.session_key.lock().map_err(|_| "资讯状态繁忙")?;
        *guard = key;
        Ok(())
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
    let ok = !sym.is_empty()
        && sym.len() <= 15
        && sym.as_bytes()[0].is_ascii_uppercase()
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
        let conn = self.0.lock().map_err(|_| "数据库繁忙")?;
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
        let conn = self.0.lock().map_err(|_| "数据库繁忙")?;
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
        let conn = self.0.lock().map_err(|_| "数据库繁忙")?;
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
        let conn = self.0.lock().map_err(|_| "数据库繁忙")?;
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
}

// =========================================================================
// Live Fetcher: Public Yahoo RSS + Custom RSS + Optional Finnhub
// =========================================================================

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Mozilla/5.0 traday")
        .build()
        .map_err(|_| "无法创建资讯请求连接".into())
}

pub async fn verify_finnhub_key(key: &str) -> Result<()> {
    let trimmed = key.trim();
    if !valid_api_key(trimmed) {
        return Err("Finnhub API Key 格式无效".into());
    }
    let client = http_client()?;
    let resp = client
        .get("https://finnhub.io/api/v1/news?category=general")
        .header("X-Finnhub-Token", trimmed)
        .send()
        .await
        .map_err(|_| "无法连接 Finnhub，请检查网络".to_string())?;
    match resp.status().as_u16() {
        200 => Ok(()),
        401 | 403 => Err("Finnhub API Key 无效或无权限".into()),
        429 => Err("Finnhub 请求过于频繁，请稍后重试".into()),
        code => Err(format!("Finnhub 返回异常状态 HTTP {code}")),
    }
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("拉取失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let bytes = resp.bytes().await.map_err(|_| "读取响应失败".to_string())?;
    if bytes.len() > MAX_FEED_BYTES {
        return Err("资讯源响应超过 2 MB 限制".into());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn fetch_finnhub(
    client: &reqwest::Client,
    key: &str,
    symbols: &[String],
    include_market: bool,
    days: u8,
) -> (Vec<NewsStory>, Vec<String>) {
    let mut stories = Vec::new();
    let mut warnings = Vec::new();
    let now = Utc::now().date_naive();

    if include_market {
        match client
            .get("https://finnhub.io/api/v1/news?category=general")
            .header("X-Finnhub-Token", key)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(items) = resp.json::<Vec<Value>>().await {
                    for v in items.into_iter().take(40) {
                        if let Some(story) = parse_finnhub_item(&v, "宏观") {
                            stories.push(story);
                        }
                    }
                }
            }
            Ok(resp) => warnings.push(format!("Finnhub 综合资讯 HTTP {}", resp.status().as_u16())),
            Err(_) => warnings.push("Finnhub 综合资讯连接失败".into()),
        }
    }

    let lookback = i64::from(days.clamp(1, 5));
    let from = (now - ChronoDuration::days(lookback))
        .format("%Y-%m-%d")
        .to_string();
    let to = now.format("%Y-%m-%d").to_string();
    for sym in symbols.iter().take(10) {
        let url =
            format!("https://finnhub.io/api/v1/company-news?symbol={sym}&from={from}&to={to}");
        match client.get(&url).header("X-Finnhub-Token", key).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(items) = resp.json::<Vec<Value>>().await {
                    for v in items.into_iter().take(20) {
                        if let Some(story) = parse_finnhub_item(&v, sym) {
                            stories.push(story);
                        }
                    }
                }
            }
            Ok(resp) if resp.status().as_u16() == 429 => {
                warnings.push("Finnhub 触发限流，已保留已获取部分".into());
                break;
            }
            _ => {}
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
        .map(|dt| dt.to_rfc3339())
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
    online: bool,
    input: NewsFetchInput,
) -> Result<NewsBatch> {
    let saved = store.saved_news()?;
    let saved_ids: HashSet<String> = saved.iter().map(|s| s.id.clone()).collect();
    if !online {
        return Err("公开数据访问已关闭，请在「基础设置」中开启后刷新资讯流".into());
    }
    let symbols: Vec<String> = input
        .symbols
        .into_iter()
        .filter_map(|s| normalize_symbol(&s))
        .fold(Vec::new(), |mut acc, s| {
            if !acc.contains(&s) && acc.len() < 16 {
                acc.push(s);
            }
            acc
        });

    let cfg = store.news_config()?;
    let client = http_client()?;
    let mut raw = Vec::new();
    let mut sources_used = Vec::new();
    let mut warnings = Vec::new();

    // 1. Optional Finnhub source
    if let Some((key, _, _)) = runtime.resolve_finnhub_key(app_dir) {
        let (fh, fh_warn) =
            fetch_finnhub(&client, &key, &symbols, input.include_market, input.days).await;
        if !fh.is_empty() {
            sources_used.push("Finnhub".into());
            raw.extend(fh);
        }
        warnings.extend(fh_warn);
    }

    // 2. Built-in free Yahoo Finance RSS for tracked tickers (bounded parallel JoinSet)
    let mut yahoo_hits = 0usize;
    for chunk in symbols.chunks(4) {
        let mut set = tokio::task::JoinSet::new();
        for sym in chunk {
            let url = format!(
                "https://feeds.finance.yahoo.com/rss/2.0/headline?s={sym}&region=US&lang=en-US"
            );
            let c = client.clone();
            let s = sym.clone();
            set.spawn(async move { (s, fetch_text(&c, &url).await) });
        }
        while let Some(joined) = set.join_next().await {
            if let Ok((sym, Ok(xml))) = joined {
                let parsed = parse_rss(&xml, &sym, "Yahoo Finance");
                yahoo_hits += parsed.len();
                raw.extend(parsed);
            }
        }
    }

    // 3. Built-in free Market RSS when include_market is on
    if input.include_market {
        match fetch_text(&client, YAHOO_MARKET_RSS_URL).await {
            Ok(xml) => {
                let parsed = parse_rss(&xml, "宏观", "Yahoo Finance");
                yahoo_hits += parsed.len();
                raw.extend(parsed.into_iter().take(25));
            }
            Err(e) => warnings.push(format!("Yahoo 宏观资讯源暂不可用（{e}）")),
        }
    }
    if yahoo_hits > 0 {
        sources_used.push("Yahoo Finance RSS".into());
    }

    // 4. User custom HTTPS RSS/Atom/JSON feeds (with DNS-pinned SSRF protection)
    for feed in cfg.feeds.into_iter().filter(|f| f.enabled) {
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
                let parsed = parse_rss(&xml, "自定义源", &feed.name);
                if !parsed.is_empty() {
                    sources_used.push(feed.name.clone());
                    raw.extend(parsed.into_iter().take(25));
                }
            }
            Err(e) => warnings.push(format!("{} 拉取失败（{e}）", feed.name)),
        }
    }

    let mut stories = group_stories(raw);
    for s in &mut stories {
        s.saved = saved_ids.contains(&s.id);
    }
    if stories.is_empty() && !warnings.is_empty() {
        return Err(warnings.join("；"));
    }

    runtime.set_latest(stories.clone());
    Ok(NewsBatch {
        stories,
        fetched_at: Utc::now().to_rfc3339(),
        sources_used,
        warning: (!warnings.is_empty()).then(|| warnings.join("；")),
    })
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
    out.truncate(120);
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
/// their text by item position so wire-service attribution (e.g. Yahoo Finance
/// `<source>Reuters</source>`) is preserved.
fn extract_rss_sources(xml: &str) -> Vec<Option<String>> {
    xml.split("<item")
        .skip(1)
        .map(|chunk| {
            let block = chunk.split("</item>").next().unwrap_or(chunk);
            let rest = block.split("<source").nth(1)?;
            let inner = rest.split_once('>')?.1.split("</source>").next()?;
            let cleaned = strip_html(inner);
            (!cleaned.is_empty()).then_some(cleaned)
        })
        .collect()
}

fn strip_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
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

    pub fn tools(&self) -> Vec<Value> {
        if self.recent.is_empty() && self.saved.is_empty() && self.quoted.is_empty() {
            return vec![];
        }
        vec![json!({
            "name": "read_news",
            "description": "读取当前资讯流中已拉取或用户收藏的财经新闻标题、摘要、发布时间、来源和关联标的。可按 symbol 或 savedOnly 筛选，用于结合投资日记和研究方法解读催化事件。",
            "parameters": parameters::<ReadNewsArgs>(),
            "callers": ["agent"]
        })]
    }

    pub fn read(&self, args: Value) -> Result<Value> {
        let q: ReadNewsArgs = serde_json::from_value(args).map_err(|_| "请检查 read_news 参数")?;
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
            <title><![CDATA[NVIDIA &amp; TSMC expand Blackwell capacity]]></title>
            <link>https://finance.yahoo.com/news/nvda-tsmc-123.html?utm_source=rss&amp;guccounter=1&amp;.tsrc=rss#top</link>
            <description><![CDATA[<p>Strong <b>AI demand</b> drives 2027 orders.</p>]]></description>
            <pubDate>Wed, 23 Dec 2026 14:30:00 GMT</pubDate>
            <source>Reuters</source>
          </item>
        </channel></rss>
        "#;
        let a = parse_rss(xml, "NVDA", "Yahoo Finance");
        let b = parse_rss(xml, "TSM", "Yahoo Finance");
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].title, "NVIDIA & TSMC expand Blackwell capacity");
        assert_eq!(a[0].summary, "Strong AI demand drives 2027 orders.");
        assert_eq!(a[0].publisher, "Reuters");
        assert_eq!(
            a[0].link,
            "https://finance.yahoo.com/news/nvda-tsmc-123.html"
        );

        let grouped = group_stories(a.into_iter().chain(b).collect());
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].symbols, vec!["NVDA", "TSM"]);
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
}
