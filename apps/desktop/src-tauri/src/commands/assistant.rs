use super::*;

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn provider_chats(
    db: State<'_, store::Store>,
    dir: State<'_, PathBuf>,
    sources: State<'_, Arc<sources::Sources>>,
    provider: String,
    scope: codex::Scope,
    action: String,
    id: Option<uuid::Uuid>,
    title: Option<String>,
) -> Result<Value> {
    let key = scope.key(&sources)?;
    let result = match (provider.as_str(), action.as_str(), id, title) {
        ("codex", "create", None, None) => json!(codex::create(&db, &key)?),
        ("codex", "list", None, None) => codex::list(&db, &key).await?,
        ("codex", "read", Some(id), None) => codex::read(&db, &key, id, None).await?,
        ("codex", "rename", Some(id), Some(title)) => {
            codex::read(&db, &key, id, Some(title)).await?
        }
        ("codex", "forget", Some(id), None) => {
            codex::forget(&db, &key, id)?;
            Value::Null
        }
        ("claude" | "antigravity", "create", None, None) => {
            json!(model::cli::create(&provider, &db, &key)?)
        }
        ("claude" | "antigravity", "rename", Some(id), Some(title)) => {
            model::cli::rename(&provider, &db, &key, id, title)?;
            Value::Null
        }
        ("claude" | "antigravity", "forget", Some(id), None) => {
            model::cli::forget(&provider, &db, &key, id)?;
            Value::Null
        }
        ("claude", "list", None, None) => claude::list(&db, &dir, &key).await?,
        ("claude", "read", Some(id), None) => claude::read(&db, &dir, &key, id).await?,
        ("antigravity", "list", None, None) => antigravity::list(&db, &dir, &key).await?,
        ("antigravity", "read", Some(id), None) => antigravity::read(&db, &dir, &key, id).await?,
        _ => return Err("对话操作无效".into()),
    };
    scope.key(&sources)?;
    Ok(result)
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
pub(crate) fn start_turn(
    app: tauri::AppHandle,
    runs: State<Runs>,
    sources: State<Arc<sources::Sources>>,
    http_id: Option<String>,
    chat_id: Option<uuid::Uuid>,
    mut request: model::Request,
    events: Channel<Value>,
) -> Result<String> {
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
    if request.provider == "http" {
        let connections = app.state::<model::Connections>();
        request.endpoint = Some(connections.select(&dir, http_id.as_deref())?);
    }
    request.research.prepare(&db)?;
    request.journal.prepare(&db)?;
    let news_rt = app.state::<news::NewsRuntime>();
    request.news.prepare(&db, &news_rt)?;
    enum OwnedChat {
        Codex(codex::Chat),
        Cli(model::cli::CliChat),
    }
    let chat = match (request.provider.as_str(), chat_id) {
        ("codex", Some(id)) => Some(OwnedChat::Codex(codex::Chat::open(
            &db, &dir, &sources, &request, id,
        )?)),
        ("claude", Some(id)) => Some(OwnedChat::Cli(model::cli::CliChat::open(
            "claude", &db, &dir, &sources, &request, id,
        )?)),
        ("antigravity", Some(id)) => Some(OwnedChat::Cli(model::cli::CliChat::open(
            "antigravity",
            &db,
            &dir,
            &sources,
            &request,
            id,
        )?)),
        ("http", None) => None,
        _ => return Err("请重新打开当前对话".into()),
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
            return Err("已有任务正在运行".into());
        }
        if chat_id.is_some() && guard.values().any(|turn| turn.chat == chat_id) {
            return Err("这条对话正在生成回复".into());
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
                    send(json!({"type":"TEXT_MESSAGE_START","messageId":run,"role":"assistant"}));
                    let body = v["text"].take();
                    send(json!({"type":"TEXT_MESSAGE_CONTENT","messageId":run,"delta":body}));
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
