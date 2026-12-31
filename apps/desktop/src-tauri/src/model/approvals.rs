//! Real-time host approval bridge for local CLI providers (Codex, Antigravity,
//! Claude Code). Emits inline OpenUI-compatible AG-UI tool events (`client_approval`)
//! and awaits the user's explicit decision from the frontend via `resolve_approval`.
use super::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::sync::{oneshot, watch};

pub const APPROVAL_TOOL_NAME: &str = "client_approval";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_ARG_CHARS: usize = 2_400;
const MAX_TEXT_CHARS: usize = 320;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalChoice {
    AllowOnce,
    AllowSession,
    Deny,
}

impl ApprovalChoice {
    pub fn is_allowed(self) -> bool {
        matches!(self, Self::AllowOnce | Self::AllowSession)
    }
}

#[derive(Debug, Clone)]
pub struct ApprovalDraft {
    pub provider: &'static str,
    /// One of: "mcp", "command", "file", "permission", "elicitation", "tool".
    pub kind: &'static str,
    pub server_name: Option<String>,
    pub tool_name: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub arguments: Option<String>,
    pub url: Option<String>,
    pub allow_session: bool,
    pub can_auto_trust: bool,
    pub session_key: Option<String>,
}

impl ApprovalDraft {
    pub fn mcp(
        provider: &'static str,
        server: String,
        tool: Option<String>,
        detail: Option<String>,
        args: &Value,
    ) -> Self {
        let title = match &tool {
            Some(t) => format!("{server} · {t}"),
            None => detail.clone().unwrap_or_else(|| server.clone()),
        };
        let session_key = Some(format!("mcp:{server}:{}", tool.as_deref().unwrap_or("*")));
        Self {
            provider,
            kind: "mcp",
            server_name: Some(server),
            tool_name: tool,
            title,
            detail,
            arguments: format_arguments(args),
            url: None,
            allow_session: true,
            can_auto_trust: true,
            session_key,
        }
    }

    pub fn command(
        provider: &'static str,
        tool_name: Option<String>,
        cmd: Option<String>,
        fallback_title: Option<String>,
        detail: Option<String>,
        args: &Value,
    ) -> Self {
        let title = cmd
            .clone()
            .or(fallback_title)
            .unwrap_or_else(|| "artifact.approval.fallback.command".into());
        Self {
            provider,
            kind: "command",
            server_name: None,
            tool_name,
            title,
            detail,
            arguments: format_arguments(args),
            url: None,
            allow_session: cmd.is_some(),
            can_auto_trust: true,
            session_key: cmd.map(|c| format!("cmd:{c}")),
        }
    }

    pub fn file(
        provider: &'static str,
        tool_name: Option<String>,
        path: Option<String>,
        fallback_title: String,
        detail: Option<String>,
        session_tag: String,
        args: &Value,
    ) -> Self {
        Self {
            provider,
            kind: "file",
            server_name: None,
            tool_name,
            title: path.unwrap_or(fallback_title),
            detail,
            arguments: format_arguments(args),
            url: None,
            allow_session: true,
            can_auto_trust: true,
            session_key: Some(format!("file:{session_tag}")),
        }
    }

    pub fn tool(
        provider: &'static str,
        tool_name: Option<String>,
        title: String,
        detail: Option<String>,
        session_tag: &str,
        args: &Value,
    ) -> Self {
        Self {
            provider,
            kind: "tool",
            server_name: None,
            tool_name,
            title,
            detail,
            arguments: format_arguments(args),
            url: None,
            allow_session: true,
            can_auto_trust: true,
            session_key: Some(format!("tool:{session_tag}")),
        }
    }
}

pub fn trimmed_str<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| value.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn elicitation_has_non_bool_required(schema: &Value) -> bool {
    let props = schema["properties"].as_object();
    schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|field| {
            let prop = props.and_then(|map| map.get(field));
            let is_bool = prop.and_then(|p| p["type"].as_str()) == Some("boolean");
            let has_default = prop.and_then(|p| p.get("default")).is_some();
            !is_bool && !has_default
        })
}

pub fn elicitation_default_content(schema: &Value) -> Value {
    let mut out = serde_json::Map::new();
    let required: HashSet<&str> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if let Some(props) = schema["properties"].as_object() {
        for (name, prop) in props {
            if let Some(default_val) = prop.get("default") {
                out.insert(name.clone(), default_val.clone());
            } else if required.contains(name.as_str()) && prop["type"].as_str() == Some("boolean") {
                out.insert(name.clone(), Value::Bool(true));
            }
        }
    }
    Value::Object(out)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalPayload<'a> {
    approval_id: &'a str,
    run_id: &'a str,
    provider: &'a str,
    kind: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_name: Option<&'a str>,
    title: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    arguments: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a str>,
    allow_session: bool,
}

