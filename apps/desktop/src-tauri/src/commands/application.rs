use super::*;

#[tauri::command]
pub(crate) fn set_locale(app: tauri::AppHandle, locale: String) -> Result<()> {
    let norm = if locale.to_ascii_lowercase().starts_with("en") {
        "en"
    } else {
        "zh-CN"
    };
    let next = menu::build(&app, norm).map_err(|e| format!("无法重建菜单栏：{e}"))?;
    app.set_menu(next)
        .map_err(|e| format!("无法切换菜单栏语言：{e}"))?;
    Ok(())
}
#[tauri::command]
pub(crate) fn app_updated(installation: State<Installation>) -> bool {
    installation.replaced()
}
#[tauri::command]
pub(crate) fn restart_app(
    app: tauri::AppHandle,
    installation: State<Installation>,
    runs: State<Runs>,
) -> Result<()> {
    if !installation.replaced() {
        return Err("暂时无法找到新版，请稍后再试".into());
    }
    if !runs.active.lock().unwrap().is_empty() {
        return Err("请等待回答完成或先停止生成".into());
    }
    app.request_restart();
    Ok(())
}
#[tauri::command]
pub(crate) fn open_external_url(app: tauri::AppHandle, url: String) -> Result<()> {
    let safe = net::validate_public_https_url(&url)?;
    app.opener()
        .open_url(safe, None::<&str>)
        .map_err(|_| "无法打开系统浏览器".into())
}
