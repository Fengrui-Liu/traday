//! Remote & local Streamable HTTP MCP servers as read-only live data sources.
//! Modeled after thesysdev/opendashboards `lib/sources/mcp`:
//! - Strict Streamable HTTP transport only (no arbitrary stdio/shell or WebSocket).
//! - HTTPS with public-IP DNS pinning for remote servers; explicit loopback allowed for local servers.
//! - Credentials stay strictly on the Rust host and never leave via catalog() or model prompts.
//! - Only read-only tools are exposed to Agent & Dashboard callers.
use super::*;
use crate::net::{pinned_client, validate_url, UrlPolicy};
use crate::tools::{ConnectionSource, SourceTool, SHARED};
use reqwest::{
    header::{HeaderName, HeaderValue},
    Client, Url,
};
use serde::Serialize;
use std::path::Path;

const MAX_MCP_SOURCES: usize = 12;
const MAX_MCP_TOOLS: usize = 24;
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_ROWS: usize = 2500;
const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
const MCP_CACHE_TTL: Duration = Duration::from_secs(300);
const MCP_MAX_CACHED_RESULTS: usize = 64;

type McpResultCell = Arc<OnceCell<(Instant, Value)>>;
type VerifiedToolsMap = HashMap<(u64, String), (Instant, Vec<McpToolSpec>)>;

/// Session-scoped in-memory cache for read-only MCP query results and recent tool
/// verification, cleared immediately on any epoch/authorization change.
#[derive(Default)]
pub(crate) struct McpCache {
    results: Mutex<HashMap<String, McpResultCell>>,
    verified: Mutex<VerifiedToolsMap>,
}

impl McpCache {
    pub(crate) fn clear(&self) {
        self.results.lock().unwrap().clear();
        self.verified.lock().unwrap().clear();
    }

    pub(crate) fn result_cell(&self, key: String) -> McpResultCell {
        let mut map = self.results.lock().unwrap();
        map.retain(|_, c| match c.get() {
            Some((time, _)) => time.elapsed() < MCP_CACHE_TTL,
            None => Arc::strong_count(c) > 1,
        });
        if let Some(hit) = map.get(&key) {
            return hit.clone();
        }
        if map.len() >= MCP_MAX_CACHED_RESULTS {
            if let Some((_, oldest)) = map
                .iter()
                .filter_map(|(k, c)| c.get().map(|(t, _)| (*t, k.clone())))
                .min()
            {
                map.remove(&oldest);
            }
        }
        let cell = McpResultCell::default();
        map.insert(key, cell.clone());
        cell
    }

    fn verified_tools(&self, epoch: u64, source_id: &str) -> Option<Vec<McpToolSpec>> {
        let mut map = self.verified.lock().unwrap();
        map.retain(|_, (t, _)| t.elapsed() < MCP_CACHE_TTL);
        map.get(&(epoch, source_id.to_owned()))
            .map(|(_, tools)| tools.clone())
    }

