use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    AppHandle, Emitter, Manager, Runtime,
};

pub const MENU_EVENT: &str = "traday://menu";

pub fn build<R: Runtime>(app: &AppHandle<R>, locale: &str) -> tauri::Result<Menu<R>> {
    let en = locale.to_ascii_lowercase().starts_with("en");
    let t = |zh: &'static str, en_text: &'static str| if en { en_text } else { zh };
    let item = |id: &str, zh: &'static str, en_text: &'static str, accel: Option<&str>| {
        MenuItem::with_id(app, id, t(zh, en_text), true, accel)
    };
    let sep = || PredefinedMenuItem::separator(app);

    // 1. App Menu
    let app_menu = Submenu::with_items(
        app,
        "Traday",
        true,
        &[
            &PredefinedMenuItem::about(app, Some(t("关于 Traday", "About Traday")), None)?,
            &item("menu-licenses", "开源许可…", "Open Source Licenses…", None)?,
            &sep()?,
            &item(
                "menu-settings",
                "基础设置…",
                "Settings…",
                Some("CmdOrCtrl+,"),
            )?,
            &sep()?,
            &PredefinedMenuItem::services(app, Some(t("服务", "Services")))?,
            &sep()?,
            &PredefinedMenuItem::hide(app, Some(t("隐藏 Traday", "Hide Traday")))?,
            &PredefinedMenuItem::hide_others(app, Some(t("隐藏其他", "Hide Others")))?,
            &PredefinedMenuItem::show_all(app, Some(t("全部显示", "Show All")))?,
            &sep()?,
            &PredefinedMenuItem::quit(app, Some(t("退出 Traday", "Quit Traday")))?,
        ],
    )?;

    // 2. File Menu
    let file_menu = Submenu::with_items(
        app,
        t("文件", "File"),
        true,
        &[
            &item(
                "menu-focus-assistant",
                "聚焦研究助手",
                "Focus Research Assistant",
                Some("CmdOrCtrl+N"),
            )?,
            &item(
                "menu-new-chat",
                "新对话",
                "New Chat",
                Some("CmdOrCtrl+Shift+N"),
            )?,
            &item(
                "menu-new-board",
                "新建看板…",
                "New Board…",
                Some("CmdOrCtrl+Alt+N"),
            )?,
            &item(
                "menu-new-journal",
                "与助手记录判断",
                "Log Thesis with Assistant",
                Some("CmdOrCtrl+J"),
            )?,
            &sep()?,
            &item(
                "menu-save-board",
                "保存看板",
                "Save Board",
                Some("CmdOrCtrl+S"),
            )?,
            &sep()?,
            &PredefinedMenuItem::close_window(app, Some(t("关闭窗口", "Close Window")))?,
        ],
    )?;

    // 3. Edit Menu
    let edit_menu = Submenu::with_items(
        app,
        t("编辑", "Edit"),
        true,
        &[
            &PredefinedMenuItem::undo(app, Some(t("撤销", "Undo")))?,
            &PredefinedMenuItem::redo(app, Some(t("重做", "Redo")))?,
            &sep()?,
            &PredefinedMenuItem::cut(app, Some(t("剪切", "Cut")))?,
            &PredefinedMenuItem::copy(app, Some(t("复制", "Copy")))?,
            &PredefinedMenuItem::paste(app, Some(t("粘贴", "Paste")))?,
            &PredefinedMenuItem::select_all(app, Some(t("全选", "Select All")))?,
        ],
    )?;

    // 4. View Menu
    let view_menu = Submenu::with_items(
        app,
        t("视图", "View"),
        true,
        &[
            &item(
                "menu-toggle-sidebar",
                "切换侧栏",
                "Toggle Sidebar",
                Some("CmdOrCtrl+Alt+S"),
            )?,
            &item(
                "menu-toggle-assistant",
                "切换研究助手",
                "Toggle Assistant",
                Some("CmdOrCtrl+Alt+I"),
            )?,
            &sep()?,
            &item(
                "menu-edit-board",
                "编辑当前看板",
                "Edit Current Board",
                Some("CmdOrCtrl+Shift+L"),
            )?,
            &item(
                "menu-refresh-news",
                "刷新资讯流",
                "Refresh News Feed",
                Some("CmdOrCtrl+R"),
            )?,
            &sep()?,
            &PredefinedMenuItem::fullscreen(app, Some(t("进入全屏", "Enter Full Screen")))?,
        ],
    )?;

    // 5. Go Menu
    let go_menu = Submenu::with_items(
        app,
        t("前往", "Go"),
        true,
        &[
            &item(
                "menu-search",
                "搜索与前往…",
                "Search & Go…",
                Some("CmdOrCtrl+K"),
            )?,
            &sep()?,
            &item(
                "menu-page-boards",
                "我的看板",
                "My Boards",
                Some("CmdOrCtrl+1"),
            )?,
            &item(
                "menu-page-journal",
                "投资日记",
                "Investment Journal",
                Some("CmdOrCtrl+2"),
            )?,
            &item("menu-page-news", "资讯流", "News Feed", Some("CmdOrCtrl+3"))?,
            &item(
                "menu-page-methods",
                "研究方法",
                "Research Methods",
                Some("CmdOrCtrl+4"),
            )?,
        ],
    )?;

    // 6. Window Menu
    let window_menu = Submenu::with_items(
        app,
        t("窗口", "Window"),
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some(t("最小化", "Minimize")))?,
            &PredefinedMenuItem::maximize(app, Some(t("缩放", "Zoom")))?,
        ],
    )?;

    Menu::with_items(
        app,
        &[
            &app_menu,
            &file_menu,
            &edit_menu,
            &view_menu,
            &go_menu,
            &window_menu,
        ],
    )
}

pub fn dispatch<R: Runtime>(app: &AppHandle<R>, id: &str) {
    if id == "menu-licenses" {
        use tauri_plugin_opener::OpenerExt;
        let file = "THIRD_PARTY_NOTICES.txt";
        if let Ok(dir) = app.path().resource_dir() {
            let path = dir.join(file);
            #[cfg(debug_assertions)]
            let path = if path.exists() {
                path
            } else {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file)
            };
            if path.is_file() {
                let _ = app.opener().open_path(path.to_string_lossy(), None::<&str>);
            }
        }
        return;
    }
    if !id.starts_with("menu-") {
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.emit(MENU_EVENT, id);
    }
}