pub struct ApprovalHub {
    run_id: String,
    public_data: bool,
    trust_client_permissions: bool,
    timeout: Duration,
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<ApprovalChoice>>>>,
    session_allowed: Arc<Mutex<HashSet<(String, String)>>>,
    seq: AtomicU64,
}

struct PendingGuard {
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<ApprovalChoice>>>>,
    approval_id: String,
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.pending.lock() {
            map.remove(&self.approval_id);
        }
    }
}

impl ApprovalHub {
    pub fn new(
        run_id: String,
        public_data: bool,
        trust_client_permissions: bool,
        session_allowed: Arc<Mutex<HashSet<(String, String)>>>,
    ) -> Self {
        Self {
            run_id,
            public_data,
            trust_client_permissions,
            timeout: DEFAULT_TIMEOUT,
            pending: Arc::new(Mutex::new(HashMap::new())),
            session_allowed,
            seq: AtomicU64::new(0),
        }
    }

    #[cfg(test)]
    pub fn deny_all(run_id: impl Into<String>) -> Self {
        Self::new(
            run_id.into(),
            false,
            false,
            Arc::new(Mutex::new(HashSet::new())),
        )
    }

    /// Resolve a pending inline approval card from the UI.
    /// Returns `true` if a waiting approval matched and received the decision.
    pub fn resolve(&self, approval_id: &str, choice: ApprovalChoice) -> bool {
        let sender = self
            .pending
            .lock()
            .ok()
            .and_then(|mut map| map.remove(approval_id));
        match sender {
            Some(tx) => tx.send(choice).is_ok(),
            None => false,
        }
    }

    /// Drop any waiting approval senders when a turn is cancelled.
    pub fn cancel_all(&self) {
        if let Ok(mut map) = self.pending.lock() {
            map.clear();
        }
    }

    /// Request user approval for a local CLI tool/MCP/permission action.
    ///
    /// Security invariants:
    /// - Offline mode (`!public_data`) ALWAYS denies immediately without prompting.
    /// - `trust_client_permissions` only applies when `public_data && draft.can_auto_trust`.
    /// - Session-scoped approvals are kept strictly in-memory for the current app process.
    pub async fn request(
        &self,
        draft: ApprovalDraft,
        emit: &(dyn Fn(Value) + Sync),
        stop: &mut watch::Receiver<bool>,
    ) -> Result<ApprovalChoice> {
        if !self.public_data {
            return Ok(ApprovalChoice::Deny);
        }
        if self.trust_client_permissions && draft.can_auto_trust {
            return Ok(ApprovalChoice::AllowOnce);
        }
        if draft.allow_session {
            if let Some(ref key) = draft.session_key {
                let cached = self
                    .session_allowed
                    .lock()
                    .ok()
                    .is_some_and(|set| set.contains(&(draft.provider.to_owned(), key.clone())));
                if cached {
                    return Ok(ApprovalChoice::AllowSession);
                }
            }
        }
        if *stop.borrow() {
            return Err("Stopped".into());
        }

        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let approval_id = format!("{}-approval-{seq}", self.run_id);
        let title = truncate_text(&draft.title, MAX_TEXT_CHARS);
        let detail = draft
            .detail
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| truncate_text(s, MAX_TEXT_CHARS));
        let arguments = draft
            .arguments
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| truncate_text(s, MAX_ARG_CHARS));
        let safe_url = draft
            .url
            .as_deref()
            .map(str::trim)
            .filter(|u| u.starts_with("https://"))
            .map(|u| truncate_text(u, 1_024));

        let payload = ApprovalPayload {
            approval_id: &approval_id,
            run_id: &self.run_id,
            provider: draft.provider,
            kind: draft.kind,
            server_name: draft.server_name.as_deref(),
            tool_name: draft.tool_name.as_deref(),
            title: &title,
            detail: detail.as_deref(),
            arguments: arguments.as_deref(),
            url: safe_url.as_deref(),
            allow_session: draft.allow_session,
        };
        let args_json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());

        let (tx, mut rx) = oneshot::channel();
        {
            let mut map = self.pending.lock().unwrap();
            map.insert(approval_id.clone(), tx);
        }
        let _guard = PendingGuard {
            pending: self.pending.clone(),
            approval_id: approval_id.clone(),
        };

        emit(json!({
            "type": "TOOL_CALL_START",
            "toolCallId": approval_id,
            "toolCallName": APPROVAL_TOOL_NAME
        }));
        emit(json!({
            "type": "TOOL_CALL_ARGS",
            "toolCallId": approval_id,
            "delta": args_json
        }));
        emit(json!({
            "type": "TOOL_CALL_END",
            "toolCallId": approval_id
        }));

        let (choice, status, stopped) = loop {
            tokio::select! {
                biased;
                changed = stop.changed() => {
                    if changed.is_err() || *stop.borrow() {
                        break (ApprovalChoice::Deny, "cancelled", true);
                    }
                }
                res = &mut rx => {
                    match res {
                        Ok(c) => break (c, "resolved", false),
                        Err(_) => break (ApprovalChoice::Deny, "cancelled", *stop.borrow()),
                    }
                }
                _ = tokio::time::sleep(self.timeout) => {
                    break (ApprovalChoice::Deny, "timeout", false);
                }
            }
        };

        if choice == ApprovalChoice::AllowSession && draft.allow_session {
            if let Some(key) = draft.session_key {
                if let Ok(mut set) = self.session_allowed.lock() {
                    set.insert((draft.provider.to_owned(), key));
                }
            }
        }

        let result_payload = json!({
            "approvalId": approval_id,
            "decision": choice,
            "status": status
        });
        emit(json!({
            "type": "TOOL_CALL_RESULT",
            "messageId": format!("{approval_id}-result"),
            "toolCallId": approval_id,
            "content": result_payload.to_string(),
            "isError": false
        }));

        if stopped {
            return Err("Stopped".into());
        }
        Ok(choice)
    }
}