    fn save_verified_tools(&self, epoch: u64, source_id: &str, tools: Vec<McpToolSpec>) {
        let mut map = self.verified.lock().unwrap();
        map.retain(|_, (t, _)| t.elapsed() < MCP_CACHE_TTL);
        map.insert((epoch, source_id.to_owned()), (Instant::now(), tools));
    }
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpInput {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub auth_header: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct McpToolSpec {
    #[serde(default)]
    pub definition: Value,
    pub local_name: String,
    pub remote_name: String,
    pub description: String,
    pub parameters: Value,
    #[serde(default)]
    pub has_required_args: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSource {
    pub id: String,
    pub name: String,
    pub url: String,
    pub external: bool,
    #[serde(default)]
    pub auth_header: String,
    #[serde(default)]
    pub approved: BTreeSet<String>,
    pub tools: Vec<McpToolSpec>,
}

pub(super) const MAX_SOURCES: usize = MAX_MCP_SOURCES;

pub(crate) fn validate_mcp_url(raw: &str) -> Result<(Url, bool)> {
    validate_url(raw, UrlPolicy::MCP_STREAMABLE_HTTP)
}

fn configured_auth(dir: &Path, url: &Url, header: &str) -> Result<(String, String)> {
    match crate::connection_env::mcp_token(dir, url)? {
        Some(token) => validate_auth(header, &token),
        None if header.trim().is_empty() => Ok(Default::default()),
        None => Err("error.mcpEnv".into()),
    }
}

fn validate_auth(raw_header: &str, raw_value: &str) -> Result<(String, String)> {
    let val = raw_value.trim();
    if val.is_empty() {
        return Ok((String::new(), String::new()));
    }
    if val.len() > 2048 || val.chars().any(char::is_control) {
        return Err("error.auth".into());
    }
    let header = if raw_header.trim().is_empty() {
        "Authorization".to_owned()
    } else {
        raw_header.trim().to_owned()
    };
    if header.len() > 64
        || !header
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("error.authHeader".into());
    }
    let lower = header.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "host" | "content-length" | "content-type" | "transfer-encoding" | "connection" | "accept"
    ) {
        return Err("error.reserved".into());
    }
    let normalized = if lower == "authorization" && !val.contains(' ') {
        format!("Bearer {val}")
    } else {
        val.to_owned()
    };
    HeaderName::from_bytes(header.as_bytes()).map_err(|_| "认证请求头名称无效")?;
    HeaderValue::from_str(&normalized).map_err(|_| "认证凭据包含非法字符")?;
    Ok((header, normalized))
}

async fn build_client(url: &Url, external: bool, timeout: Duration) -> Result<Client> {
    pinned_client(url, external, timeout, "traday-mcp-client/0.1").await
}

fn is_read_only_tool(tool: &Value) -> bool {
    let ann = &tool["annotations"];
    if ann["destructiveHint"] == true || ann["readOnlyHint"] != true {
        return false;
    }
    let name = tool["name"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.is_empty() {
        return false;
    }
    let forbidden_prefixes = [
        "delete", "remove", "drop", "destroy", "purge", "clear", "reset", "write", "update",
        "create", "insert", "upsert", "set_", "put_", "patch_", "edit_", "modify", "mutate",
        "exec", "execute", "run_", "shell", "bash", "eval", "send", "post_", "publish", "place_",
        "cancel_", "submit_", "trade", "buy_", "sell_", "order_", "transfer", "withdraw",
    ];
    !forbidden_prefixes.iter().any(|p| name.starts_with(p))
        && !name.contains("place_order")
        && !name.contains("delete_")
        && !name.contains("write_")
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_us = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_us = false;
        } else if !prev_us && !out.is_empty() {
            out.push('_');
            prev_us = true;
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "tool".to_owned()
    } else {
        trimmed.chars().take(36).collect()
    }
}

fn sanitize_input_schema(raw: &Value) -> (Value, bool) {
    let mut schema = if raw.is_object() {
        raw.clone()
    } else {
        json!({"type": "object", "properties": {}})
    };
    let obj = schema.as_object_mut().unwrap();
    obj.insert("type".into(), json!("object"));
    obj.remove("$schema");
    obj.remove("title");
    if !obj.get("properties").is_some_and(Value::is_object) {
        obj.insert("properties".into(), json!({}));
    }
    if let Some(props) = obj.get_mut("properties").and_then(Value::as_object_mut) {
        props.remove("connection");
    }
    let has_required = if let Some(req) = obj.get_mut("required").and_then(Value::as_array_mut) {
        req.retain(|v| v.as_str().is_some_and(|s| s != "connection"));
        !req.is_empty()
    } else {
        false
    };
    (schema, has_required)
}

pub(crate) fn parse_sse_rpc_response(body: &str, expected_id: u64) -> Result<Value> {
    let mut data_lines: Vec<&str> = Vec::new();
    let mut matched: Option<Value> = None;
    let mut flush = |lines: &mut Vec<&str>| {
        if lines.is_empty() {
            return;
        }
        let payload = lines.join("\n");
        lines.clear();
        if let Ok(v) = serde_json::from_str::<Value>(payload.trim()) {
            if v["id"].as_u64() == Some(expected_id)
                || (matched.is_none() && (v.get("result").is_some() || v.get("error").is_some()))
            {
                matched = Some(v);
            }
        }
    };
    for line in body.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            flush(&mut data_lines);
        } else if let Some(rest) = trimmed.strip_prefix("data:") {
            data_lines.push(rest.trim_start());
        }
    }
    flush(&mut data_lines);
    matched.ok_or_else(|| "MCP 流式响应中未找到有效的 JSON-RPC 结果".into())
}

