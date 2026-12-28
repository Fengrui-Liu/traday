use super::*;

#[tauri::command]
pub(crate) fn load_workspace(state: State<store::Store>) -> Result<Value> {
    state.load()
}
#[tauri::command]
pub(crate) fn list_methods(
    state: State<store::Store>,
    history: Option<String>,
) -> Result<Vec<methods::Method>> {
    state.methods(history.as_deref())
}
#[tauri::command]
pub(crate) fn change_method(
    state: State<store::Store>,
    item: methods::Method,
    remove: bool,
) -> Result<Option<methods::Method>> {
    state.change_method(item, remove)
}

#[tauri::command]
pub(crate) fn list_journal(state: State<store::Store>) -> Result<journal::JournalBundle> {
    state.journal_bundle()
}
#[tauri::command]
pub(crate) fn journal_entry_history(
    state: State<store::Store>,
    id: String,
) -> Result<Vec<journal::JournalEntry>> {
    state.journal_entry_history(&id)
}
#[tauri::command]
pub(crate) fn save_journal_entry(
    state: State<store::Store>,
    item: journal::JournalEntry,
    remove: bool,
) -> Result<Option<journal::JournalEntry>> {
    state.save_journal_entry(item, remove)
}
#[tauri::command]
pub(crate) fn save_journal_day(
    state: State<store::Store>,
    day: journal::JournalDay,
) -> Result<journal::JournalDay> {
    state.save_journal_day(day)
}
#[tauri::command]
pub(crate) fn save_journal_ticker(
    state: State<store::Store>,
    ticker: journal::JournalTicker,
    remove: bool,
) -> Result<Option<journal::JournalTicker>> {
    state.save_journal_ticker(ticker, remove)
}
#[tauri::command]
pub(crate) async fn journal_quotes(
    sources: State<'_, Arc<sources::Sources>>,
    symbols: Vec<String>,
    epoch: u64,
    cached_only: Option<bool>,
) -> Result<Value> {
    sources
        .journal_quotes(symbols, epoch, cached_only.unwrap_or(false))
        .await
}
#[tauri::command]
pub(crate) fn news_status(
    db: State<store::Store>,
    news_rt: State<news::NewsRuntime>,
    dir: State<PathBuf>,
) -> Result<news::NewsStatus> {
    let cfg = db.news_config()?;
    let saved = db.saved_news()?;
    let (configured, source, hint) = match news_rt.resolve_finnhub_key(&dir) {
        Some((_, src, masked)) => (true, src, masked),
        None => (false, String::new(), String::new()),
    };
    Ok(news::NewsStatus {
        finnhub_configured: configured,
        finnhub_source: source,
        finnhub_hint: hint,
        feeds: cfg.feeds,
        saved,
    })
}
#[tauri::command]
pub(crate) async fn fetch_news(
    db: State<'_, store::Store>,
    news_rt: State<'_, news::NewsRuntime>,
    dir: State<'_, PathBuf>,
    sources: State<'_, Arc<sources::Sources>>,
    input: news::NewsFetchInput,
) -> Result<news::NewsBatch> {
    let online = sources.access(input.epoch)?;
    news::fetch_batch(&db, &news_rt, &dir, online, input).await
}
#[tauri::command]
pub(crate) async fn translate_news(
    db: State<'_, store::Store>,
    dir: State<'_, PathBuf>,
    connections: State<'_, model::Connections>,
    input: news::NewsTranslateInput,
) -> Result<news::NewsTranslateOutput> {
    let translator = if !input.cached_only && input.engine == "ai" {
        match input.provider.as_deref() {
            Some("http") => {
                let endpoint = connections.select(&dir, input.http_id.as_deref())?;
                Some(model::Translator {
                    provider: "http".into(),
                    endpoint: Some(endpoint),
                })
            }
            Some(p @ ("codex" | "claude" | "antigravity")) => Some(model::Translator {
                provider: p.into(),
                endpoint: None,
            }),
            _ => None,
        }
    } else {
        None
    };
    news::translate_stories(&db, translator, input).await
}
#[tauri::command]
pub(crate) fn save_news_item(
    db: State<store::Store>,
    item: news::NewsStory,
    remove: bool,
) -> Result<Option<news::NewsStory>> {
    db.save_news_item(item, remove)
}
#[tauri::command]
pub(crate) fn save_news_feeds(
    db: State<store::Store>,
    feeds: Vec<news::CustomFeed>,
) -> Result<Vec<news::CustomFeed>> {
    Ok(db.save_news_config(news::NewsConfig { feeds })?.feeds)
}
#[tauri::command]
pub(crate) async fn set_finnhub_key(
    news_rt: State<'_, news::NewsRuntime>,
    key: Option<String>,
) -> Result<()> {
    match key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        None => news_rt.set_session_key(None),
        Some(k) => {
            news::verify_finnhub_key(k).await?;
            news_rt.set_session_key(Some(k.to_owned()))
        }
    }
}
#[tauri::command]
pub(crate) fn get_change(state: State<store::Store>, operation_id: String) -> Result<Option<i64>> {
    state.receipt(&operation_id)
}
#[tauri::command]
pub(crate) fn apply_board_change(
    state: State<store::Store>,
    change: store::Change,
) -> Result<Value> {
    state.apply(change)
}
