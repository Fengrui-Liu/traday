use super::*;

#[tauri::command]
pub(crate) fn list_tools(sources: State<Arc<sources::Sources>>) -> Value {
    sources.catalog()
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SchemaModel {
    provider: model::Provider,
    http_id: Option<String>,
}
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn connect_table(
    state: State<'_, store::Store>,
    sources: State<'_, Arc<sources::Sources>>,
    local_mcp: State<'_, crate::local_mcp::LocalMcpManager>,
    epoch: u64,
    input: sources::Endpoint,
    dir: State<'_, PathBuf>,
    connections: State<'_, model::Connections>,
    model: Option<SchemaModel>,
) -> Result<Value> {
    let designer = if let Some(SchemaModel { provider, http_id }) = model {
        let endpoint = if provider == model::Provider::Http {
            Some(connections.select(&dir, http_id.as_deref())?)
        } else {
            None
        };
        Some(model::Designer { provider, endpoint })
    } else {
        None
    };
    let res = sources.connect_with(&state, epoch, input, designer).await?;
    local_mcp.stop();
    Ok(res)
}
#[tauri::command]
pub(crate) async fn connect_mcp(
    state: State<'_, store::Store>,
    sources: State<'_, Arc<sources::Sources>>,
    local_mcp: State<'_, crate::local_mcp::LocalMcpManager>,
    epoch: u64,
    input: sources::McpInput,
) -> Result<Value> {
    let res = sources.connect_mcp(&state, epoch, input).await?;
    local_mcp.stop();
    Ok(res)
}
#[tauri::command]
pub(crate) async fn refresh_mcp(
    state: State<'_, store::Store>,
    sources: State<'_, Arc<sources::Sources>>,
    local_mcp: State<'_, crate::local_mcp::LocalMcpManager>,
    epoch: u64,
    id: String,
) -> Result<Value> {
    let res = sources.refresh_mcp(&state, epoch, id).await?;
    local_mcp.stop();
    Ok(res)
}
#[tauri::command]
pub(crate) fn authorize_mcp(
    state: State<store::Store>,
    sources: State<Arc<sources::Sources>>,
    local_mcp: State<crate::local_mcp::LocalMcpManager>,
    epoch: u64,
    id: String,
    names: Vec<String>,
) -> Result<Value> {
    let res = sources.authorize_mcp(&state, epoch, &id, names)?;
    local_mcp.stop();
    Ok(res)
}
#[tauri::command]
pub(crate) fn set_source(
    state: State<store::Store>,
    sources: State<Arc<sources::Sources>>,
    local_mcp: State<crate::local_mcp::LocalMcpManager>,
    epoch: u64,
    id: String,
    enabled: Option<bool>,
) -> Result<Value> {
    let res = sources.set_source(&state, epoch, id, enabled)?;
    local_mcp.stop();
    Ok(res)
}
#[tauri::command]
pub(crate) async fn query_data(
    sources: State<'_, Arc<sources::Sources>>,
    request: InterpreterRequest,
    script: Option<scripts::Script>,
    query_id: Option<uuid::Uuid>,
    date: String,
    epoch: u64,
) -> Result<Value> {
    if let Some(script) = script {
        let id = query_id.ok_or("error.missingQueryId")?;
        let cancel = sources.scripts.register(id)?;
        let result = tokio::select! {
            biased;
            _=cancel=>Err("error.queryCancelled".into()),
            result=scripts::query(&sources, script, request, &date, epoch)=>result,
        };
        sources.scripts.cancel(id);
        return result;
    }
    sources
        .run(
            Caller::Dashboard,
            &request.name,
            request.arguments,
            &date,
            epoch,
        )
        .await
}
#[tauri::command]
pub(crate) fn cancel_query(sources: State<Arc<sources::Sources>>, query_id: uuid::Uuid) {
    sources.scripts.cancel(query_id)
}
#[tauri::command]
pub(crate) fn undo_financials_batch(
    sources: State<Arc<sources::Sources>>,
    batch_id: String,
) -> Result<Value> {
    crate::financials::undo_batch(&sources.warehouse, &batch_id)
}
#[tauri::command]
pub(crate) fn undo_portfolio_batch(
    sources: State<Arc<sources::Sources>>,
    batch_id: String,
) -> Result<Value> {
    crate::portfolio::undo_batch(&sources.warehouse, &batch_id)
}
#[tauri::command]
pub(crate) async fn save_portfolio_plan(
    state: State<'_, store::Store>,
    sources: State<'_, Arc<sources::Sources>>,
    proposal: crate::portfolio::PortfolioPlanProposal,
) -> Result<crate::portfolio::PortfolioPlan> {
    crate::portfolio::save_portfolio_plan(&sources, &state, proposal).await
}
#[tauri::command]
pub(crate) fn list_portfolio_plans(
    sources: State<'_, Arc<sources::Sources>>,
    account_scope: Option<String>,
) -> Result<Vec<crate::portfolio::PortfolioPlan>> {
    crate::portfolio::list_portfolio_plans(&sources.warehouse, account_scope.as_deref())
}
#[tauri::command]
pub(crate) fn compare_portfolio_plan(
    state: State<'_, store::Store>,
    sources: State<'_, Arc<sources::Sources>>,
    plan_id: String,
    revision: i64,
) -> Result<crate::portfolio::PortfolioPlanComparison> {
    crate::portfolio::compare_portfolio_plan(&sources.warehouse, Some(&state), &plan_id, revision)
}
