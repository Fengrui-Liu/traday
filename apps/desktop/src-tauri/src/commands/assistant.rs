use super::*;

async fn wait_for_stopping_chat(runs: &Runs, chat_id: Option<uuid::Uuid>) {
    if chat_id.is_none() {
        return;
    }
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        let stopping = runs
            .active
            .lock()
            .unwrap()
            .values()
            .any(|turn| turn.chat == chat_id && *turn.stop.borrow());
        if !stopping {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn provider_chats(
    db: State<'_, store::Store>,
    dir: State<'_, PathBuf>,
    sources: State<'_, Arc<sources::Sources>>,
    runs: State<'_, Runs>,
    provider: model::Provider,
    scope: model::Scope,
    action: String,
    id: Option<uuid::Uuid>,
    title: Option<String>,
) -> Result<Value> {
    use model::Provider;
    let key = scope.key(&sources)?;
    if matches!(action.as_str(), "read" | "rename") {
        wait_for_stopping_chat(&runs, id).await;
    }
    let result = match (provider, action.as_str(), id, title) {
        (Provider::Codex, "create", None, None) => json!(codex::create(&db, &key)?),
        (Provider::Codex, "list", None, None) => codex::list(&db, &key).await?,
        (Provider::Codex, "read", Some(id), None) => codex::read(&db, &key, id, None).await?,
        (Provider::Codex, "rename", Some(id), Some(title)) => {
            codex::read(&db, &key, id, Some(title)).await?
        }
        (Provider::Codex, "forget", Some(id), None) => {
            codex::forget(&db, &key, id)?;
            Value::Null
        }
        (Provider::Claude | Provider::Antigravity, "create", None, None) => {
            json!(model::cli::create(provider.as_str(), &db, &key)?)
        }
        (Provider::Claude, "rename", Some(id), Some(title)) => {
            model::cli::rename(provider.as_str(), &db, &key, id, title)?;
            Value::Null
        }
        (Provider::Antigravity, "rename", Some(id), Some(title)) => {
            antigravity::rename(&db, &dir, &key, id, title).await?;
            Value::Null
        }
        (Provider::Claude | Provider::Antigravity, "forget", Some(id), None) => {
            model::cli::forget(provider.as_str(), &db, &key, id)?;
            Value::Null
        }
        (Provider::Claude, "list", None, None) => claude::list(&db, &dir, &key).await?,
        (Provider::Claude, "read", Some(id), None) => claude::read(&db, &dir, &key, id).await?,
        (Provider::Antigravity, "list", None, None) => antigravity::list(&db, &dir, &key).await?,
        (Provider::Antigravity, "read", Some(id), None) => {
            antigravity::read(&db, &dir, &key, id).await?
        }
        _ => return Err("error.invalidChatAction".into()),
    };
    scope.key(&sources)?;
    Ok(result)
}
#[tauri::command]
pub(crate) async fn assistant_capabilities(
    dir: State<'_, PathBuf>,
    provider: model::Provider,
) -> Result<Value> {
    use model::Provider;
    match provider {
        Provider::Antigravity => Ok(json!(antigravity::capabilities(&dir).await?)),
        Provider::Codex | Provider::Http => Ok(json!({
            "supportsImages": true,
            "slashCommands": []
        })),
        Provider::Claude => Ok(json!({
            "supportsImages": false,
            "slashCommands": []
        })),
    }
}

#[tauri::command]
pub(crate) fn cancel_turn(runs: State<Runs>, run_id: String) {
    if let Some(turn) = runs.active.lock().unwrap().get(&run_id) {
        let _ = turn.stop.send(true);
        turn.approvals.cancel_all();
    }
}

#[tauri::command]
pub(crate) fn resolve_approval(
    runs: State<Runs>,
    run_id: String,
    approval_id: String,
    decision: model::approvals::ApprovalChoice,
) -> Result<bool> {
    let hub = runs
        .active
        .lock()
        .unwrap()
        .get(&run_id)
        .map(|turn| turn.approvals.clone());
    Ok(hub.is_some_and(|h| h.resolve(&approval_id, decision)))
}
#[tauri::command]
pub(crate) async fn start_turn(
    app: tauri::AppHandle,
    runs: State<'_, Runs>,
    sources: State<'_, Arc<sources::Sources>>,
    http_id: Option<String>,
    chat_id: Option<uuid::Uuid>,
    mut request: model::Request,
    events: Channel<Value>,
) -> Result<String> {
    wait_for_stopping_chat(&runs, chat_id).await;
    let dir = app.state::<PathBuf>();
    let db = app.state::<store::Store>();
    // Embed OpenUI guide & load authoritative workspace from Store to avoid multi-MB IPC copies.
    if request.guide.is_empty() {
        request.guide = openui::GUIDE.to_owned();
    }
    if request.workspace.is_null() {
        let mut workspace = db.load()?["document"].take();
        if workspace.is_null() {
            workspace = json!({"version": 5, "boards": []});
        }
        if let Some(draft) = request.draft_board.take() {
            if let Some(boards) = workspace["boards"].as_array_mut() {
                if let Some(id) = draft["id"].as_str() {
                    if let Some(existing) = boards.iter_mut().find(|b| b["id"].as_str() == Some(id))
                    {
                        *existing = draft;
                    } else {
                        boards.push(draft);
                    }
                }
            }
        }
        request.workspace = workspace;
    }
    if request.provider == model::Provider::Http {
        let connections = app.state::<model::Connections>();
        request.endpoint = Some(connections.select(&dir, http_id.as_deref())?);
    }
    request.research.prepare(&db)?;
    request.research_protocol = Some(db.research_protocol_stored()?);
    request
        .journal
        .prepare_with_warehouse(&db, &sources.warehouse)?;
    let news_rt = app.state::<news::NewsRuntime>();
    request.news.prepare(&db, &news_rt)?;
    enum OwnedChat {
        Codex(codex::Chat),
        Cli(model::cli::CliChat),
    }
    let chat = match (request.provider, chat_id) {
        (model::Provider::Codex, Some(id)) => Some(OwnedChat::Codex(codex::Chat::open(
            &db, &dir, &sources, &request, id,
        )?)),
        (provider @ (model::Provider::Claude | model::Provider::Antigravity), Some(id)) => {
            Some(OwnedChat::Cli(model::cli::CliChat::open(
                provider, &db, &dir, &sources, &request, id,
            )?))
        }
        (model::Provider::Http, None) => None,
        _ => return Err("error.reopenChat".into()),
    };
    let id = request.run_id.clone();
    let sources = sources.inner().clone();
    let public_data = sources.access(request.epoch)?;
    let approvals = Arc::new(model::approvals::ApprovalHub::new(
        id.clone(),
        public_data,
        request.trust_client_permissions,
        runs.session_allowed.clone(),
    ));
    let active = runs.active.clone();
    let (tx, mut stop) = watch::channel(false);
    {
        let mut guard = active.lock().unwrap();
        if guard.contains_key(&id) || guard.len() >= 4 {
            return Err("error.taskRunning".into());
        }
        if chat_id.is_some() && guard.values().any(|turn| turn.chat == chat_id) {
            return Err("error.chatBusy".into());
        }
        guard.insert(
            id.clone(),
            RunningTurn {
                chat: chat_id,
                stop: tx,
                approvals: approvals.clone(),
            },
        );
    }
    tauri::async_runtime::spawn(async move {
        let run = &request.run_id;
        let send = |event: Value| events.send(event).is_ok();
        let session = chat.as_ref().map(|c| match c {
            OwnedChat::Codex(c) => ChatSession::Codex(c),
            OwnedChat::Cli(c) => ChatSession::Cli(c),
        });
        let result = model::reply(&request, session, &sources, &approvals, &mut stop, |v| {
            send(v);
        })
        .await;
        if !*stop.borrow() {
            match result {
                Ok(mut v) => {
                    let body = v["text"].take();
                    if body.as_str().is_some_and(|s| !s.is_empty()) {
                        send(
                            json!({"type":"TEXT_MESSAGE_START","messageId":run,"role":"assistant"}),
                        );
                        send(json!({"type":"TEXT_MESSAGE_CONTENT","messageId":run,"delta":body}));
                    }
                    if !*stop.borrow() {
                        send(json!({"type":"TEXT_MESSAGE_END","messageId":run}));
                        if v["action"] != "answer" {
                            emit_tool_card(
                                &send,
                                &format!("{run}-preview"),
                                "render_component",
                                &format!("{run}-result"),
                                &v,
                            );
                        }
                        for (field, suffix, tool_name) in [
                            ("method", "method", "render_method"),
                            ("journal", "journal", "render_journal_entry"),
                            ("journalDay", "journal-day", "render_journal_day"),
                            ("portfolioPlan", "portfolio-plan", "render_portfolio_plan"),
                        ] {
                            if !v[field].is_null() {
                                let tool = format!("{run}-{suffix}");
                                emit_tool_card(
                                    &send,
                                    &tool,
                                    tool_name,
                                    &format!("{tool}-result"),
                                    &v[field],
                                );
                            }
                        }
                        if let Some(receipts) = v["financials"].as_array() {
                            for (idx, receipt) in receipts.iter().enumerate() {
                                let tool = format!("{run}-financials-{idx}");
                                emit_tool_card(
                                    &send,
                                    &tool,
                                    "render_financials_receipt",
                                    &format!("{tool}-result"),
                                    receipt,
                                );
                            }
                        }
                        if let Some(receipts) = v["portfolio"].as_array() {
                            for (idx, receipt) in receipts.iter().enumerate() {
                                let tool = format!("{run}-portfolio-{idx}");
                                emit_tool_card(
                                    &send,
                                    &tool,
                                    "render_portfolio_receipt",
                                    &format!("{tool}-result"),
                                    receipt,
                                );
                            }
                        }
                        send(json!({"type":"RUN_FINISHED","runId":run}));
                    }
                }
                Err(message) => {
                    send(json!({"type":"RUN_ERROR","message":message}));
                }
            }
        }
        active.lock().unwrap().remove(run);
    });
    Ok(id)
}

fn emit_tool_card(
    send: &impl Fn(Value) -> bool,
    tool_id: &str,
    tool_name: &str,
    message_id: &str,
    payload: &Value,
) {
    send(json!({"type":"TOOL_CALL_START","toolCallId":tool_id,"toolCallName":tool_name}));
    send(json!({"type":"TOOL_CALL_ARGS","toolCallId":tool_id,"delta":"{}"}));
    send(json!({"type":"TOOL_CALL_END","toolCallId":tool_id}));
    send(
        json!({"type":"TOOL_CALL_RESULT","messageId":message_id,"toolCallId":tool_id,"content":payload.to_string()}),
    );
}
