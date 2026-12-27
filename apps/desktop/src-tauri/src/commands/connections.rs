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