struct McpHttpSession<'a> {
    client: Client,
    url: Url,
    auth_header: &'a str,
    auth_value: &'a str,
    session_id: Option<String>,
    serial: u64,
}

impl<'a> McpHttpSession<'a> {
    async fn open(
        url: Url,
        external: bool,
        auth_header: &'a str,
        auth_value: &'a str,
        timeout: Duration,
    ) -> Result<Self> {
        let client = build_client(&url, external, timeout).await?;
        let mut s = Self {
            client,
            url,
            auth_header,
            auth_value,
            session_id: None,
            serial: 0,
        };
        s.rpc(
            "initialize",
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "traday", "version": "0.1.0"}
            }),
        )
        .await?;
        // Best-effort initialized notification; stateless servers may reply 202/204/405.
        let _ = s.notify("notifications/initialized", json!({})).await;
        Ok(s)
    }

    fn apply_headers(&self, mut req: reqwest::RequestBuilder) -> Result<reqwest::RequestBuilder> {
        req = req
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream");
        if !self.auth_header.is_empty() && !self.auth_value.is_empty() {
            let name = HeaderName::from_bytes(self.auth_header.as_bytes())
                .map_err(|_| "认证请求头名称无效")?;
            let val = HeaderValue::from_str(self.auth_value).map_err(|_| "认证凭据无效")?;
            req = req.header(name, val);
        }
        if let Some(sid) = &self.session_id {
            if let Ok(val) = HeaderValue::from_str(sid) {
                req = req.header("Mcp-Session-Id", val);
            }
        }
        Ok(req)
    }

    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        let body = json!({"jsonrpc": "2.0", "method": method, "params": params});
        let req = self.apply_headers(self.client.post(self.url.clone()))?;
        let _ = req.json(&body).send().await;
        Ok(())
    }

    async fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.serial += 1;
        let id = self.serial;
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let req = self.apply_headers(self.client.post(self.url.clone()))?;
        let mut resp = req.json(&body).send().await.map_err(|e| {
            if e.is_timeout() {
                "连接 MCP 服务超时".to_owned()
            } else {
                format!("无法连接 MCP 服务（请检查地址和服务状态）· {e}")
            }
        })?;
        let status = resp.status();
        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
        {
            self.session_id = Some(sid.to_owned());
        }
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|_| "读取 MCP 响应中断")? {
            if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
                return Err("MCP 响应超过 2 MB 上限".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            let hint = String::from_utf8_lossy(&bytes);
            let snippet: String = hint.trim().chars().take(160).collect();
            return Err(if snippet.is_empty() {
                format!("MCP 服务返回 HTTP {status}")
            } else {
                format!("MCP 服务返回 HTTP {status} · {snippet}")
            });
        }
        let text = String::from_utf8(bytes).map_err(|_| "MCP 响应不是有效的 UTF-8 文本")?;
        let envelope = if content_type.contains("text/event-stream")
            || text.trim_start().starts_with("event:")
            || text.trim_start().starts_with("data:")
        {
            parse_sse_rpc_response(&text, id)?
        } else {
            serde_json::from_str::<Value>(text.trim())
                .map_err(|_| "MCP 响应不是有效的 JSON-RPC 对象")?
        };
        if !envelope["error"].is_null() {
            let msg = envelope["error"]["message"]
                .as_str()
                .unwrap_or("MCP 工具调用失败");
            return Err(format!("MCP 错误 · {msg}"));
        }
        Ok(envelope["result"].clone())
    }

    async fn discover(&mut self, source_id: &str) -> Result<Vec<McpToolSpec>> {
        let mut cursor: Option<String> = None;
        let mut raw_tools = Vec::new();
        for _ in 0..3 {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = self.rpc("tools/list", params).await?;
            if let Some(arr) = result["tools"].as_array() {
                raw_tools.extend(arr.iter().cloned());
            }
            cursor = result["nextCursor"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            if cursor.is_none() || raw_tools.len() >= MAX_MCP_TOOLS * 2 {
                break;
            }
        }
        let mut used = BTreeSet::new();
        let mut specs = Vec::new();
        for tool in raw_tools {
            if !is_read_only_tool(&tool) {
                continue;
            }
            let Some(remote_name) = tool["name"].as_str().filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            let base = format!("{}_{}", source_id, slugify(remote_name));
            let mut local_name: String = base.chars().take(60).collect();
            let mut suffix = 2usize;
            while !used.insert(local_name.clone()) {
                local_name = format!("{}_{suffix}", base.chars().take(54).collect::<String>());
                suffix += 1;
            }
            let raw_desc = tool["description"]
                .as_str()
                .unwrap_or("远程 MCP 只读数据工具")
                .trim();
            let desc: String = raw_desc.chars().take(360).collect();
            let (parameters, has_required_args) = sanitize_input_schema(&tool["inputSchema"]);
            specs.push(McpToolSpec {
                definition: tool.clone(),
                local_name,
                remote_name: remote_name.to_owned(),
                description: format!("[MCP:{remote_name}] {desc}"),
                parameters,
                has_required_args,
            });
            if specs.len() >= MAX_MCP_TOOLS {
                break;
            }
        }
        if specs.is_empty() {
            return Err("error.readOnly".into());
        }
        Ok(specs)
    }
}

