use super::*;

#[tauri::command]
pub(crate) fn edit_connection(app: tauri::AppHandle, dir: State<PathBuf>) -> Result<()> {
    let path = dir.join("connection.env");
    if path.exists() {
        if !path.is_file() || path.is_symlink() {
            return Err("error.connectionFileOpen".into());
        }
    } else {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        opts.open(&path)
            .and_then(|mut f| f.write_all(b"TRADAY_BASE_URL=\nTRADAY_MODEL=\nTRADAY_API_KEY=\n\n# TRADAY_SEC_USER_AGENT=\n\n# TRADAY_MCP_QUOTES_URL=\n# TRADAY_MCP_QUOTES_TOKEN=\n"))
            .map_err(|_| "error.connectionFileInit")?;
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|_| "error.connectionFileEdit".into())
}
#[tauri::command]
pub(crate) fn connections(
    dir: State<PathBuf>,
    connections: State<model::Connections>,
) -> Result<Value> {
    connections.detect(&dir)
}
#[tauri::command]
pub(crate) async fn cli_brokerages() -> Result<Value> {
    crate::portfolio::brokerages::detect_all().await
}
#[tauri::command]
pub(crate) fn save_http_connection(
    dir: State<PathBuf>,
    connections: State<model::Connections>,
    input: model::HttpConnectionInput,
) -> Result<Value> {
    model::Endpoint::save(&dir, input)?;
    connections.detect(&dir)
}
#[tauri::command]
pub(crate) async fn test_connection(
    dir: State<'_, PathBuf>,
    provider: model::Provider,
    input: Option<model::HttpConnectionInput>,
) -> Result<Value> {
    match provider {
        model::Provider::Codex | model::Provider::Claude | model::Provider::Antigravity => {
            model::test_cli(provider).await
        }
        model::Provider::Http => {
            let endpoint = match input {
                Some(draft) => model::Endpoint::from_input(&dir, &draft)?,
                None => model::Endpoint::read(&dir)?,
            };
            let message = endpoint.test_probe().await?;
            Ok(json!({ "ok": true, "message": message }))
        }
    }
}

#[tauri::command]
pub(crate) fn data_source_keys(
    dir: State<PathBuf>,
    news_rt: State<news::NewsRuntime>,
) -> Result<Value> {
    crate::connection_env::data_source_keys_status(&dir, &news_rt)
}

#[tauri::command]
pub(crate) fn save_data_source_key(
    dir: State<PathBuf>,
    news_rt: State<news::NewsRuntime>,
    sources: State<Arc<sources::Sources>>,
    source: String,
    value: Option<String>,
) -> Result<Value> {
    match source.as_str() {
        "finnhub" => {
            crate::connection_env::upsert_key(&dir, "FINNHUB_API_KEY", value.as_deref())?;
            news_rt.set_session_key(None)?;
        }
        "sec" => {
            crate::connection_env::upsert_key(&dir, "TRADAY_SEC_USER_AGENT", value.as_deref())?;
            sources.warehouse.clear_sec_cooldown()?;
        }
        _ => return Err("error.unsupportedDataSource".into()),
    }
    crate::connection_env::data_source_keys_status(&dir, &news_rt)
}

#[tauri::command]
pub(crate) async fn test_data_source_key(
    dir: State<'_, PathBuf>,
    news_rt: State<'_, news::NewsRuntime>,
    sources: State<'_, Arc<sources::Sources>>,
    source: String,
    draft: Option<String>,
) -> Result<Value> {
    match source.as_str() {
        "finnhub" => {
            let key = match draft.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
                Some(k) => k.to_owned(),
                None => news_rt
                    .resolve_finnhub_key(&dir)
                    .map(|(k, _, _)| k)
                    .ok_or("finnhub.missingKey")?,
            };
            news::verify_finnhub_key(&sources.http_app, &key).await?;
            Ok(json!({ "ok": true, "message": "finnhub.testOk" }))
        }
        _ => Err("error.dataSourceNoKeyTest".into()),
    }
}

#[tauri::command]
pub(crate) fn local_mcp_status(
    mgr: State<crate::local_mcp::LocalMcpManager>,
) -> crate::local_mcp::LocalMcpStatus {
    mgr.status()
}

#[tauri::command]
pub(crate) async fn start_local_mcp(
    mgr: State<'_, crate::local_mcp::LocalMcpManager>,
    sources: State<'_, Arc<sources::Sources>>,
    store: State<'_, store::Store>,
    port: Option<u16>,
) -> Result<crate::local_mcp::LocalMcpStatus> {
    mgr.start(sources.inner().clone(), store.inner().clone(), port)
        .await
}

#[tauri::command]
pub(crate) fn stop_local_mcp(
    mgr: State<crate::local_mcp::LocalMcpManager>,
) -> crate::local_mcp::LocalMcpStatus {
    mgr.stop()
}

#[tauri::command]
pub(crate) fn local_mcp_client_config(
    mgr: State<crate::local_mcp::LocalMcpManager>,
    client: String,
) -> Result<()> {
    mgr.copy_client_config(&client)
}
