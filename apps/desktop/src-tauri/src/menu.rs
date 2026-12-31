use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    AppHandle, Emitter, Manager, Runtime,
};

pub const MENU_EVENT: &str = "traday://menu";

struct Labels {
    licenses: &'static str,
    about: &'static str,
    settings: &'static str,
    services: &'static str,
    hide: &'static str,
    hide_others: &'static str,
    show_all: &'static str,
    quit: &'static str,
    file: &'static str,
    focus_assistant: &'static str,
    new_chat: &'static str,
    new_board: &'static str,
    new_journal: &'static str,
    save_board: &'static str,
    close_window: &'static str,
    edit: &'static str,
    undo: &'static str,
    redo: &'static str,
    cut: &'static str,
    copy: &'static str,
    paste: &'static str,
    select_all: &'static str,
    view: &'static str,
    toggle_sidebar: &'static str,
    toggle_assistant: &'static str,
    edit_board: &'static str,
    refresh_news: &'static str,
    fullscreen: &'static str,
    go: &'static str,
    search: &'static str,
    boards: &'static str,
    journal: &'static str,
    news: &'static str,
    methods: &'static str,
    window: &'static str,
    minimize: &'static str,
    maximize: &'static str,
}

fn labels_for(locale: &str) -> Labels {
    if locale.to_ascii_lowercase().starts_with("en") {
        Labels {
            licenses: "Open Source Licenses…",
            about: "About Traday",
            settings: "Settings…",
            services: "Services",
            hide: "Hide Traday",
            hide_others: "Hide Others",
            show_all: "Show All",
            quit: "Quit Traday",
            file: "File",
            focus_assistant: "Focus Research Assistant",
            new_chat: "New Chat",
            new_board: "New Board…",
            new_journal: "Log Thesis with Assistant",
            save_board: "Save Board",
            close_window: "Close Window",
            edit: "Edit",
            undo: "Undo",
            redo: "Redo",
            cut: "Cut",
            copy: "Copy",
            paste: "Paste",
            select_all: "Select All",
            view: "View",
            toggle_sidebar: "Toggle Sidebar",
            toggle_assistant: "Toggle Assistant",
            edit_board: "Edit Current Board",
            refresh_news: "Refresh News Feed",
            fullscreen: "Enter Full Screen",
            go: "Go",
            search: "Search & Go…",
            boards: "My Boards",
            journal: "Investment Journal",
            news: "News Feed",
            methods: "Research Methods",
            window: "Window",
            minimize: "Minimize",
            maximize: "Zoom",
        }
    } else {
        Labels {
            licenses: "开源许可…",
            about: "关于 Traday",
            settings: "基础设置…",
            services: "服务",
            hide: "隐藏 Traday",
            hide_others: "隐藏其他",
            show_all: "全部显示",
            quit: "退出 Traday",
            file: "文件",
            focus_assistant: "聚焦研究助手",
            new_chat: "新对话",
            new_board: "新建看板…",
            new_journal: "与助手记录判断",
            save_board: "保存看板",
            close_window: "关闭窗口",
            edit: "编辑",
            undo: "撤销",
            redo: "重做",
            cut: "剪切",
            copy: "复制",
            paste: "粘贴",
            select_all: "全选",
            view: "视图",
            toggle_sidebar: "切换侧栏",
            toggle_assistant: "切换研究助手",
            edit_board: "编辑当前看板",
            refresh_news: "刷新资讯流",
            fullscreen: "进入全屏",
            go: "前往",
            search: "搜索与前往…",
            boards: "我的看板",
            journal: "投资日记",
            news: "资讯流",
            methods: "研究方法",
            window: "窗口",
            minimize: "最小化",
            maximize: "缩放",
        }
    }
}