fn extract_rows_from_value(value: &Value) -> Option<Vec<Value>> {
    match value {
        Value::Array(arr) => {
            let rows = arr
                .iter()
                .map(|item| {
                    if item.is_object() {
                        item.clone()
                    } else {
                        json!({"value": item})
                    }
                })
                .collect();
            Some(rows)
        }
        Value::Object(map) => {
            for key in [
                "rows", "data", "items", "results", "records", "entries", "bars",
            ] {
                if let Some(arr) = map.get(key).and_then(Value::as_array) {
                    if !arr.is_empty() && arr.iter().all(Value::is_object) {
                        return Some(arr.clone());
                    }
                    if arr.is_empty() {
                        return Some(vec![]);
                    }
                }
            }
            Some(vec![value.clone()])
        }
        _ => None,
    }
}

pub(crate) fn normalize_mcp_result(result: Value, as_of: &str) -> Result<Value> {
    let text_parts: Vec<String> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            if item["type"] == "text" {
                item["text"].as_str().map(str::to_owned)
            } else {
                None
            }
        })
        .collect();
    if result["isError"] == true {
        let msg = text_parts.join("\n");
        let snippet: String = msg.trim().chars().take(300).collect();
        return Err(if snippet.is_empty() {
            "MCP 工具执行失败".into()
        } else {
            format!("MCP 工具返回错误 · {snippet}")
        });
    }
    let mut rows = if !result["structuredContent"].is_null() {
        extract_rows_from_value(&result["structuredContent"]).unwrap_or_default()
    } else if let Some(parsed) = text_parts
        .first()
        .and_then(|t| serde_json::from_str::<Value>(t.trim()).ok())
        .and_then(|v| extract_rows_from_value(&v))
    {
        parsed
    } else if !text_parts.is_empty() {
        vec![json!({"text": text_parts.join("\n")})]
    } else {
        vec![]
    };

    let truncated = rows.len() > MAX_ROWS;
    if truncated {
        rows.truncate(MAX_ROWS);
    }
    let columns = crate::tools::columns(&Value::Array(rows.clone()));
    Ok(json!({
        "asOf": as_of,
        "rows": rows,
        "columns": columns,
        "truncated": truncated
    }))
}

