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
pub(crate) fn get_research_protocol(
    state: State<store::Store>,
    locale: Option<String>,
) -> Result<model::ResearchProtocol> {
    state.research_protocol(locale.as_deref().unwrap_or("zh-CN"))
}
#[tauri::command]
pub(crate) fn save_research_protocol(
    state: State<store::Store>,
    enabled: bool,
    custom_prompt: String,
    locale: Option<String>,
) -> Result<model::ResearchProtocol> {
    state.save_research_protocol(enabled, custom_prompt, locale.as_deref().unwrap_or("zh-CN"))
}

#[tauri::command]
pub(crate) fn list_journal(
    state: State<store::Store>,
    sources: State<Arc<sources::Sources>>,
) -> Result<journal::JournalBundle> {
    let methods = state.methods(None).unwrap_or_default();
    let protocol_updated_at = state
        .research_protocol_stored()
        .ok()
        .filter(|p| p.enabled && !p.updated_at.trim().is_empty())
        .map(|p| p.updated_at);
    Ok(journal::enrich_bundle_for_ui(
        state.journal_bundle()?,
        &sources.warehouse,
        &methods,
        protocol_updated_at.as_deref(),
    ))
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
pub(crate) fn journal_day_history(
    state: State<store::Store>,
    session_date: String,
) -> Result<Vec<journal::JournalDay>> {
    state.journal_day_history(&session_date)
}
#[tauri::command]
pub(crate) fn list_entity_links(
    state: State<store::Store>,
    query: Option<links::EntityLinkQuery>,
) -> Result<Vec<links::EntityLink>> {
    state.list_entity_links(&query.unwrap_or_default())
}
#[tauri::command]
pub(crate) fn create_entity_link(
    state: State<store::Store>,
    input: links::CreateEntityLinkInput,
) -> Result<links::EntityLink> {
    state.create_entity_link(input)
}
#[tauri::command]
pub(crate) fn delete_entity_link(state: State<store::Store>, id: String) -> Result<bool> {
    state.delete_entity_link(&id)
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
    let configured = news_rt.resolve_finnhub_key(&dir).is_some();
    Ok(news::NewsStatus {
        finnhub_configured: configured,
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
    news::fetch_batch(&db, &news_rt, &dir, &sources, input).await
}
#[tauri::command]
pub(crate) async fn translate_news(
    db: State<'_, store::Store>,
    dir: State<'_, PathBuf>,
    connections: State<'_, model::Connections>,
    input: news::NewsTranslateInput,
) -> Result<news::NewsTranslateOutput> {
    let translator = if !input.cached_only && input.engine == "ai" {
        match input.provider {
            Some(model::Provider::Http) => {
                let endpoint = connections.select(&dir, input.http_id.as_deref())?;
                Some(crate::translate::Translator {
                    provider: model::Provider::Http,
                    endpoint: Some(endpoint),
                })
            }
            Some(provider) => Some(crate::translate::Translator {
                provider,
                endpoint: None,
            }),
            None => None,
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