pub fn format_arguments(value: &Value) -> Option<String> {
    if value.is_null() {
        return None;
    }
    if let Some(obj) = value.as_object() {
        if obj.is_empty() {
            return None;
        }
    }
    if let Some(s) = value.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| truncate_text(trimmed, MAX_ARG_CHARS));
    }
    serde_json::to_string_pretty(value)
        .ok()
        .map(|s| truncate_text(&s, MAX_ARG_CHARS))
}

pub fn truncate_text(input: &str, max_chars: usize) -> String {
    let mut chars = input.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_draft(can_auto_trust: bool) -> ApprovalDraft {
        ApprovalDraft {
            provider: "claude",
            kind: "mcp",
            server_name: Some("ibkr".into()),
            tool_name: Some("get_positions".into()),
            title: "ibkr · get_positions".into(),
            detail: Some("读取持仓明细".into()),
            arguments: Some("{\"account\":\"U12345\"}".into()),
            url: None,
            allow_session: true,
            can_auto_trust,
            session_key: Some("mcp:ibkr:get_positions".into()),
        }
    }

    #[tokio::test]
    async fn offline_mode_always_denies_even_when_trust_enabled() {
        let hub = ApprovalHub::new(
            "run-offline".into(),
            false,
            true,
            Arc::new(Mutex::new(HashSet::new())),
        );
        let events = Mutex::new(Vec::new());
        let emit = |v: Value| events.lock().unwrap().push(v);
        let (_tx, mut stop) = watch::channel(false);

        let choice = hub
            .request(sample_draft(true), &emit, &mut stop)
            .await
            .unwrap();
        assert_eq!(choice, ApprovalChoice::Deny);
        assert!(events.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn trust_mode_auto_allows_normal_requests_but_prompts_url_elicitation() {
        let hub = ApprovalHub::new(
            "run-trust".into(),
            true,
            true,
            Arc::new(Mutex::new(HashSet::new())),
        );
        let events = Mutex::new(Vec::new());
        let emit = |v: Value| events.lock().unwrap().push(v);
        let (_tx, mut stop) = watch::channel(false);

        // Normal MCP request auto-approved silently.
        let choice = hub
            .request(sample_draft(true), &emit, &mut stop)
            .await
            .unwrap();
        assert_eq!(choice, ApprovalChoice::AllowOnce);
        assert!(events.lock().unwrap().is_empty());

        // Interactive URL elicitation (`can_auto_trust: false`) still prompts the user.
        let mut oauth = sample_draft(false);
        oauth.kind = "elicitation";
        oauth.url = Some("https://example.com/oauth".into());
        oauth.allow_session = false;

        let hub = Arc::new(hub);
        let resolver_hub = hub.clone();
        let emit_and_resolve = |v: Value| {
            if v["type"] == "TOOL_CALL_ARGS" {
                let parsed: Value = serde_json::from_str(v["delta"].as_str().unwrap()).unwrap();
                assert_eq!(parsed["url"], "https://example.com/oauth");
                let id = parsed["approvalId"].as_str().unwrap().to_owned();
                assert!(resolver_hub.resolve(&id, ApprovalChoice::AllowOnce));
            }
            events.lock().unwrap().push(v);
        };
        let choice = hub
            .request(oauth, &emit_and_resolve, &mut stop)
            .await
            .unwrap();
        assert_eq!(choice, ApprovalChoice::AllowOnce);
        let emitted = events.lock().unwrap();
        assert_eq!(emitted.len(), 4);
        assert_eq!(emitted[0]["type"], "TOOL_CALL_START");
        assert_eq!(emitted[0]["toolCallName"], APPROVAL_TOOL_NAME);
        assert_eq!(emitted[3]["type"], "TOOL_CALL_RESULT");
    }

    #[tokio::test]
    async fn allow_session_caches_future_identical_requests() {
        let session = Arc::new(Mutex::new(HashSet::new()));
        let hub = Arc::new(ApprovalHub::new("run-sess".into(), true, false, session));
        let (_tx, mut stop) = watch::channel(false);

        let count = std::sync::atomic::AtomicUsize::new(0);
        let resolver = hub.clone();
        let emit = |v: Value| {
            if v["type"] == "TOOL_CALL_ARGS" {
                count.fetch_add(1, Ordering::Relaxed);
                let parsed: Value = serde_json::from_str(v["delta"].as_str().unwrap()).unwrap();
                let id = parsed["approvalId"].as_str().unwrap();
                resolver.resolve(id, ApprovalChoice::AllowSession);
            }
        };

        let first = hub
            .request(sample_draft(true), &emit, &mut stop)
            .await
            .unwrap();
        assert_eq!(first, ApprovalChoice::AllowSession);
        assert_eq!(count.load(Ordering::Relaxed), 1);

        // Second identical call resolves from session cache without emitting another card.
        let second = hub
            .request(sample_draft(true), &emit, &mut stop)
            .await
            .unwrap();
        assert_eq!(second, ApprovalChoice::AllowSession);
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn strips_non_https_urls_from_payload() {
        let hub = Arc::new(ApprovalHub::new(
            "run-url".into(),
            true,
            false,
            Arc::new(Mutex::new(HashSet::new())),
        ));
        let (_tx, mut stop) = watch::channel(false);
        let mut draft = sample_draft(false);
        draft.url = Some("javascript:alert(1)".into());
        let resolver = hub.clone();
        let emit = |v: Value| {
            if v["type"] == "TOOL_CALL_ARGS" {
                let parsed: Value = serde_json::from_str(v["delta"].as_str().unwrap()).unwrap();
                assert!(parsed.get("url").is_none());
                resolver.resolve(parsed["approvalId"].as_str().unwrap(), ApprovalChoice::Deny);
            }
        };
        let choice = hub.request(draft, &emit, &mut stop).await.unwrap();
        assert_eq!(choice, ApprovalChoice::Deny);
    }

    #[tokio::test]
    async fn timeout_denies_and_emits_timeout_status() {
        let mut hub = ApprovalHub::new(
            "run-timeout".into(),
            true,
            false,
            Arc::new(Mutex::new(HashSet::new())),
        );
        hub.timeout = Duration::from_millis(25);
        let events = Mutex::new(Vec::new());
        let emit = |v: Value| events.lock().unwrap().push(v);
        let (_tx, mut stop) = watch::channel(false);

        let choice = hub
            .request(sample_draft(true), &emit, &mut stop)
            .await
            .unwrap();
        assert_eq!(choice, ApprovalChoice::Deny);
        let last = events.lock().unwrap().last().cloned().unwrap();
        let content: Value = serde_json::from_str(last["content"].as_str().unwrap()).unwrap();
        assert_eq!(content["status"], "timeout");
        assert_eq!(content["decision"], "deny");
    }

    #[tokio::test]
    async fn stop_signal_cancels_pending_approval() {
        let hub = Arc::new(ApprovalHub::new(
            "run-stop".into(),
            true,
            false,
            Arc::new(Mutex::new(HashSet::new())),
        ));
        let (tx, mut stop) = watch::channel(false);
        let emit = |v: Value| {
            if v["type"] == "TOOL_CALL_END" {
                let _ = tx.send(true);
            }
        };
        let res = hub.request(sample_draft(true), &emit, &mut stop).await;
        assert!(res.is_err());
    }
}
