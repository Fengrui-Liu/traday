use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=openui/openui_validator.js");
    println!("cargo:rerun-if-changed=openui/openui_guide.txt");
    for file in ["openui/openui_validator.js", "openui/openui_guide.txt"] {
        assert!(
            Path::new(file).exists(),
            "Missing {file}. Run `pnpm --filter traday-desktop run build:validator` (or `pnpm build:desktop`) before running Cargo directly."
        );
    }

    // The handler and Tauri manifest share this list. Capability grants stay explicit.
    const COMMANDS: &[(&str, &[&str])] = &[
        (
            "application",
            &[
                "set_locale",
                "app_updated",
                "restart_app",
                "open_external_url",
            ],
        ),
        (
            "workspace",
            &[
                "load_workspace",
                "list_methods",
                "change_method",
                "list_journal",
                "journal_entry_history",
                "save_journal_entry",
                "save_journal_day",
                "save_journal_ticker",
                "journal_quotes",
                "news_status",
                "fetch_news",
                "save_news_item",
                "save_news_feeds",
                "set_finnhub_key",
                "get_change",
                "apply_board_change",
            ],
        ),
        (
            "assistant",
            &["provider_chats", "cancel_turn", "start_turn"],
        ),
        (
            "connections",
            &[
                "edit_connection",
                "connections",
                "save_http_connection",
                "test_connection",
                "data_source_keys",
                "save_data_source_key",
                "test_data_source_key",
            ],
        ),
        (
            "data",
            &[
                "list_tools",
                "set_market_access",
                "connect_table",
                "connect_mcp",
                "refresh_mcp",
                "authorize_mcp",
                "set_source",
                "query_data",
                "cancel_query",
                "undo_financials_batch",
            ],
        ),
    ];
    let mut names = Vec::new();
    let mut paths = Vec::new();
    for &(group, commands) in COMMANDS {
        for &name in commands {
            names.push(name);
            paths.push(format!("commands::{group}::{name}"));
        }
    }
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(
        out.join("handler.rs"),
        format!("tauri::generate_handler![{}]", paths.join(",")),
    )
    .unwrap();
    std::fs::write(out.join("commands.txt"), names.join("\n")).unwrap();
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(names.leak())),
    )
    .expect("tauri build")
}
