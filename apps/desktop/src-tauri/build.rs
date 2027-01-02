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
                "get_research_protocol",
                "save_research_protocol",
                "list_journal",
                "journal_entry_history",
                "save_journal_entry",
                "save_journal_day",
                "journal_day_history",
                "journal_quotes",
                "list_entity_links",
                "create_entity_link",
                "delete_entity_link",
                "news_status",
                "fetch_news",
                "translate_news",
                "save_news_item",
                "save_news_feeds",
                "get_change",
                "apply_board_change",
            ],
        ),
        (
            "assistant",
            &[
                "provider_chats",
                "assistant_capabilities",
                "cancel_turn",
                "start_turn",
                "resolve_approval",
            ],
        ),
        (
            "connections",
            &[
                "edit_connection",
                "connections",
                "cli_brokerages",
                "save_http_connection",
                "test_connection",
                "data_source_keys",
                "save_data_source_key",
                "test_data_source_key",
                "local_mcp_status",
                "start_local_mcp",
                "stop_local_mcp",
                "local_mcp_client_config",
            ],
        ),
        (
            "data",
            &[
                "list_tools",
                "connect_table",
                "connect_mcp",
                "refresh_mcp",
                "authorize_mcp",
                "set_source",
                "query_data",
                "cancel_query",
                "undo_financials_batch",
                "undo_portfolio_batch",
                "save_portfolio_plan",
                "list_portfolio_plans",
                "compare_portfolio_plan",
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
    build_macos_translate(&out);
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(names.leak())),
    )
    .expect("tauri build")
}

fn build_macos_translate(out: &Path) {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let swift_src = Path::new("swift/macos_translate.swift");
    println!("cargo:rerun-if-changed={}", swift_src.display());
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        other => panic!("Unsupported macOS arch for Swift bridge: {other:?}"),
    };
    let target = format!("{arch}-apple-macosx15.0");
    let module_cache = out.join("swift-module-cache");
    std::fs::create_dir_all(&module_cache).expect("create swift module cache dir");
    let obj_path = out.join("macos_translate.o");
    let lib_path = out.join("libmacos_translate.a");

    let status = std::process::Command::new("swiftc")
        .args(["-parse-as-library", "-emit-object", "-O"])
        .args(["-target", &target])
        .arg("-module-cache-path")
        .arg(&module_cache)
        .arg(swift_src)
        .arg("-o")
        .arg(&obj_path)
        .status()
        .expect("invoke swiftc for macos_translate.swift");
    assert!(
        status.success(),
        "swiftc failed compiling macos_translate.swift"
    );

    let ar_status = std::process::Command::new("ar")
        .arg("rcs")
        .arg(&lib_path)
        .arg(&obj_path)
        .status()
        .expect("invoke ar for libmacos_translate.a");
    assert!(
        ar_status.success(),
        "ar failed archiving libmacos_translate.a"
    );

    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=macos_translate");
    println!("cargo:rustc-link-lib=framework=Translation");
    println!("cargo:rustc-link-lib=framework=Foundation");
    if let Ok(sdk_out) = std::process::Command::new("xcrun")
        .arg("--show-sdk-path")
        .output()
    {
        if sdk_out.status.success() {
            let sdk = String::from_utf8_lossy(&sdk_out.stdout).trim().to_owned();
            if !sdk.is_empty() {
                println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
            }
        }
    }
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}