impl McpInput {
    pub fn validate(&self) -> Result<(Url, bool)> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 48 || name.chars().any(char::is_control) {
            return Err("error.connectName".into());
        }
        validate_mcp_url(&self.url)
    }
}

impl McpSource {
    pub async fn connect(input: McpInput, dir: &Path) -> Result<Self> {
        let (url, external) = input.validate()?;
        let name = input.name.trim().to_owned();
        let (auth_header, auth_value) = configured_auth(dir, &url, &input.auth_header)?;
        let id = format!("mcp_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let mut session = McpHttpSession::open(
            url.clone(),
            external,
            &auth_header,
            &auth_value,
            Duration::from_secs(20),
        )
        .await?;
        let tools = session.discover(&id).await?;
        Ok(Self {
            id,
            name,
            url: url.to_string(),
            external,
            auth_header,
            approved: BTreeSet::new(),
            tools,
        })
    }

    pub fn authorize(&mut self, names: BTreeSet<String>) -> Result<()> {
        if !names.iter().all(|id| {
            self.tools
                .iter()
                .any(|t| &t.local_name == id && is_read_only_tool(&t.definition))
        }) {
            return Err("mcp.changed".into());
        }
        self.approved = names;
        Ok(())
    }

    pub fn refresh(&mut self, tools: Vec<McpToolSpec>) {
        self.approved.retain(|id| {
            self.tools
                .iter()
                .any(|old| &old.local_name == id && tools.contains(old))
        });
        self.tools = tools;
    }

    pub(super) fn credential(&self, dir: &Path, url: &Url) -> Result<String> {
        // Anonymous connections stay anonymous. Re-read the token on every authenticated request.
        if self.auth_header.is_empty() {
            return Ok(String::new());
        }
        configured_auth(dir, url, &self.auth_header).map(|(_, token)| token)
    }

    pub async fn refresh_tools(&self, dir: &Path) -> Result<Vec<McpToolSpec>> {
        let (url, external) = validate_mcp_url(&self.url)?;
        let credential = self.credential(dir, &url)?;
        let mut session = McpHttpSession::open(
            url,
            external,
            &self.auth_header,
            &credential,
            Duration::from_secs(20),
        )
        .await?;
        session.discover(&self.id).await
    }

    pub async fn invoke(
        &self,
        dir: &Path,
        cache: &McpCache,
        epoch: u64,
        remote_name: &str,
        args: Value,
        check_access: impl FnOnce() -> Result<()>,
    ) -> Result<Value> {
        let (url, external) = validate_mcp_url(&self.url)?;
        let credential = self.credential(dir, &url)?;
        let mut session = McpHttpSession::open(
            url,
            external,
            &self.auth_header,
            &credential,
            Duration::from_secs(30),
        )
        .await?;
        let approved = self
            .tools
            .iter()
            .find(|spec| {
                spec.remote_name == remote_name && self.approved.contains(&spec.local_name)
            })
            .ok_or("mcp.changed")?;
        let verified = match cache.verified_tools(epoch, &self.id) {
            Some(tools) => tools,
            None => {
                let discovered = session.discover(&self.id).await?;
                cache.save_verified_tools(epoch, &self.id, discovered.clone());
                discovered
            }
        };
        if !verified.contains(approved) {
            return Err("mcp.changed".into());
        }
        // Discovery/handshake involves network I/O. Access may have been revoked meanwhile.
        check_access()?;
        let result = session
            .rpc(
                "tools/call",
                json!({
                    "name": remote_name,
                    "arguments": args
                }),
            )
            .await?;
        let as_of = Utc::now().format("%Y-%m-%d").to_string();
        normalize_mcp_result(result, &as_of)
    }

    pub fn metadata(&self) -> Value {
        let host = Url::parse(&self.url)
            .ok()
            .and_then(|u| {
                let h = u.host_str()?.to_owned();
                Some(match u.port() {
                    Some(p) => format!("{h}:{p}"),
                    None => h,
                })
            })
            .unwrap_or_default();
        json!({
            "host": host,
            "authConfigured": !self.auth_header.is_empty(),
            "tools": self.tools.iter().map(|t| json!({
                "name": t.local_name,
                "remoteName": t.remote_name,
                "description": t.description,
                "parameters":t.parameters,
                "approved":self.approved.contains(&t.local_name)
            })).collect::<Vec<_>>()
        })
    }

