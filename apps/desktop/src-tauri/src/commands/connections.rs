use super::*;

#[tauri::command]
pub(crate) fn edit_connection(app: tauri::AppHandle, dir: State<PathBuf>) -> Result<()> {
    let path = dir.join("connection.env");
    if path.exists() {
        if !path.is_file() || path.is_symlink() {
            return Err("无法打开连接配置".into());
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
            .map_err(|_| "无法初始化连接配置")?;
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|_| "请用本机文本编辑器打开 connection.env".into())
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
    model::brokerages::detect_all().await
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
    provider: String,
    input: Option<model::HttpConnectionInput>,
) -> Result<Value> {
    match provider.as_str() {
        "codex" | "claude" | "antigravity" => model::test_cli(&provider).await,
        "http" => {
            let endpoint = match input {
                Some(draft) => model::Endpoint::from_input(&dir, &draft)?,
                None => model::Endpoint::read(&dir)?,
            };
            let message = endpoint.test_probe().await?;
            Ok(json!({ "ok": true, "message": message }))
        }
        _ => Err("不支持的 AI 连接类型".into()),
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
        }
        _ => return Err("不支持的数据源配置项".into()),
    }
    crate::connection_env::data_source_keys_status(&dir, &news_rt)
}

#[tauri::command]
pub(crate) async fn test_data_source_key(
    dir: State<'_, PathBuf>,
    news_rt: State<'_, news::NewsRuntime>,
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
            news::verify_finnhub_key(&key).await?;
            Ok(json!({ "ok": true, "message": "finnhub.testOk" }))
        }
        _ => Err("该数据源不需要单独测试密钥".into()),
    }
}
