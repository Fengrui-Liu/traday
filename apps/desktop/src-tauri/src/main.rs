#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod calendar;
mod connection_env;
mod db_migrations;
mod financials;
mod installation;
#[cfg(test)]
mod ipc_types;
mod journal;
mod links;
mod local_mcp;
mod menu;
mod methods;
mod model;
mod net;
mod news;
mod openui;
mod portfolio;
#[cfg(test)]
mod regression;
mod scripts;
mod sources;
mod store;
mod tools;
mod translate;
mod warehouse;
use installation::Installation;
use model::{antigravity, claude, codex, ChatSession, Result};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tauri::{ipc::Channel, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::watch;
use tools::{Caller, InterpreterRequest};

struct RunningTurn {
    chat: Option<uuid::Uuid>,
    stop: watch::Sender<bool>,
    approvals: Arc<model::approvals::ApprovalHub>,
}

#[derive(Default, Clone)]
struct Runs {
    active: Arc<Mutex<HashMap<String, RunningTurn>>>,
    session_allowed: Arc<Mutex<HashSet<(String, String)>>>,
}

mod commands;

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(scripts::CHILD)) {
        return scripts::worker();
    }
    let context = tauri::generate_context!();
    #[cfg(all(debug_assertions, not(feature = "native-test")))]
    let context = {
        let mut c = context;
        c.config_mut().identifier = "app.traday.desktop.dev".into();
        c
    };
    #[cfg(feature = "native-test")]
    let context = {
        let mut c = context;
        c.config_mut().app.windows[0].create = false;
        c.config_mut().app.windows[0].background_throttling =
            Some(tauri::utils::config::BackgroundThrottlingPolicy::Disabled);
        c
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .menu(|handle| menu::build(handle, "zh-CN"))
        .on_menu_event(|app, event| menu::dispatch(app, event.id().as_ref()))
        .setup(|app| {
            app.manage(Installation::capture(std::env::current_exe()?)?);
            #[cfg(not(feature = "native-test"))]
            let root = app.path().app_data_dir()?;
            #[cfg(feature = "native-test")]
            let root = {
                let directory = tempfile::tempdir()?;
                let path = directory.path().to_owned();
                app.manage(directory);
                path
            };
            std::fs::create_dir_all(&root)?;
            let db = store::open(&root.join("traday.sqlite")).map_err(std::io::Error::other)?;
            let warehouse = warehouse::Warehouse::open(&root.join("datasets.sqlite"))
                .map_err(std::io::Error::other)?;
            let news_rt = news::NewsRuntime::default();
            app.manage(Arc::new(
                sources::Sources::with_warehouse(
                    true,
                    db.data_plane().map_err(std::io::Error::other)?,
                    warehouse,
                    &root,
                )
                .map_err(std::io::Error::other)?
                .with_news(news_rt.clone())
                .with_store(db.clone()),
            ));
            app.manage(db);
            app.manage(root);
            app.manage(Runs::default());
            app.manage(model::Connections::default());
            app.manage(local_mcp::LocalMcpManager::default());
            app.manage(news_rt);
            #[cfg(feature = "native-test")]
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let seconds = if std::env::var("VITE_LIVE_THEME").as_deref() == Ok("1") {
                        900
                    } else {
                        360
                    };
                    tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;
                    eprintln!("TEST FAIL native window timed out");
                    handle.exit(1);
                });
                tauri::WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
                    .on_document_title_changed(|window, title| {
                        if title.starts_with("TEST ") {
                            println!("{}", title);
                            // Only the isolated test window can request the two layout sizes.
                            let size = match title.as_str() {
                                "TEST window compact" => Some((800.0, 490.0)),
                                "TEST window desktop" => Some((1320.0, 800.0)),
                                _ => None,
                            };
                            if let Some((w, h)) = size {
                                window
                                    .set_size(tauri::LogicalSize::new(w, h))
                                    .expect("test window size");
                            }
                            if title.starts_with("TEST PASS") || title.starts_with("TEST FAIL") {
                                window.app_handle().exit(if title.starts_with("TEST PASS") {
                                    0
                                } else {
                                    1
                                });
                            }
                        }
                    })
                    .build()?;
            }
            Ok(())
        })
        .invoke_handler(include!(concat!(env!("OUT_DIR"), "/handler.rs")))
        .run(context)
        .expect("Traday");
}

#[test]
fn every_registered_command_is_allowed_in_build_manifest_and_capability() {
    use std::collections::BTreeSet;
    let capability: Value =
        serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
    let permissions: BTreeSet<_> = capability["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str()?.strip_prefix("allow-"))
        .map(|name| name.replace('-', "_"))
        .collect();
    let registered: BTreeSet<_> = include_str!(concat!(env!("OUT_DIR"), "/commands.txt"))
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(registered, permissions);
}