    pub fn source(&self) -> ConnectionSource {
        let probe = self
            .tools
            .iter()
            .find(|t| !t.has_required_args && self.approved.contains(&t.local_name))
            .map(|t| json!({"name": t.local_name, "arguments": {}}))
            .unwrap_or(Value::Null);
        let tools = self
            .tools
            .iter()
            .filter(|spec| self.approved.contains(&spec.local_name))
            .map(|spec| {
                let source_id = self.id.clone();
                let remote_name = spec.remote_name.clone();
                SourceTool::dynamic(
                    spec.local_name.clone(),
                    spec.description.clone(),
                    spec.parameters.clone(),
                    SHARED,
                    json!({"asOf": "date", "rows": [{"value": "any"}]}),
                    Box::new(move |ctx, args| {
                        let source_id = source_id.clone();
                        let remote_name = remote_name.clone();
                        Box::pin(async move {
                            ctx.sources
                                .run_mcp(&source_id, &remote_name, args, ctx.epoch)
                                .await
                        })
                    }),
                )
            })
            .collect();
        ConnectionSource {
            id: self.id.clone(),
            name: self.name.clone(),
            kind: "mcp",
            external: self.external,
            probe,
            summary: if self.external {
                "远程 MCP 只读数据源 · Streamable HTTP"
            } else {
                "本机 MCP 只读数据源 · Streamable HTTP"
            },
            tools,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn url_and_auth_validation_enforces_transport_and_ssrf_rules() {
        assert!(serde_json::from_value::<McpInput>(json!({
            "name":"Quotes","url":"https://example.org/mcp","authValue":"unexpected"
        }))
        .is_err());
        for bad in [
            "",
            "http://example.com/mcp",
            "ws://example.com/mcp",
            "https://user:pass@example.com/mcp",
            "https://10.0.0.1/mcp",
            "https://192.168.1.10/mcp",
            "https://service.local/mcp",
            "https://example.com/mcp#frag",
        ] {
            assert!(validate_mcp_url(bad).is_err(), "expected error for {bad}");
        }
        let (remote, ext) = validate_mcp_url("https://mcp.example.com/v1/mcp").unwrap();
        assert_eq!(remote.scheme(), "https");
        assert!(ext);

        let (local, ext_local) = validate_mcp_url("http://127.0.0.1:8787/mcp").unwrap();
        assert_eq!(local.port(), Some(8787));
        assert!(!ext_local);

        let (hdr, val) = validate_auth("", "secret-token").unwrap();
        assert_eq!(hdr, "Authorization");
        assert_eq!(val, "Bearer secret-token");
        assert!(validate_auth("Host", "evil").is_err());
        assert!(validate_auth("X-API-Key", "bad\r\nheader").is_err());
    }

    #[test]
    fn read_only_filter_blocks_mutating_and_destructive_tools() {
        assert!(is_read_only_tool(&json!({
            "name": "get_quote",
            "annotations": {"readOnlyHint": true}
        })));
        assert!(!is_read_only_tool(&json!({"name": "search_filings"})));
        assert!(!is_read_only_tool(
            &json!({"name":"place_order","annotations":{"readOnlyHint":true}})
        ));
        assert!(!is_read_only_tool(&json!({
            "name": "get_quote",
            "annotations": {"destructiveHint": true}
        })));
        assert!(!is_read_only_tool(&json!({
            "name": "sync_portfolio",
            "annotations": {"readOnlyHint": false}
        })));
        assert!(!is_read_only_tool(&json!({"name": "place_order"})));
        assert!(!is_read_only_tool(&json!({"name": "delete_note"})));
        assert!(!is_read_only_tool(&json!({"name": "write_file"})));
    }

    #[test]
    fn sse_and_result_normalizers_handle_structured_json_and_text() {
        let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[]}}\n\n";
        let parsed = parse_sse_rpc_response(sse, 2).unwrap();
        assert_eq!(parsed["id"], 2);

        let structured = normalize_mcp_result(
            json!({"structuredContent": {"rows": [{"symbol": "NVDA", "pe": 42.5}]}}),
            "2026-12-25",
        )
        .unwrap();
        assert_eq!(structured["rows"][0]["symbol"], "NVDA");
        assert_eq!(structured["columns"], json!(["pe", "symbol"]));

        let json_text = normalize_mcp_result(
            json!({"content": [{"type": "text", "text": "[{\"date\":\"2026-12-24\",\"close\":140.2}]"}]}),
            "2026-12-25",
        )
        .unwrap();
        assert_eq!(json_text["rows"][0]["close"], 140.2);

        let plain = normalize_mcp_result(
            json!({"content": [{"type": "text", "text": "Plain summary"}]}),
            "2026-12-25",
        )
        .unwrap();
        assert_eq!(plain["rows"][0]["text"], "Plain summary");

        assert!(normalize_mcp_result(
            json!({"isError": true, "content": [{"type": "text", "text": "bad ticker"}]}),
            "2026-12-25",
        )
        .unwrap_err()
        .contains("bad ticker"));
    }

