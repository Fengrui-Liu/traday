//! Only the local link is stored in traday. Codex owns the transcript and titles.
use super::{
    chat_links::{
        bind_remote, create_for, forget_for, links_for, lookup_remote, rename_for, Scope,
    },
    cli::{self, StderrTail, TURN_IDLE},
    *,
};
use crate::store::Store;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout},
    time::{sleep_until, Instant},
};
use uuid::Uuid;

const DISPLAY_NAME: &str = "Codex";
const LOGIN_CMD: &str = "codex login";

fn unavailable_error() -> String {
    cli::cli_unavailable_err(DISPLAY_NAME)
}

fn busy_error() -> String {
    cli::i18n_err("error.cliBusy", json!({"cli": DISPLAY_NAME}))
}

pub fn executable() -> Option<PathBuf> {
    cli::find_executable(
        "codex",
        &[
            "/Applications/Codex.app/Contents/Resources/codex".into(),
            "/Applications/ChatGPT.app/Contents/Resources/codex".into(),
        ],
    )
}

fn codex_command(exe: &Path, cwd: &Path) -> Command {
    let mut command = Command::new(exe);
    // stdio is the native app-server transport. Inherit the user's Codex settings
    // while ensuring Finder-launched bundles keep standard CLI PATH and loopback NO_PROXY.
    cli::apply_cli_env(&mut command, cwd, &[".npm-global/bin", ".bun/bin"]);
    command
        .arg("app-server")
        .env_remove("CODEX_INTERNAL_ORIGINATOR_OVERRIDE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

#[derive(Clone, Copy)]
enum CodexSession {
    Native,
    Isolated,
}

impl CodexSession {
    fn for_chat(public_data: bool) -> Self {
        if public_data {
            Self::Native
        } else {
            Self::Isolated
        }
    }

    fn params(self, system: &str, tools: Value, chat: Option<&Chat>) -> Value {
        let mut params = json!({"developerInstructions":system});
        if let Some(chat) = chat {
            params["cwd"] = json!(chat.cwd);
        }
        if let Some(thread) = chat.and_then(|c| c.thread.as_deref()) {
            params["threadId"] = json!(thread);
            params["excludeTurns"] = json!(true);
        } else {
            params["ephemeral"] = json!(chat.is_none());
            params["dynamicTools"] = tools;
        }
        // Only a user opt-out or the separate, untrusted schema designer needs isolation.
        if matches!(self, Self::Isolated) {
            params["sandbox"] = json!("read-only");
            params["approvalPolicy"] = json!("never");
            params["config"] = json!({
                "web_search": "disabled", "mcp_servers": {},
                "features": {"apps": false, "shell_tool": false, "multi_agent": false, "plugins": false, "hooks": false}
            });
        }
        params
    }
}

// Used in isolated / structured turns where no external client action is permitted.
fn unavailable_request(request: &Value) -> Value {
    let id = &request["id"];
    let result = match request["method"].as_str() {
        Some("item/commandExecution/requestApproval" | "item/fileChange/requestApproval") => {
            json!({"decision":"decline"})
        }
        Some("item/permissions/requestApproval") => json!({"permissions":{},"scope":"turn"}),
        Some("mcpServer/elicitation/request") => json!({"action":"decline"}),
        _ => return json!({"id":id,"error":{"code":-32601,"message":"Unsupported client request"}}),
    };
    json!({"id":id,"result":result})
}

fn is_codex_approval_for_turn(request: &Value, thread: &str, turn: &str) -> bool {
    let supported = matches!(
        request["method"].as_str(),
        Some(
            "item/commandExecution/requestApproval"
                | "item/fileChange/requestApproval"
                | "item/permissions/requestApproval"
                | "mcpServer/elicitation/request"
        )
    );
    if !supported || thread.is_empty() || turn.is_empty() {
        return false;
    }
    let p = &request["params"];
    let thread_ok = p
        .get("threadId")
        .filter(|v| !v.is_null())
        .is_none_or(|v| v == thread);
    let turn_ok = p
        .get("turnId")
        .filter(|v| !v.is_null())
        .is_none_or(|v| v == turn);
    thread_ok && turn_ok
}

fn codex_command_summary(params: &Value) -> Option<String> {
    if let Some(s) = params["command"].as_str() {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    if let Some(arr) = params["command"].as_array() {
        let joined = arr
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        if !joined.trim().is_empty() {
            return Some(joined);
        }
    }
    params["parsedCmd"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn codex_approval_draft(request: &Value) -> Option<approvals::ApprovalDraft> {
    let p = &request["params"];
    match request["method"].as_str()? {
        "item/commandExecution/requestApproval" => {
            let cmd = codex_command_summary(p);
            let reason = approvals::trimmed_str(p, &["reason"]);
            let cwd = approvals::trimmed_str(p, &["cwd"]);
            let detail = match (reason, cwd) {
                (Some(r), Some(c)) => Some(format!("{r} ({c})")),
                (Some(r), None) => Some(r.to_owned()),
                (None, Some(c)) => Some(c.to_owned()),
                (None, None) => None,
            };
            Some(approvals::ApprovalDraft::command(
                "codex",
                Some("commandExecution".into()),
                cmd,
                None,
                detail,
                p,
            ))
        }
        "item/fileChange/requestApproval" => {
            let root = approvals::trimmed_str(p, &["grantRoot", "path"]).map(str::to_owned);
            let reason = approvals::trimmed_str(p, &["reason"]).map(str::to_owned);
            let tag = root.as_deref().unwrap_or("workspace").to_owned();
            Some(approvals::ApprovalDraft::file(
                "codex",
                Some("fileChange".into()),
                root,
                "artifact.approval.fallback.file".into(),
                reason,
                tag,
                p,
            ))
        }
        "item/permissions/requestApproval" => {
            let reason = approvals::trimmed_str(p, &["reason"]).map(str::to_owned);
            let perms = p.get("permissions").unwrap_or(&Value::Null);
            let perm_key = perms.to_string();
            Some(approvals::ApprovalDraft {
                provider: "codex",
                kind: "permission",
                server_name: None,
                tool_name: Some("permissions".into()),
                title: reason.unwrap_or_else(|| "artifact.approval.fallback.permissions".into()),
                detail: None,
                arguments: approvals::format_arguments(if perms.is_null() { p } else { perms }),
                url: None,
                allow_session: true,
                can_auto_trust: true,
                session_key: Some(format!("perm:{perm_key}")),
            })
        }
        "mcpServer/elicitation/request" => {
            let server_name = approvals::trimmed_str(p, &["serverName"]).map(str::to_owned);
            let url = approvals::trimmed_str(p, &["url"]).map(str::to_owned);
            let mode = p["mode"]
                .as_str()
                .unwrap_or(if url.is_some() { "url" } else { "form" });
            let message = approvals::trimmed_str(p, &["message"]).map(str::to_owned);
            let schema = &p["requestedSchema"];
            let can_auto_trust = mode != "url"
                && url.is_none()
                && !approvals::elicitation_has_non_bool_required(schema);
            Some(approvals::ApprovalDraft {
                provider: "codex",
                kind: "elicitation",
                server_name: server_name.clone(),
                tool_name: None,
                title: server_name.unwrap_or_else(|| "artifact.approval.fallback.mcp".into()),
                detail: message,
                arguments: approvals::format_arguments(schema),
                url,
                allow_session: false,
                can_auto_trust,
                session_key: None,
            })
        }
        _ => None,
    }
}

fn codex_approval_response(request: &Value, choice: approvals::ApprovalChoice) -> Value {
    let id = &request["id"];
    let p = &request["params"];
    let result = match request["method"].as_str() {
        Some("item/commandExecution/requestApproval" | "item/fileChange/requestApproval") => {
            let decision = match choice {
                approvals::ApprovalChoice::AllowOnce => "accept",
                approvals::ApprovalChoice::AllowSession => "acceptForSession",
                approvals::ApprovalChoice::Deny => "decline",
            };
            json!({"decision": decision})
        }
        Some("item/permissions/requestApproval") => match choice {
            approvals::ApprovalChoice::AllowOnce => {
                let granted = p
                    .get("permissions")
                    .filter(|v| v.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                json!({"permissions": granted, "scope": "turn"})
            }
            approvals::ApprovalChoice::AllowSession => {
                let granted = p
                    .get("permissions")
                    .filter(|v| v.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                json!({"permissions": granted, "scope": "session"})
            }
            approvals::ApprovalChoice::Deny => json!({"permissions": {}, "scope": "turn"}),
        },
        Some("mcpServer/elicitation/request") => {
            if !choice.is_allowed() {
                json!({"action": "decline"})
            } else {
                let mode =
                    p["mode"]
                        .as_str()
                        .unwrap_or(if p["url"].is_string() { "url" } else { "form" });
                if mode == "url" {
                    json!({"action": "accept"})
                } else {
                    let content = approvals::elicitation_default_content(&p["requestedSchema"]);
                    json!({"action": "accept", "content": content})
                }
            }
        }
        _ => return unavailable_request(request),
    };
    json!({"id": id, "result": result})
}

// A search-heavy native turn can run for several minutes. Only this turn's
// progress can renew its idle timeout, never an unrelated server notification.
fn codex_progress(event: &Value, thread: &str, turn: &str) -> bool {
    let p = &event["params"];
    !thread.is_empty()
        && !turn.is_empty()
        && p["threadId"] == thread
        && p["turnId"] == turn
        && event["method"]
            .as_str()
            .is_some_and(|m| m.starts_with("item/") || m == "thread/tokenUsage/updated")
}

fn codex_turn_error(turn: &Value) -> String {
    let status = turn["status"].as_str().unwrap_or("unknown");
    let detail = turn["error"]["message"]
        .as_str()
        .or_else(|| turn["error"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match detail {
        Some(msg) => cli::i18n_err(
            "error.cliTurnFailedDetail",
            json!({"cli": DISPLAY_NAME, "status": status, "detail": msg}),
        ),
        None => cli::i18n_err(
            "error.cliTurnFailed",
            json!({"cli": DISPLAY_NAME, "status": status}),
        ),
    }
}

pub struct Chat {
    db: Store,
    scope: String,
    id: String,
    pub thread: Option<String>,
    pub cwd: PathBuf,
}
impl Chat {
    pub fn open(
        db: &Store,
        root: &Path,
        sources: &Sources,
        req: &Request,
        id: Uuid,
    ) -> Result<Self> {
        let scope = Scope::new(req.epoch, req.date.clone(), req.research.enabled()).key(sources)?;
        let id = id.to_string();
        let thread = lookup_remote(db, "codex", &scope, &id)?;
        let cwd = root.join("Codex").join(&id);
        for dir in [cwd.parent().unwrap(), &cwd] {
            if dir.is_symlink() {
                return Err(cli::i18n_err(
                    "error.cliChatDirInvalid",
                    json!({"folder": "Codex"}),
                ));
            }
            if !dir.is_dir() {
                std::fs::create_dir(dir).map_err(|_| {
                    cli::i18n_err("error.cliChatDirCreateFailed", json!({"folder": "Codex"}))
                })?;
            }
        }
        Ok(Self {
            db: db.clone(),
            scope,
            id,
            thread,
            cwd,
        })
    }

    pub fn bind(&self, thread: &str) -> Result<()> {
        Uuid::parse_str(thread).map_err(|_| "error.cliInvalidSessionId")?;
        bind_remote(&self.db, "codex", &self.scope, &self.id, thread, None)
    }
}

pub fn create(db: &Store, key: &str) -> Result<Uuid> {
    create_for(db, "codex", key)
}

fn links(db: &Store, key: &str, id: Option<Uuid>) -> Result<HashMap<String, String>> {
    Ok(links_for(db, "codex", key, id)?
        .into_iter()
        .map(|(remote, (chat, _))| (remote, chat))
        .collect())
}

pub fn forget(db: &Store, key: &str, id: Uuid) -> Result<()> {
    forget_for(db, "codex", key, id)
}

pub struct Rpc {
    child: Child,
    _dir: tempfile::TempDir,
    pub stdin: ChildStdin,
    pub lines: Lines<BufReader<ChildStdout>>,
    stderr_tail: StderrTail,
    serial: u64,
}

async fn write_rpc<W: tokio::io::AsyncWrite + Unpin>(writer: &mut W, msg: Value) -> Result<()> {
    tokio::time::timeout(TURN_IDLE, writer.write_all(format!("{msg}\n").as_bytes()))
        .await
        .map_err(|_| cli::i18n_err("error.cliWriteTimeout", json!({"cli": DISPLAY_NAME})))?
        .map_err(|_| cli::i18n_err("error.cliChannelClosed", json!({"cli": DISPLAY_NAME})))
}

async fn exchange_rpc<W, R>(
    writer: &mut W,
    lines: &mut Lines<BufReader<R>>,
    id: u64,
    method: &str,
    params: Value,
    timeout: Duration,
    stderr_tail: &StderrTail,
) -> Result<Value>
where
    W: tokio::io::AsyncWrite + Unpin,
    R: tokio::io::AsyncRead + Unpin,
{
    let exchange = async {
        write_rpc(writer, json!({"method":method,"id":id,"params":params})).await?;
        while let Some(line) = lines
            .next_line()
            .await
            .map_err(|_| cli::i18n_err("error.cliStdoutFailed", json!({"cli": DISPLAY_NAME})))?
        {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if v.get("method").is_some() {
                if v.get("id").is_some() {
                    write_rpc(writer, unavailable_request(&v)).await?;
                }
                continue;
            }
            if v["id"] != id {
                continue;
            }
            if !v["error"].is_null() {
                if v["error"]["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("active writer"))
                {
                    return Err(busy_error());
                }
                return Err(cli::i18n_err(
                    "error.cliRpcFailed",
                    json!({
                        "cli": DISPLAY_NAME,
                        "method": method,
                        "detail": format!("code {}", v["error"]["code"])
                    }),
                ));
            }
            return Ok(v["result"].clone());
        }
        Err(cli::cli_exited_err(DISPLAY_NAME, stderr_tail))
    };
    match tokio::time::timeout(timeout, exchange).await {
        Ok(result) => result,
        Err(_) => Err(cli::cli_rpc_timeout_err(DISPLAY_NAME, method, stderr_tail)),
    }
}

impl Rpc {
    pub async fn open() -> Result<Self> {
        let exe =
            executable().ok_or_else(|| cli::cli_not_installed_err(DISPLAY_NAME, LOGIN_CMD))?;
        let dir = tempfile::tempdir().map_err(|_| "error.cliTempDirFailed")?;
        let mut child = codex_command(&exe, dir.path())
            .spawn()
            .map_err(|_| cli::i18n_err("error.cliStartFailed", json!({"cli": DISPLAY_NAME})))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| cli::i18n_err("error.cliStdinFailed", json!({"cli": DISPLAY_NAME})))?;
        let lines =
            BufReader::new(child.stdout.take().ok_or_else(|| {
                cli::i18n_err("error.cliStdoutFailed", json!({"cli": DISPLAY_NAME}))
            })?)
            .lines();
        let stderr_tail = StderrTail::spawn(child.stderr.take());
        let mut rpc = Self {
            child,
            _dir: dir,
            stdin,
            lines,
            stderr_tail,
            serial: 0,
        };
        if let Err(err) = rpc
            .request(
                "initialize",
                json!({"capabilities":{"experimentalApi":true},"clientInfo":{"name":"traday","version":"0.1.0"}}),
            )
            .await
        {
            rpc.finish().await;
            return Err(err);
        }
        if let Err(err) =
            write_rpc(&mut rpc.stdin, json!({"method":"initialized","params":{}})).await
        {
            rpc.finish().await;
            return Err(err);
        }
        Ok(rpc)
    }

    async fn interrupt(&mut self, thread: &str, turn: &str) {
        if !turn.is_empty() {
            let _ = write_rpc(
                &mut self.stdin,
                json!({"method":"turn/interrupt","id":99,"params":{"threadId":thread,"turnId":turn}}),
            )
            .await;
            let _ = tokio::time::timeout(Duration::from_millis(500), self.lines.next_line()).await;
        }
    }

    pub async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.serial += 1;
        exchange_rpc(
            &mut self.stdin,
            &mut self.lines,
            self.serial,
            method,
            params,
            cli::rpc_timeout(method),
            &self.stderr_tail,
        )
        .await
    }

    pub async fn finish(self) {
        // stdin EOF lets Codex flush the rollout and relinquish the writer before the other client resumes.
        cli::finish_child(self.stdin, self.child).await;
    }

    async fn visible(&mut self, ids: &[&str]) -> Result<Vec<Value>> {
        let mut found = vec![];
        for chunk in ids.chunks(100) {
            let mut cursor = Value::Null;
            loop {
                let page = self
                    .request(
                        "thread/list",
                        json!({
                            "includedThreadIds":chunk,"currentAccountOnly":true,"modelProviders":[],
                            "limit":100,"sortKey":"updated_at","cursor":cursor
                        }),
                    )
                    .await?;
                for t in page["data"].as_array().ok_or_else(unavailable_error)? {
                    if t["id"].as_str().is_some_and(|s| chunk.contains(&s)) {
                        found.push(t.clone())
                    }
                }
                if page["nextCursor"].is_null() {
                    break;
                }
                if cursor == page["nextCursor"] {
                    return Err(cli::i18n_err(
                        "error.cliPaginationStalled",
                        json!({"cli": DISPLAY_NAME}),
                    ));
                }
                cursor = page["nextCursor"].clone();
            }
        }
        Ok(found)
    }
    pub async fn check(&mut self, id: &str) -> Result<()> {
        let found = self.visible(&[id]).await?;
        let item = found.first().ok_or_else(unavailable_error)?;
        if item["status"]["type"] == "active" {
            return Err(busy_error());
        }
        Ok(())
    }
    async fn history(&mut self, id: &str) -> Result<Value> {
        let mut messages = Vec::new();
        let mut cursor = Value::Null;
        loop {
            let page=self.request("thread/turns/list",json!({"threadId":id,"itemsView":"full","sortDirection":"asc","limit":32,"cursor":cursor})).await?;
            for turn in page["data"].as_array().ok_or_else(unavailable_error)? {
                append_messages(turn, &mut messages);
            }
            if page["nextCursor"].is_null() {
                break;
            }
            if cursor == page["nextCursor"] {
                return Err(cli::i18n_err(
                    "error.cliPaginationStalled",
                    json!({"cli": DISPLAY_NAME}),
                ));
            }
            cursor = page["nextCursor"].clone();
        }
        Ok(json!(messages))
    }
}

// Never promote tool outputs, unconfirmed actions, or markup from the other client into executable cards.
fn append_messages(turn: &Value, dest: &mut Vec<Value>) {
    for item in turn["items"].as_array().into_iter().flatten() {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        let (role, text) = match item["type"].as_str() {
            Some("userMessage") => (
                "user",
                item["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["type"] == "text")
                    .filter_map(|c| c["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            Some("agentMessage")
                if item["phase"] != "commentary" && turn["status"] == "completed" =>
            {
                (
                    "assistant",
                    item["text"].as_str().unwrap_or_default().to_owned(),
                )
            }
            _ => continue,
        };
        if !text.is_empty() {
            dest.push(json!({"role":role,"id":id,"content":text,"turnId":turn["id"],"clientId":item["clientId"]}));
        }
    }
}

pub async fn list(db: &Store, key: &str) -> Result<Value> {
    let map = links(db, key, None)?;
    if map.is_empty() {
        return Ok(json!([]));
    }
    let mut rpc = Rpc::open().await?;
    let ids = map.keys().map(String::as_str).collect::<Vec<_>>();
    let visible = rpc.visible(&ids).await;
    rpc.finish().await;
    let mut result = vec![];
    for t in visible? {
        let Some(id) = t["id"].as_str().and_then(|s| map.get(s)) else {
            continue;
        };
        let title = t["name"]
            .as_str()
            .or_else(|| t["preview"].as_str())
            .unwrap_or("");
        // Existing threads keep their original name in Codex.
        let title = title
            .strip_prefix("Traday · ")
            .or_else(|| title.strip_prefix("traday · "))
            .unwrap_or(title);
        result.push(
            json!({"id":id,"title":title,"createdAt":1000*t["updatedAt"].as_i64().unwrap_or(0)}),
        );
    }
    result.sort_by_key(|t| std::cmp::Reverse(t["createdAt"].as_i64()));
    Ok(json!(result))
}

pub async fn read(db: &Store, key: &str, id: Uuid, title: Option<String>) -> Result<Value> {
    let unavailable = unavailable_error();
    let Some(thread) = cli::resolve_remote_for_read(db, "codex", key, id, &unavailable)? else {
        if let Some(title) = title {
            rename_for(db, "codex", key, id, &title)?;
            return Ok(Value::Null);
        }
        return Ok(json!([]));
    };
    let mut rpc = Rpc::open().await?;
    let out = async {
        rpc.check(&thread).await?;
        if let Some(title) = title {
            if title.trim().is_empty() || title.chars().count() > 120 {
                return Err("error.chatTitleLength".into());
            }
            rpc.request(
                "thread/name/set",
                json!({"threadId":thread,"name":format!("Traday · {}",title.trim())}),
            )
            .await?;
            return Ok(Value::Null);
        }
        rpc.history(&thread).await
    }
    .await;
    rpc.finish().await;
    out
}

pub(super) async fn structured_tool<T: serde::de::DeserializeOwned>(
    tool_name: &str,
    tool_desc: &str,
    system: &str,
    prompt: &str,
    schema: Value,
    stop: &mut watch::Receiver<bool>,
    invalid_msg: &str,
) -> Result<T> {
    let mut rpc = tokio::select! {
        biased;
        _ = stop.changed() => return Err("Stopped".into()),
        rpc = Rpc::open() => rpc?,
    };
    let tool_system = format!(
        "{system}\nCall the `{tool_name}` tool directly to submit the final structured result strictly matching the schema. Do not call other tools; reply briefly once accepted."
    );
    let dynamic_tools = json!([{
        "type": "function",
        "name": tool_name,
        "description": tool_desc,
        "inputSchema": schema,
        "deferLoading": false
    }]);
    let outcome: Result<T> = async {
        let open = async {
            let params = CodexSession::Isolated.params(&tool_system, dynamic_tools, None);
            let result = rpc.request("thread/start", params).await?;
            let thread = result["thread"]["id"]
                .as_str()
                .ok_or_else(|| {
                    cli::i18n_err("error.cliSessionOpenFailed", json!({"cli": DISPLAY_NAME}))
                })?
                .to_owned();
            if result["thread"]["status"]["type"] == "active" {
                return Err("error.chatBusy".into());
            }
            let turn_params =
                json!({"threadId": thread, "input": [{"type": "text", "text": prompt}]});
            let result = rpc.request("turn/start", turn_params).await?;
            let turn = result["turn"]["id"]
                .as_str()
                .ok_or_else(|| {
                    cli::i18n_err("error.cliTurnAckFailed", json!({"cli": DISPLAY_NAME}))
                })?
                .to_owned();
            Ok::<_, String>((thread, turn))
        };
        let (thread, turn) = tokio::select! {
            biased;
            _ = stop.changed() => return Err("Stopped".into()),
            result = open => result?,
        };
        let mut submitted: Option<T> = None;
        let mut body = String::new();
        let mut commentary = String::new();
        let mut deadline = Instant::now() + TURN_IDLE;
        loop {
            let line = tokio::select! {
                biased;
                _ = stop.changed() => {
                    rpc.interrupt(&thread, &turn).await;
                    return Err("Stopped".into());
                }
                _ = sleep_until(deadline) => {
                    return Err(cli::i18n_err("error.cliResponseTimeout", json!({"cli": DISPLAY_NAME})))
                }
                line = rpc.lines.next_line() => line
                    .map_err(|_| cli::i18n_err("error.cliStdoutFailed", json!({"cli": DISPLAY_NAME})))?
                    .ok_or_else(|| cli::cli_exited_err(DISPLAY_NAME, &rpc.stderr_tail))?
            };
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if codex_progress(&v, &thread, &turn) {
                deadline = Instant::now() + TURN_IDLE;
            }
            if v.get("id").is_some() && v.get("method").is_some() {
                let p = &v["params"];
                if v["method"] == "item/tool/call"
                    && p["threadId"] == thread
                    && p["turnId"] == turn
                    && p["namespace"].is_null()
                {
                    let called = p["tool"].as_str().unwrap_or_default();
                    let outcome = accept_structured_call(
                        called,
                        tool_name,
                        p["arguments"].clone(),
                        &mut submitted,
                    );
                    write_rpc(
                        &mut rpc.stdin,
                        json!({
                            "id": v["id"],
                            "result": outcome.codex(p["supportedResultFormat"] == "structuredContent")
                        }),
                    )
                    .await?;
                    deadline = Instant::now() + TURN_IDLE;
                } else {
                    write_rpc(&mut rpc.stdin, unavailable_request(&v)).await?;
                }
                continue;
            }
            let p = &v["params"];
            if p["threadId"] != thread {
                continue;
            }
            match v["method"].as_str() {
                Some("item/started")
                    if p["turnId"] == turn
                        && p["item"]["type"] == "agentMessage"
                        && p["item"]["phase"] == "commentary" =>
                {
                    commentary = p["item"]["id"].as_str().unwrap_or_default().to_owned();
                }
                Some("item/completed")
                    if p["turnId"] == turn
                        && p["item"]["type"] == "agentMessage"
                        && p["item"]["phase"] != "commentary"
                        && p["item"]["id"].as_str() != Some(commentary.as_str()) =>
                {
                    body = p["item"]["text"].as_str().unwrap_or_default().into();
                }
                Some("turn/completed") if p["turn"]["id"] == turn => {
                    if let Some(val) = submitted {
                        return Ok(val);
                    }
                    if p["turn"]["status"] != "completed" {
                        return Err(codex_turn_error(&p["turn"]));
                    }
                    return serde_json::from_str::<T>(strip_fences(&body))
                        .map_err(|_| invalid_msg.into());
                }
                _ => {}
            }
        }
    }
    .await;
    rpc.finish().await;
    outcome
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn reply(
    public_data: bool,
    system: &str,
    prompt: &str,
    tools: &mut AgentTools<'_>,
    approvals: &approvals::ApprovalHub,
    stop: &mut watch::Receiver<bool>,
    output_schema: Option<Value>,
    chat: Option<&Chat>,
) -> Result<String> {
    let session = CodexSession::for_chat(public_data);
    let mut rpc = tokio::select! {
        biased;
        _=stop.changed()=>return Err("Stopped".into()),
        rpc=Rpc::open()=>rpc?,
    };
    let outcome: Result<String> = async {
        let open = async {
            let prior = chat.and_then(|c| c.thread.as_deref());
            if let Some(id) = prior {
                rpc.check(id).await?;
            }
            let params = session.params(system, tools.codex(), chat);
            let result = rpc
                .request(
                    if prior.is_some() {
                        "thread/resume"
                    } else {
                        "thread/start"
                    },
                    params,
                )
                .await?;
            let thread = result["thread"]["id"]
                .as_str()
                .ok_or_else(|| {
                    cli::i18n_err("error.cliSessionOpenFailed", json!({"cli": DISPLAY_NAME}))
                })?
                .to_owned();
            if prior.is_some_and(|id| id != thread)
                || chat.is_some() && result["thread"]["ephemeral"] != false
            {
                return Err(cli::i18n_err(
                    "error.cliSessionMismatch",
                    json!({"cli": DISPLAY_NAME}),
                ));
            }
            if result["thread"]["status"]["type"] == "active" {
                return Err("error.chatBusy".to_string());
            }
            let mut input_items = vec![json!({"type":"text","text":prompt})];
            if output_schema.is_none() {
                for img in &tools.request.images {
                    input_items.push(json!({
                        "type": "image",
                        "url": format!("data:{};base64,{}", img.mime_type, img.data)
                    }));
                }
            }
            let mut params = json!({"threadId":thread,"input":input_items});
            if let Some(schema) = output_schema {
                params["outputSchema"] = schema;
            } else {
                let req = tools.request;
                params["clientUserMessageId"] = json!(req.run_id);
                params["additionalContext"] = json!({"traday":{"kind":"untrusted","name":"traday",
                     "value":req.context().to_string()}});
                if chat.is_some() && prior.is_none() {
                    let title = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
                    rpc.request("thread/name/set",json!({"threadId":thread,"name":format!("Traday · {}",title.chars().take(60).collect::<String>())})).await?;
                }
            }
            tools.check()?;
            let result = rpc.request("turn/start", params).await?;
            let turn = result["turn"]["id"]
                .as_str()
                .ok_or_else(|| {
                    cli::i18n_err("error.cliTurnAckFailed", json!({"cli": DISPLAY_NAME}))
                })?
                .to_owned();
            Ok::<_, String>((thread, turn))
        };
        let (thread, turn) = tokio::select! {
            biased;
            _=stop.changed()=>return Err("Stopped".into()),
            result=open=>result?,
        };
        let mut body = String::new();
        let mut streamed_any = false;
        let mut deadline = Instant::now() + TURN_IDLE;
        loop {
            let line = tokio::select! {
                biased;
                _=stop.changed()=>{
                    rpc.interrupt(&thread, &turn).await;
                    return Err("Stopped".into())
                },
                _=sleep_until(deadline)=>{
                    return Err(cli::i18n_err("error.cliNoProgress", json!({"cli": DISPLAY_NAME})))
                },
                line=rpc.lines.next_line()=>line
                    .map_err(|_| cli::i18n_err("error.cliStdoutFailed", json!({"cli": DISPLAY_NAME})))?
                    .ok_or_else(|| cli::cli_exited_err(DISPLAY_NAME, &rpc.stderr_tail))?
            };
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if codex_progress(&v, &thread, &turn) {
                deadline = Instant::now() + TURN_IDLE;
            }
            if v.get("id").is_some() && v.get("method").is_some() {
                let p = &v["params"];
                // Never service a late call from an earlier turn or another client.
                if v["method"] == "item/tool/call"
                    && !thread.is_empty()
                    && !turn.is_empty()
                    && p["threadId"] == thread
                    && p["turnId"] == turn
                    && p["namespace"].is_null()
                {
                    body.clear();
                    let outcome = tokio::select! {
                        biased;
                        _ = stop.changed()=>return Err("Stopped".into()),
                        result=tools.call(p["callId"].as_str().unwrap_or_default(),p["tool"].as_str().unwrap_or_default(),
                            p["arguments"].clone())=>result?
                    };
                    write_rpc(&mut rpc.stdin,json!({"id":v["id"],"result":outcome.codex(p["supportedResultFormat"]=="structuredContent")})).await?;
                    deadline = Instant::now() + TURN_IDLE;
                } else if matches!(session, CodexSession::Native)
                    && is_codex_approval_for_turn(&v, &thread, &turn)
                {
                    if let Some(draft) = codex_approval_draft(&v) {
                        match approvals.request(draft, tools.emit, stop).await {
                            Ok(choice) => {
                                write_rpc(&mut rpc.stdin, codex_approval_response(&v, choice))
                                    .await?;
                                deadline = Instant::now() + TURN_IDLE;
                            }
                            Err(err) => {
                                rpc.interrupt(&thread, &turn).await;
                                return Err(err);
                            }
                        }
                    } else {
                        write_rpc(&mut rpc.stdin, unavailable_request(&v)).await?;
                    }
                } else {
                    write_rpc(&mut rpc.stdin, unavailable_request(&v)).await?;
                }
                continue;
            }
            let p = &v["params"];
            if thread.is_empty() || p["threadId"] != thread || turn.is_empty() {
                continue;
            }
            match v["method"].as_str() {
                Some(method @ ("item/started" | "item/completed"))
                    if p["turnId"] == turn && p["item"]["type"] == "webSearch" =>
                {
                    if method == "item/started" {
                        body.clear();
                    }
                    if let Some(id) = p["item"]["id"].as_str() {
                        tools.web_search_progress(id, method == "item/completed");
                    }
                }
                Some(method @ ("item/started" | "item/completed"))
                    if p["turnId"] == turn && p["item"]["type"] == "mcpToolCall" =>
                {
                    if method == "item/started" {
                        body.clear();
                    }
                    if let Some(id) = p["item"]["id"].as_str() {
                        let server = p["item"]["server"].as_str().unwrap_or_default();
                        let tool = p["item"]["tool"].as_str().unwrap_or_default();
                        let label = format_external_mcp_label(server, tool);
                        let failed = p["item"]["status"].as_str() == Some("failed")
                            || !p["item"]["error"].is_null();
                        tools.external_mcp_progress(id, &label, method == "item/completed", failed);
                    }
                }
                Some(method @ ("item/started" | "item/completed"))
                    if p["turnId"] == turn
                        && matches!(
                            p["item"]["type"].as_str(),
                            Some("commandExecution" | "fileChange")
                        ) =>
                {
                    if method == "item/started" {
                        body.clear();
                    }
                    if let Some(id) = p["item"]["id"].as_str() {
                        let label = if p["item"]["type"] == "commandExecution" {
                            "shell_command"
                        } else {
                            "file_change"
                        };
                        let failed = p["item"]["status"].as_str() == Some("failed")
                            || p["item"]["exitCode"].as_i64().is_some_and(|c| c != 0);
                        tools.external_mcp_progress(id, label, method == "item/completed", failed);
                    }
                }
                Some("item/reasoning/summaryTextDelta") if p["turnId"] == turn => {
                    if let Some(delta) = p["delta"].as_str().filter(|s| !s.is_empty()) {
                        (tools.emit)(json!({"type":"reasoning_delta","delta":delta}));
                    }
                }
                Some("thread/tokenUsage/updated") => {
                    let usage = &p["tokenUsage"];
                    let used = usage["last"]["totalTokens"]
                        .as_u64()
                        .or_else(|| usage["total"]["totalTokens"].as_u64());
                    let size = usage["modelContextWindow"].as_u64();
                    if let (Some(used), Some(size)) = (used, size) {
                        if size > 0 {
                            (tools.emit)(json!({
                                "type": "usage_update",
                                "used": used,
                                "size": size
                            }));
                        }
                    }
                }
                Some("item/agentMessage/delta") if p["turnId"] == turn => {
                    if let Some(delta) = p["delta"].as_str().filter(|s| !s.is_empty()) {
                        streamed_any = true;
                        (tools.emit)(
                            json!({"type":"model_delta","item":p["itemId"],"delta":delta}),
                        );
                    }
                }
                Some("item/completed")
                    if p["turnId"] == turn
                        && p["item"]["type"] == "agentMessage"
                        && p["item"]["phase"] != "commentary" =>
                {
                    body = p["item"]["text"].as_str().unwrap_or_default().into();
                }
                Some("turn/completed") if p["turn"]["id"] == turn => {
                    let reply_text = if p["turn"]["status"] == "completed" {
                        if !body.is_empty() {
                            Some(body)
                        } else if streamed_any {
                            Some(String::new())
                        } else if tools.presentation.is_some() {
                            Some(preview_ready_reply(&tools.request.locale).into())
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let Some(reply_text) = reply_text else {
                        return Err(codex_turn_error(&p["turn"]));
                    };
                    if let Some(chat) = chat.filter(|c| c.thread.is_none()) {
                        chat.bind(&thread)?;
                    }
                    return Ok(reply_text);
                }
                _ => {}
            }
        }
    }
    .await;
    rpc.finish().await;
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;

    fn request(question: &str) -> Request {
        serde_json::from_value(json!({
            "provider":"codex","question":question,"guide":"","current":"",
            "runId":Uuid::new_v4(),"history":"","workspace":{"boards":[]},"date":"","epoch":0
        }))
        .unwrap()
    }
    fn scope(sources: &Sources) -> String {
        Scope::new(0, String::new(), false).key(sources).unwrap()
    }

    #[test]
    fn only_the_active_codex_turn_can_extend_its_idle_deadline() {
        let event = |method: &str| {
            json!({"method":method,"params":{
                "threadId":"thread","turnId":"turn","item":{"type":"webSearch"}
            }})
        };
        assert!(codex_progress(&event("item/started"), "thread", "turn"));
        assert!(codex_progress(&event("item/completed"), "thread", "turn"));
        assert!(codex_progress(
            &event("item/agentMessage/delta"),
            "thread",
            "turn"
        ));
        assert!(!codex_progress(&event("item/started"), "other", "turn"));
        assert!(!codex_progress(&event("item/started"), "thread", "other"));
        assert!(!codex_progress(&event("account/updated"), "thread", "turn"));
    }

    #[test]
    fn codex_chat_preserves_native_defaults_and_app_protocol() {
        let cwd = tempfile::tempdir().unwrap();
        let command = codex_command(Path::new("codex"), cwd.path());
        let launch = command.as_std();
        assert_eq!(launch.get_args().collect::<Vec<_>>(), ["app-server"]);
        assert_eq!(launch.get_current_dir(), Some(cwd.path()));
        assert!(launch
            .get_envs()
            .any(|(key, value)| key == "TRADAY_API_KEY" && value.is_none()));

        let tools = json!([{"name":"price_history"}]);
        let params = CodexSession::for_chat(true).params("guide", tools.clone(), None);
        assert_eq!(
            params,
            json!({
                "ephemeral":true, "developerInstructions":"guide", "dynamicTools":tools
            })
        );
    }

    #[test]
    fn opting_out_of_public_data_keeps_local_dashboard_tools_only() {
        let tools = json!([{"name":"read_dashboard"}]);
        let params = CodexSession::for_chat(false).params("guide", tools.clone(), None);
        assert_eq!(params["dynamicTools"], tools);
        assert_eq!(params["config"]["web_search"], "disabled");
        assert_eq!(params["config"]["features"]["shell_tool"], false);
        let design = CodexSession::Isolated.params("schema", json!([]), None);
        assert_eq!(design["dynamicTools"], json!([]));
        assert_eq!(design["config"], params["config"]);
    }

    #[test]
    fn native_requests_never_get_implicit_approval() {
        let ask = |method: &str| unavailable_request(&json!({"id":4, "method":method}));
        assert_eq!(
            ask("item/commandExecution/requestApproval")["result"]["decision"],
            "decline"
        );
        assert_eq!(
            ask("item/permissions/requestApproval")["result"]["permissions"],
            json!({})
        );
        assert_eq!(
            ask("mcpServer/elicitation/request")["result"]["action"],
            "decline"
        );
        assert_eq!(ask("item/tool/call")["error"]["code"], -32601);
    }

    #[test]
    fn codex_approval_helpers_map_all_methods_and_choices() {
        let cmd_req = json!({
            "id": 7,
            "method": "item/commandExecution/requestApproval",
            "params": {"threadId": "t1", "turnId": "u1", "command": ["ls", "-la"], "cwd": "/tmp"}
        });
        assert!(is_codex_approval_for_turn(&cmd_req, "t1", "u1"));
        assert!(!is_codex_approval_for_turn(&cmd_req, "other", "u1"));
        let draft = codex_approval_draft(&cmd_req).unwrap();
        assert_eq!(draft.kind, "command");
        assert_eq!(draft.title, "ls -la");
        assert!(draft.can_auto_trust);
        assert_eq!(
            codex_approval_response(&cmd_req, approvals::ApprovalChoice::AllowOnce)["result"]
                ["decision"],
            "accept"
        );
        assert_eq!(
            codex_approval_response(&cmd_req, approvals::ApprovalChoice::AllowSession)["result"]
                ["decision"],
            "acceptForSession"
        );
        assert_eq!(
            codex_approval_response(&cmd_req, approvals::ApprovalChoice::Deny)["result"]
                ["decision"],
            "decline"
        );

        let perm_req = json!({
            "id": 8,
            "method": "item/permissions/requestApproval",
            "params": {"threadId": "t1", "turnId": "u1", "permissions": {"network": {"enabled": true}}}
        });
        assert_eq!(
            codex_approval_response(&perm_req, approvals::ApprovalChoice::AllowSession)["result"],
            json!({"permissions": {"network": {"enabled": true}}, "scope": "session"})
        );
        assert_eq!(
            codex_approval_response(&perm_req, approvals::ApprovalChoice::Deny)["result"],
            json!({"permissions": {}, "scope": "turn"})
        );

        let url_elic = json!({
            "id": 9,
            "method": "mcpServer/elicitation/request",
            "params": {
                "threadId": "t1",
                "serverName": "ibkr",
                "mode": "url",
                "message": "请登录券商账号",
                "url": "https://broker.example.com/oauth"
            }
        });
        assert!(is_codex_approval_for_turn(&url_elic, "t1", "u1"));
        let elic_draft = codex_approval_draft(&url_elic).unwrap();
        assert_eq!(elic_draft.kind, "elicitation");
        assert!(!elic_draft.can_auto_trust);
        assert!(!elic_draft.allow_session);
        assert_eq!(
            codex_approval_response(&url_elic, approvals::ApprovalChoice::AllowOnce)["result"],
            json!({"action": "accept"})
        );

        let form_elic = json!({
            "id": 10,
            "method": "mcpServer/elicitation/request",
            "params": {
                "threadId": "t1",
                "serverName": "connector",
                "mode": "form",
                "message": "允许读取持仓？",
                "requestedSchema": {
                    "type": "object",
                    "required": ["confirm"],
                    "properties": {"confirm": {"type": "boolean"}}
                }
            }
        });
        let form_draft = codex_approval_draft(&form_elic).unwrap();
        assert!(form_draft.can_auto_trust);
        assert_eq!(
            codex_approval_response(&form_elic, approvals::ApprovalChoice::AllowOnce)["result"],
            json!({"action": "accept", "content": {"confirm": true}})
        );
    }

    #[test]
    fn persistent_chats_inherit_codex_settings_on_start_and_resume() {
        let root = tempfile::tempdir().unwrap();
        let db = store::open(&root.path().join("traday.sqlite")).unwrap();
        let sources = Sources::new(true);
        let id = create(&db, &scope(&sources)).unwrap();
        let req = request("test");
        let session = CodexSession::for_chat(true);
        let first = Chat::open(&db, root.path(), &sources, &req, id).unwrap();
        let params = session.params("guide", json!([]), Some(&first));
        assert_eq!(
            params,
            json!({"cwd":first.cwd,"developerInstructions":"guide","ephemeral":false,"dynamicTools":[]})
        );
        let thread = Uuid::new_v4().to_string();
        first.bind(&thread).unwrap();
        let again = Chat::open(&db, root.path(), &sources, &req, id).unwrap();
        let params = session.params("guide", json!([]), Some(&again));
        assert_eq!(
            params,
            json!({"cwd":again.cwd,"developerInstructions":"guide","threadId":thread,"excludeTurns":true})
        );
    }

    #[test]
    fn link_is_unique_durable_and_access_scoped() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("traday.sqlite");
        let db = store::open(&path).unwrap();
        let sources = Sources::new(false);
        let key = scope(&sources);
        let a = create(&db, &key).unwrap();
        let b = create(&db, &key).unwrap();
        let req = request("first");
        let first = Chat::open(&db, root.path(), &sources, &req, a).unwrap();
        let t = Uuid::new_v4().to_string();
        let params = CodexSession::for_chat(false).params("test", json!([]), Some(&first));
        assert_eq!(params["ephemeral"], false);
        assert_eq!(params["config"]["web_search"], "disabled");
        first.bind(&t).unwrap();
        assert!(first.bind(&Uuid::new_v4().to_string()).is_err());
        let second = Chat::open(&db, root.path(), &sources, &req, b).unwrap();
        assert!(second.bind(&t).is_err());
        assert_ne!(first.cwd, second.cwd);
        drop((db, first, second));
        let db = store::open(&path).unwrap();
        let again = Chat::open(&db, root.path(), &sources, &req, a).unwrap();
        assert_eq!(again.thread.as_ref(), Some(&t));
        let params = CodexSession::for_chat(false).params("next", json!([]), Some(&again));
        assert_eq!(params["threadId"], t);
        assert!(params.get("dynamicTools").is_none() && params.get("ephemeral").is_none());
        assert_eq!(links(&db, &key, None).unwrap().len(), 1);
        assert!(links(&db, &scope(&Sources::new(true)), None)
            .unwrap()
            .is_empty());
        let mut other = request("no");
        other.date = "2025-01-02".into();
        assert!(Chat::open(&db, root.path(), &sources, &other, a).is_err());
        other.date.clear();
        other.research = serde_json::from_value(json!({"suggest":false,"enabled":true})).unwrap();
        assert!(Chat::open(&db, root.path(), &sources, &other, a).is_err());
        forget(&db, &key, a).unwrap();
        assert!(Chat::open(&db, root.path(), &sources, &req, a).is_err());
    }

    #[test]
    fn history_includes_only_user_text_and_final_answers() {
        let mut messages = vec![];
        append_messages(
            &json!({"id":"turn","status":"completed","items":[
              {"type":"userMessage","id":"u","clientId":"traday-1","content":[{"type":"text","text":"first"},{"type":"localImage","path":"private"}]},
              {"type":"agentMessage","phase":"commentary","id":"c","text":"working"},
              {"type":"dynamicToolCall","id":"tool","text":"execute"},
              {"type":"agentMessage","phase":"final_answer","id":"a","text":"reply"}
            ]}),
            &mut messages,
        );
        append_messages(
            &json!({"status":"interrupted","items":[{"type":"agentMessage","id":"x","text":"partial"}]}),
            &mut messages,
        );
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["content"], "first");
        assert_eq!(messages[0]["clientId"], "traday-1");
        assert_eq!(messages[1]["content"], "reply");
    }

    // Run against a temporary CODEX_HOME with a fixture Responses API, or opt in
    // to the real local account to verify discovery by a second Codex client.
    #[tokio::test]
    #[ignore = "creates one persistent synthetic conversation with the local Codex CLI"]
    async fn shared_codex_chat() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("traday.sqlite");
        let db = store::open(&path).unwrap();
        let sources = Sources::new(false);
        let key = scope(&sources);
        let id = create(&db, &key).unwrap();
        let (_stop, mut stop) = watch::channel(false);
        let req = request("会话接续测试。请记住暗号「青梅七号」，只回复「收到」。不要调用工具。");
        let first = Chat::open(&db, root.path(), &sources, &req, id).unwrap();
        let approvals = super::approvals::ApprovalHub::deny_all(&req.run_id);
        let response = super::super::reply(
            &req,
            Some(ChatSession::Codex(&first)),
            &sources,
            &approvals,
            &mut stop,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(response["action"], "answer");
        drop((first, db));
        let db = store::open(&path).unwrap();
        let req2 = request("请只回复对话中最早的暗号和后来的颜色。不要调用工具。");
        let chat = Chat::open(&db, root.path(), &sources, &req2, id).unwrap();
        let tid = chat.thread.as_ref().unwrap();
        eprintln!("test thread {tid}");
        let list = list(&db, &key).await.unwrap();
        assert_eq!(list[0]["id"], id.to_string());
        let saved = read(&db, &key, id, None).await.unwrap();
        assert_eq!(saved[0]["content"], req.question);
        assert_eq!(saved[1]["content"], response["text"]);

        // Independent client, no traday adapter or UI context.
        let mut other = Rpc::open().await.unwrap();
        let opened = other
            .request(
                "thread/resume",
                json!({"threadId":tid,"sandbox":"read-only","approvalPolicy":"never"}),
            )
            .await
            .unwrap();
        assert_eq!(opened["thread"]["id"], *tid);
        let text = "再记住颜色是天蓝。请只回答刚才的暗号。不要调用工具。";
        let turn = other
            .request(
                "turn/start",
                json!({"threadId":tid,"input":[{"type":"text","text":text}]}),
            )
            .await
            .unwrap();
        loop {
            let line = tokio::time::timeout(TURN_IDLE, other.lines.next_line())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let event: Value = serde_json::from_str(&line).unwrap();
            if event["method"] == "turn/completed"
                && event["params"]["turn"]["id"] == turn["turn"]["id"]
            {
                assert_eq!(event["params"]["turn"]["status"], "completed");
                break;
            }
        }
        other.finish().await;
        let saved = read(&db, &key, id, None).await.unwrap();
        assert_eq!(saved[2]["content"], text);
        let approvals2 = super::approvals::ApprovalHub::deny_all(&req2.run_id);
        let last = super::super::reply(
            &req2,
            Some(ChatSession::Codex(&chat)),
            &sources,
            &approvals2,
            &mut stop,
            |_| {},
        )
        .await
        .unwrap();
        let history = read(&db, &key, id, None).await.unwrap();
        assert_eq!(history.as_array().unwrap().len(), 6);
        assert_eq!(history[4]["content"], req2.question);
        assert_eq!(history[5]["content"], last["text"]);
        assert_eq!(
            links(&db, &key, Some(id)).unwrap().get(tid),
            Some(&id.to_string())
        );
        if std::env::var_os("TRADAY_TEST_LIVE_CHAT").is_some() {
            assert!(history[3]["content"].as_str().unwrap().contains("青梅七号"));
            let answer = last["text"].as_str().unwrap();
            assert!(answer.contains("青梅七号") && answer.contains("天蓝"));
        }
    }

    #[tokio::test]
    async fn read_on_unbound_chat_returns_empty_instead_of_unavailable() {
        let root = tempfile::tempdir().unwrap();
        let db = store::open(&root.path().join("traday.sqlite")).unwrap();
        let sources = Sources::new(true);
        let key = scope(&sources);

        // Unbound Codex chat (e.g., cancelled before thread/start completed)
        let codex_id = create(&db, &key).unwrap();
        assert_eq!(read(&db, &key, codex_id, None).await.unwrap(), json!([]));
        assert_eq!(
            read(&db, &key, codex_id, Some("已取消的草稿".into()))
                .await
                .unwrap(),
            Value::Null
        );
        // Unknown ID or wrong scope must still return localized UNAVAILABLE payload
        assert_eq!(
            read(&db, &key, Uuid::new_v4(), None).await.unwrap_err(),
            unavailable_error()
        );
        assert_eq!(
            read(&db, "other-scope", codex_id, None).await.unwrap_err(),
            unavailable_error()
        );

        // Unbound Claude & Antigravity chats return empty cleanly too
        let claude_id = create_for(&db, "claude", &key).unwrap();
        assert_eq!(
            super::claude::read(&db, root.path(), &key, claude_id)
                .await
                .unwrap(),
            json!([])
        );
        let agy_id = create_for(&db, "antigravity", &key).unwrap();
        assert_eq!(
            super::antigravity::read(&db, root.path(), &key, agy_id)
                .await
                .unwrap(),
            json!([])
        );
    }

    #[tokio::test]
    async fn rpc_exchange_reports_method_and_filtered_stderr_hint_on_timeout() {
        let (mut client_w, _server_r) = tokio::io::duplex(1024);
        let (_server_w, client_r) = tokio::io::duplex(1024);
        let mut lines = BufReader::new(client_r).lines();
        let stderr = StderrTail::from_lines([
            "sqlite lock timeout on state_5.sqlite",
            "ERROR rmcp: error sending request for url (http://127.0.0.1:23120/mcp)",
        ]);
        let err = exchange_rpc(
            &mut client_w,
            &mut lines,
            2,
            "thread/start",
            json!({}),
            Duration::from_millis(40),
            &stderr,
        )
        .await
        .unwrap_err();
        let err_json: Value = serde_json::from_str(&err).unwrap();
        assert_eq!(err_json["key"], "error.cliRpcTimeoutDetail");
        assert_eq!(err_json["params"]["cli"], "Codex");
        assert_eq!(err_json["params"]["method"], "thread/start");
        assert_eq!(
            err_json["params"]["detail"],
            "sqlite lock timeout on state_5.sqlite"
        );
        assert_eq!(cli::rpc_timeout("thread/start"), Duration::from_secs(120));
        assert_eq!(cli::rpc_timeout("initialize"), Duration::from_secs(60));
    }

    #[tokio::test]
    async fn rpc_exchange_declines_unsolicited_requests_skips_garbage_and_maps_busy() {
        let (mut client_w, mut server_r) = tokio::io::duplex(4096);
        let (mut server_w, client_r) = tokio::io::duplex(4096);
        let mut lines = BufReader::new(client_r).lines();
        let stderr = StderrTail::default();

        let server = tokio::spawn(async move {
            let mut incoming = BufReader::new(&mut server_r).lines();
            let req_line = incoming.next_line().await.unwrap().unwrap();
            let req: Value = serde_json::from_str(&req_line).unwrap();
            assert_eq!(req["method"], "thread/start");
            assert_eq!(req["id"], 1);
            // Send garbage, notification, unsolicited server approval request, wrong id, then real result.
            server_w.write_all(b"not-valid-json\n").await.unwrap();
            server_w
                .write_all(b"{\"method\":\"mcpServer/startupStatus/updated\",\"params\":{}}\n")
                .await
                .unwrap();
            server_w
                .write_all(
                    b"{\"id\":99,\"method\":\"item/commandExecution/requestApproval\",\"params\":{}}\n",
                )
                .await
                .unwrap();
            let decline_line = incoming.next_line().await.unwrap().unwrap();
            let decline: Value = serde_json::from_str(&decline_line).unwrap();
            assert_eq!(decline["id"], 99);
            assert_eq!(decline["result"]["decision"], "decline");
            server_w
                .write_all(b"{\"id\":42,\"result\":{\"ignored\":true}}\n")
                .await
                .unwrap();
            server_w
                .write_all(b"{\"id\":1,\"result\":{\"thread\":{\"id\":\"t-1\"}}}\n")
                .await
                .unwrap();

            // Second request returns active writer error -> BUSY.
            let req2_line = incoming.next_line().await.unwrap().unwrap();
            let req2: Value = serde_json::from_str(&req2_line).unwrap();
            assert_eq!(req2["id"], 2);
            server_w
                .write_all(
                    b"{\"id\":2,\"error\":{\"code\":-32000,\"message\":\"thread has active writer\"}}\n",
                )
                .await
                .unwrap();

            // Third request is received on stdin, then stdout closes cleanly without replying -> EOF.
            let req3_line = incoming.next_line().await.unwrap().unwrap();
            let req3: Value = serde_json::from_str(&req3_line).unwrap();
            assert_eq!(req3["id"], 3);
            drop(server_w);
        });

        let ok = exchange_rpc(
            &mut client_w,
            &mut lines,
            1,
            "thread/start",
            json!({}),
            Duration::from_secs(2),
            &stderr,
        )
        .await
        .unwrap();
        assert_eq!(ok["thread"]["id"], "t-1");

        let busy = exchange_rpc(
            &mut client_w,
            &mut lines,
            2,
            "thread/resume",
            json!({}),
            Duration::from_secs(2),
            &stderr,
        )
        .await
        .unwrap_err();
        assert_eq!(busy, busy_error());

        let eof = exchange_rpc(
            &mut client_w,
            &mut lines,
            3,
            "turn/start",
            json!({}),
            Duration::from_secs(2),
            &stderr,
        )
        .await
        .unwrap_err();
        let eof_json: Value = serde_json::from_str(&eof).unwrap();
        assert_eq!(eof_json["key"], "error.cliExited");
        assert_eq!(eof_json["params"]["cli"], "Codex");

        server.await.unwrap();

        // Writing after child stdin closes returns a clean channel-closed error.
        let closed = exchange_rpc(
            &mut client_w,
            &mut lines,
            4,
            "turn/start",
            json!({}),
            Duration::from_secs(2),
            &stderr,
        )
        .await
        .unwrap_err();
        let closed_json: Value = serde_json::from_str(&closed).unwrap();
        assert_eq!(closed_json["key"], "error.cliChannelClosed");
        assert_eq!(closed_json["params"]["cli"], "Codex");
    }
}