pub fn build<R: Runtime>(app: &AppHandle<R>, locale: &str) -> tauri::Result<Menu<R>> {
    let l = labels_for(locale);

    // 1. App Menu
    let settings = MenuItem::with_id(app, "menu-settings", l.settings, true, Some("CmdOrCtrl+,"))?;
    let app_menu = Submenu::with_items(
        app,
        "Traday",
        true,
        &[
            &PredefinedMenuItem::about(app, Some(l.about), None)?,
            &MenuItem::with_id(app, "menu-licenses", l.licenses, true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &settings,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, Some(l.services))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, Some(l.hide))?,
            &PredefinedMenuItem::hide_others(app, Some(l.hide_others))?,
            &PredefinedMenuItem::show_all(app, Some(l.show_all))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, Some(l.quit))?,
        ],
    )?;

    // 2. File Menu
    let focus_assistant = MenuItem::with_id(
        app,
        "menu-focus-assistant",
        l.focus_assistant,
        true,
        Some("CmdOrCtrl+N"),
    )?;
    let new_chat = MenuItem::with_id(
        app,
        "menu-new-chat",
        l.new_chat,
        true,
        Some("CmdOrCtrl+Shift+N"),
    )?;
    let new_board = MenuItem::with_id(
        app,
        "menu-new-board",
        l.new_board,
        true,
        Some("CmdOrCtrl+Alt+N"),
    )?;
    let new_journal = MenuItem::with_id(
        app,
        "menu-new-journal",
        l.new_journal,
        true,
        Some("CmdOrCtrl+J"),
    )?;
    let save_board = MenuItem::with_id(
        app,
        "menu-save-board",
        l.save_board,
        true,
        Some("CmdOrCtrl+S"),
    )?;
    let file_menu = Submenu::with_items(
        app,
        l.file,
        true,
        &[
            &focus_assistant,
            &new_chat,
            &new_board,
            &new_journal,
            &PredefinedMenuItem::separator(app)?,
            &save_board,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, Some(l.close_window))?,
        ],
    )?;

    // 3. Edit Menu
    let edit_menu = Submenu::with_items(
        app,
        l.edit,
        true,
        &[
            &PredefinedMenuItem::undo(app, Some(l.undo))?,
            &PredefinedMenuItem::redo(app, Some(l.redo))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, Some(l.cut))?,
            &PredefinedMenuItem::copy(app, Some(l.copy))?,
            &PredefinedMenuItem::paste(app, Some(l.paste))?,
            &PredefinedMenuItem::select_all(app, Some(l.select_all))?,
        ],
    )?;

    // 4. View Menu
    let toggle_sidebar = MenuItem::with_id(
        app,
        "menu-toggle-sidebar",
        l.toggle_sidebar,
        true,
        Some("CmdOrCtrl+Alt+S"),
    )?;
    let toggle_assistant = MenuItem::with_id(
        app,
        "menu-toggle-assistant",
        l.toggle_assistant,
        true,
        Some("CmdOrCtrl+Alt+I"),
    )?;
    let edit_board = MenuItem::with_id(
        app,
        "menu-edit-board",
        l.edit_board,
        true,
        Some("CmdOrCtrl+Shift+L"),
    )?;
    let refresh_news = MenuItem::with_id(
        app,
        "menu-refresh-news",
        l.refresh_news,
        true,
        Some("CmdOrCtrl+R"),
    )?;
    let view_menu = Submenu::with_items(
        app,
        l.view,
        true,
        &[
            &toggle_sidebar,
            &toggle_assistant,
            &PredefinedMenuItem::separator(app)?,
            &edit_board,
            &refresh_news,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::fullscreen(app, Some(l.fullscreen))?,
        ],
    )?;

    // 5. Go Menu
    let search = MenuItem::with_id(app, "menu-search", l.search, true, Some("CmdOrCtrl+K"))?;
    let go_boards =
        MenuItem::with_id(app, "menu-page-boards", l.boards, true, Some("CmdOrCtrl+1"))?;
    let go_journal = MenuItem::with_id(
        app,
        "menu-page-journal",
        l.journal,
        true,
        Some("CmdOrCtrl+2"),
    )?;
    let go_news = MenuItem::with_id(app, "menu-page-news", l.news, true, Some("CmdOrCtrl+3"))?;
    let go_methods = MenuItem::with_id(
        app,
        "menu-page-methods",
        l.methods,
        true,
        Some("CmdOrCtrl+4"),
    )?;
    let go_menu = Submenu::with_items(
        app,
        l.go,
        true,
        &[
            &search,
            &PredefinedMenuItem::separator(app)?,
            &go_boards,
            &go_journal,
            &go_news,
            &go_methods,
        ],
    )?;

    // 6. Window Menu
    let window_menu = Submenu::with_items(
        app,
        l.window,
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some(l.minimize))?,
            &PredefinedMenuItem::maximize(app, Some(l.maximize))?,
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