    #[tokio::test]
    async fn loopback_streamable_http_mcp_connect_discover_and_query_end_to_end() {
        let listener = match TcpListener::bind("127.0.0.1:0").await {
            Ok(l) => l,
            Err(_) => return,
        };
        let addr = listener.local_addr().unwrap();
        let list_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let tool_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let list_counter = list_calls.clone();
        let tool_counter = tool_calls.clone();
        let server = tokio::spawn(async move {
            for _ in 0..24 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let list_counter = list_counter.clone();
                let tool_counter = tool_counter.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 16384];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    let req_text = String::from_utf8_lossy(&buf[..n]);
                    assert!(
                        req_text
                            .to_ascii_lowercase()
                            .contains("authorization: bearer test-secret"),
                        "missing auth header in: {req_text}"
                    );
                    let body_str = req_text.split("\r\n\r\n").nth(1).unwrap_or("");
                    let rpc: Value = serde_json::from_str(body_str).unwrap_or(Value::Null);
                    let id = rpc["id"].clone();
                    let (content_type, resp_body) = match rpc["method"].as_str() {
                        Some("initialize") => (
                            "application/json",
                            json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {
                                    "protocolVersion": "2025-03-26",
                                    "capabilities": {"tools": {}},
                                    "serverInfo": {"name": "mock-finance-mcp", "version": "1.0"}
                                }
                            })
                            .to_string(),
                        ),
                        Some("notifications/initialized") => {
                            let _ = stream
                                .write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                .await;
                            return;
                        }
                        Some("tools/list") => {
                            list_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            (
                                "text/event-stream",
                                format!(
                                    "event: message\ndata: {}\n\n",
                                    json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "result": {
                                            "tools": [
                                                {
                                                    "name": "get_ohlc",
                                                    "description": "Fetch OHLC bars",
                                                    "annotations": {"readOnlyHint": true},
                                                    "inputSchema": {
                                                        "type": "object",
                                                        "properties": {"symbol": {"type": "string"}}
                                                    }
                                                },
                                                {
                                                    "name": "place_order",
                                                    "description": "Dangerous trade",
                                                    "annotations": {"destructiveHint": true},
                                                    "inputSchema": {"type": "object"}
                                                }
                                            ]
                                        }
                                    })
                                ),
                            )
                        }
                        Some("tools/call") => {
                            tool_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            (
                                "application/json",
                                json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "content": [{
                                            "type": "text",
                                            "text": "[{\"date\":\"2026-12-24\",\"open\":135.0,\"high\":141.0,\"low\":134.5,\"close\":140.2,\"volume\":1200000}]"
                                        }]
                                    }
                                })
                                .to_string(),
                            )
                        }
                        _ => (
                            "application/json",
                            json!({"jsonrpc":"2.0","id":id,"result":{}}).to_string(),
                        ),
                    };
                    let raw = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nMcp-Session-Id: sess-1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(raw.as_bytes()).await;
                });
            }
        });

        let db = crate::store::open(std::path::Path::new(":memory:")).unwrap();
        let sources = Sources::new(false);
        let env_file = sources.connection_dir.join("connection.env");
        let config =
            format!("TRADAY_MCP_LOCAL_URL=http://{addr}/mcp\nTRADAY_MCP_LOCAL_TOKEN=test-secret\n");
        std::fs::write(&env_file, &config).unwrap();
        let catalog = sources
            .connect_mcp(
                &db,
                0,
                McpInput {
                    name: "本地行情 MCP".into(),
                    url: format!("http://{addr}/mcp"),
                    auth_header: String::new(),
                },
            )
            .await
            .unwrap();
        // Credentials must never leak to catalog()
        assert!(!catalog.to_string().contains("test-secret"));
        let entry = catalog["available"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["type"] == "mcp")
            .unwrap();
        assert_eq!(entry["name"], "本地行情 MCP");
        assert_eq!(entry["external"], false);
        assert_eq!(entry["mcp"]["authConfigured"], true);
        // Only the read-only candidate is listed for review. Nothing is authorized yet.
        let mcp_tools = entry["mcp"]["tools"].as_array().unwrap();
        assert_eq!(mcp_tools.len(), 1);
        assert_eq!(mcp_tools[0]["remoteName"], "get_ohlc");

        let conn_id = entry["id"].as_str().unwrap();
        let local_tool = mcp_tools[0]["name"].as_str().unwrap();
        assert!(catalog["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["name"] != local_tool));
        assert!(!serde_json::to_string(&db.data_plane().unwrap())
            .unwrap()
            .contains("test-secret"));
        assert!(sources
            .authorize_mcp(&db, 1, conn_id, vec!["unknown".into()])
            .is_err());
        sources
            .authorize_mcp(&db, 1, conn_id, vec![local_tool.into()])
            .unwrap();
        let mut stored = db.data_plane().unwrap().mcps.pop().unwrap();
        let mut changed = stored.tools.clone();
        changed[0].parameters = json!({"type":"object","required":["new"]});
        stored.refresh(changed);
        assert!(stored.approved.is_empty());
        let res = sources
            .run(
                Caller::Dashboard,
                local_tool,
                json!({"connection": conn_id, "symbol": "NVDA"}),
                "",
                2,
            )
            .await
            .unwrap();
        assert_eq!(res["provider"], "本地行情 MCP");
        assert_eq!(res["rows"][0]["close"], 140.2);
        assert_eq!(res["rows"][0]["volume"], 1200000);
        assert_eq!(tool_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        let lists_after_first = list_calls.load(std::sync::atomic::Ordering::SeqCst);

        // Identical query within cache TTL serves cached result with zero MCP network calls.
        let cached = sources
            .run(
                Caller::Dashboard,
                local_tool,
                json!({"connection": conn_id, "symbol": "NVDA"}),
                "",
                2,
            )
            .await
            .unwrap();
        assert_eq!(cached, res);
        assert_eq!(tool_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(
            list_calls.load(std::sync::atomic::Ordering::SeqCst),
            lists_after_first
        );

        // Different arguments hit tools/call but reuse the verified tools/list within TTL.
        let other = sources
            .run(
                Caller::Dashboard,
                local_tool,
                json!({"connection": conn_id, "symbol": "AAPL"}),
                "",
                2,
            )
            .await
            .unwrap();
        assert_eq!(other["rows"][0]["close"], 140.2);
        assert_eq!(tool_calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(
            list_calls.load(std::sync::atomic::Ordering::SeqCst),
            lists_after_first
        );

        sources
            .set_source(&db, 2, conn_id.to_owned(), None)
            .unwrap();
        assert_eq!(std::fs::read_to_string(&env_file).unwrap(), config);
        assert!(db.data_plane().unwrap().mcps.is_empty());
        server.abort();
    }
}
