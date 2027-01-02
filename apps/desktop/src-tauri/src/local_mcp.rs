//! Optional persistent loopback-only Streamable HTTP MCP server exposing Traday's
//! local research workspace (journal, methods, portfolio, warehouse SQL, indicators, macro)
//! in strict **read-only** mode to external local agents (Codex CLI, Claude Code, Cursor).
//!
//! Security guarantees:
//! - Strictly bound to `127.0.0.1` (never `0.0.0.0`).
//! - Rejects any request carrying an `Origin` header (`403 Forbidden`) to prevent browser CSRF/XSS.
//! - Validates `Host` strictly against loopback hosts (`127.0.0.1`, `localhost`, `[::1]`).
//! - Requires a high-entropy per-session Bearer token stored strictly in Rust memory (never persisted
//!   to SQLite/disk or logged) and checked in constant time.
//! - Exposes an explicit read-only tool allowlist; mutating/proposing/trading tools are unreachable.
use crate::{model::Result, sources::Sources, store::Store, tools::Caller};
use bytes::Bytes;
use http::{header, HeaderValue, Method, Request, Response, StatusCode};
use http_body_util::{combinators::BoxBody, BodyExt, Full};
use hyper::{body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use rmcp::{
    handler::server::ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::{RequestContext, RoleServer},
    transport::streamable_http_server::{
        session::never::NeverSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    },
    ErrorData as McpError,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    convert::Infallible,
    future::Future,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const SERVER_NAME: &str = "traday-local";
const MAX_BODY_BYTES: usize = 524_288;

/// Explicit read-only source tools allowed over the persistent loopback MCP interface.
/// Mutating / proposing / syncing / script-creation / external-write tools are never exposed here.
pub(crate) const READ_ONLY_SOURCE_TOOLS: &[&str] = &[
    "list_connections",
    "sqlite_tables",
    "sqlite_query",
    "journal_entries",
    "entity_links",
    "portfolio_holdings",
    "portfolio_snapshots",
    "portfolio_risk",
    "portfolio_rebalance_check",
    "portfolio_plan_diff",
    "price_history",
    "market",
    "stock_indicators",
    "reports",
    "sec_filings_list",
    "sec_company_facts",
    "sec_insider_trades",
    "company_financials",
    "macro_series",
    "macro_snapshot",
    "treasury_data",
    "macro_sentiment",
    "macro_inflation_labor",
    "finnhub_metrics",
    "earnings_calendar",
    "analyst_ratings",
];

/// Direct read-only workspace tools served directly from `Store` / `Warehouse`.
#[cfg(test)]
const WORKSPACE_READ_TOOLS: &[&str] = &["read_research_methods", "list_portfolio_plans"];

#[derive(Clone, Debug, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct LocalMcpStatus {
    pub running: bool,
    pub url: Option<String>,
    pub port: Option<u16>,
    pub read_only: bool,
    pub tool_count: usize,
    pub tool_names: Vec<String>,
}

struct RunningServer {
    port: u16,
    url: String,
    token: String,
    sources: Arc<Sources>,
    startup_epoch: u64,
    startup_allowed: Arc<BTreeSet<String>>,
    shutdown: CancellationToken,
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

#[derive(Default)]
pub struct LocalMcpManager {
    inner: Mutex<Option<RunningServer>>,
}

impl LocalMcpManager {
    pub fn status(&self) -> LocalMcpStatus {
        let mut guard = self.inner.lock().unwrap();
        if let Some(srv) = guard.as_ref() {
            if srv.sources.epoch() != srv.startup_epoch {
                // Permission epoch changed since startup; fail closed and tear down the server.
                *guard = None;
            }
        }
        match guard.as_ref() {
            Some(srv) => {
                let tool_names: Vec<String> =
                    build_read_only_tools(&srv.sources, srv.startup_epoch, &srv.startup_allowed)
                        .into_iter()
                        .map(|t| t.name.to_string())
                        .collect();
                LocalMcpStatus {
                    running: true,
                    url: Some(srv.url.clone()),
                    port: Some(srv.port),
                    read_only: true,
                    tool_count: tool_names.len(),
                    tool_names,
                }
            }
            None => LocalMcpStatus {
                running: false,
                url: None,
                port: None,
                read_only: true,
                tool_count: 0,
                tool_names: Vec::new(),
            },
        }
    }

    pub async fn start(
        &self,
        sources: Arc<Sources>,
        store: Store,
        port: Option<u16>,
    ) -> Result<LocalMcpStatus> {
        if let Some(p) = port {
            if p != 0 && p < 1024 {
                return Err("error.localMcpPortInvalid".into());
            }
        }
        // Stop any previous server first so the requested port is freed cleanly.
        {
            let mut guard = self.inner.lock().unwrap();
            *guard = None;
        }

        let bind_port = port.unwrap_or(0);
        let listener = TcpListener::bind(("127.0.0.1", bind_port))
            .await
            .map_err(|_| "error.localMcpBindFailed")?;
        let actual_port = listener
            .local_addr()
            .map_err(|_| "error.localMcpBindFailed")?
            .port();
        let token = format!("{}-{}", Uuid::new_v4(), Uuid::new_v4());
        let expected_auth = Arc::new(format!("Bearer {token}"));
        let shutdown = CancellationToken::new();

        // Pin the authorization epoch and read-only tool snapshot at startup.
        // Any subsequent permission change bumps `sources.epoch()`, causing all
        // shared and source-specific queries (`sqlite_tables`, `sqlite_query`,
        // `journal_entries`, `entity_links`, etc.) to fail closed until restarted.
        let startup_epoch = sources.epoch();
        let startup_allowed = Arc::new(snapshot_initial_allowed_tools(&sources, startup_epoch));

        let handler = LocalReadOnlyMcpHandler {
            sources: sources.clone(),
            store: store.clone(),
            startup_epoch,
            startup_allowed: startup_allowed.clone(),
        };
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_max_request_body_bytes(MAX_BODY_BYTES)
            .with_cancellation_token(shutdown.clone());
        let mcp_service = Arc::new(StreamableHttpService::new(
            move || Ok(handler.clone()),
            Arc::new(NeverSessionManager::default()),
            config,
        ));

        let loop_ct = shutdown.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = loop_ct.cancelled() => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break };
                        let expected_auth = expected_auth.clone();
                        let mcp_service = mcp_service.clone();
                        tokio::spawn(async move {
                            let io = TokioIo::new(stream);
                            let svc = service_fn(move |req| {
                                let expected_auth = expected_auth.clone();
                                let mcp_service = mcp_service.clone();
                                async move {
                                    Ok::<_, Infallible>(
                                        handle_loopback_request(
                                            req,
                                            actual_port,
                                            &expected_auth,
                                            &mcp_service,
                                        )
                                        .await,
                                    )
                                }
                            });
                            let _ = http1::Builder::new()
                                .keep_alive(false)
                                .serve_connection(io, svc)
                                .await;
                        });
                    }
                }
            }
        });

        let url = format!("http://127.0.0.1:{actual_port}/mcp");
        let mut guard = self.inner.lock().unwrap();
        *guard = Some(RunningServer {
            port: actual_port,
            url,
            token,
            sources,
            startup_epoch,
            startup_allowed,
            shutdown,
        });
        drop(guard);
        Ok(self.status())
    }

    pub fn stop(&self) -> LocalMcpStatus {
        let mut guard = self.inner.lock().unwrap();
        *guard = None;
        drop(guard);
        self.status()
    }

    #[cfg(test)]
    pub fn client_config(&self, client: &str) -> Result<String> {
        let mut guard = self.inner.lock().unwrap();
        if let Some(srv) = guard.as_ref() {
            if srv.sources.epoch() != srv.startup_epoch {
                *guard = None;
            }
        }
        let Some(srv) = guard.as_ref() else {
            return Err("error.localMcpNotRunning".into());
        };
        format_client_config(client, &srv.url, &srv.token)
    }

    /// Formats the client snippet and writes it directly to the host clipboard so
    /// the ephemeral Bearer token never crosses IPC into the WebView.
    pub fn copy_client_config(&self, client: &str) -> Result<()> {
        let snippet = {
            let mut guard = self.inner.lock().unwrap();
            if let Some(srv) = guard.as_ref() {
                if srv.sources.epoch() != srv.startup_epoch {
                    *guard = None;
                }
            }
            let Some(srv) = guard.as_ref() else {
                return Err("error.localMcpNotRunning".into());
            };
            format_client_config(client, &srv.url, &srv.token)?
        };
        write_system_clipboard(&snippet)
    }
}

#[cfg(target_os = "macos")]
fn write_system_clipboard(text: &str) -> Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new("/usr/bin/pbcopy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "error.localMcpConfigFailed")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|_| "error.localMcpConfigFailed")?;
    }
    let status = child.wait().map_err(|_| "error.localMcpConfigFailed")?;
    if status.success() {
        Ok(())
    } else {
        Err("error.localMcpConfigFailed".into())
    }
}

#[cfg(not(target_os = "macos"))]
fn write_system_clipboard(_text: &str) -> Result<()> {
    Err("error.localMcpConfigFailed".into())
}

pub(crate) fn format_client_config(client: &str, url: &str, token: &str) -> Result<String> {
    match client.trim().to_ascii_lowercase().as_str() {
        "claude" => Ok(format!(
            "claude mcp add --transport http {SERVER_NAME} {url} --header \"Authorization: Bearer {token}\""
        )),
        "codex" => Ok(format!(
            "[mcp_servers.traday_local]\nurl = \"{url}\"\nhttp_headers = {{ Authorization = \"Bearer {token}\" }}"
        )),
        "cursor" => {
            let doc = json!({
                "mcpServers": {
                    SERVER_NAME: {
                        "url": url,
                        "headers": {
                            "Authorization": format!("Bearer {token}")
                        }
                    }
                }
            });
            serde_json::to_string_pretty(&doc).map_err(|_| "error.localMcpConfigFailed".into())
        }
        "http" => Ok(format!(
            "Endpoint: {url}\nAuthorization: Bearer {token}"
        )),
        _ => Err("error.localMcpUnsupportedClient".into()),
    }
}

fn snapshot_initial_allowed_tools(sources: &Sources, startup_epoch: u64) -> BTreeSet<String> {
    let mut allowed = BTreeSet::new();
    if let Ok(specs) = sources.descriptors(Caller::Agent, startup_epoch) {
        if let Some(arr) = specs.as_array() {
            for desc in arr {
                if let Some(name) = desc["name"].as_str() {
                    if READ_ONLY_SOURCE_TOOLS.contains(&name) {
                        allowed.insert(name.to_owned());
                    }
                }
            }
        }
    }
    allowed.insert("read_research_methods".to_owned());
    if sources
        .source_enabled("portfolio", startup_epoch)
        .unwrap_or(false)
    {
        allowed.insert("list_portfolio_plans".to_owned());
    }
    allowed
}

fn build_read_only_tools(
    sources: &Sources,
    startup_epoch: u64,
    startup_allowed: &BTreeSet<String>,
) -> Vec<Tool> {
    if sources.epoch() != startup_epoch {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Ok(specs) = sources.descriptors(Caller::Agent, startup_epoch) {
        if let Some(arr) = specs.as_array() {
            for desc in arr {
                let Some(name) = desc["name"].as_str() else {
                    continue;
                };
                if !READ_ONLY_SOURCE_TOOLS.contains(&name) || !startup_allowed.contains(name) {
                    continue;
                }
                let mcp_val = json!({
                    "name": name,
                    "description": desc["description"].as_str().unwrap_or(""),
                    "inputSchema": desc["parameters"],
                });
                if let Ok(tool) = serde_json::from_value::<Tool>(mcp_val) {
                    out.push(tool);
                }
            }
        }
    }
    if startup_allowed.contains("read_research_methods") {
        let spec = crate::tools::context::read_research_methods_spec();
        if let Ok(tool) = serde_json::from_value::<Tool>(spec.to_mcp_value()) {
            out.push(tool);
        }
    }
    if startup_allowed.contains("list_portfolio_plans")
        && sources
            .source_enabled("portfolio", startup_epoch)
            .unwrap_or(false)
    {
        let spec = crate::tools::ToolSpec::agent::<ListPlansArgs>(
            "list_portfolio_plans",
            "只读列出已保存的版本化目标组合方案（含目标权重、现金下限、策略检查状态与 EWMA 波动率）。",
        );
        if let Ok(tool) = serde_json::from_value::<Tool>(spec.to_mcp_value()) {
            out.push(tool);
        }
    }
    out
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListPlansArgs {
    #[serde(default)]
    account_scope: Option<String>,
}

#[derive(Clone)]
struct LocalReadOnlyMcpHandler {
    sources: Arc<Sources>,
    store: Store,
    startup_epoch: u64,
    startup_allowed: Arc<BTreeSet<String>>,
}

impl ServerHandler for LocalReadOnlyMcpHandler {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(SERVER_NAME, "0.1.0"))
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = std::result::Result<ListToolsResult, McpError>> + Send + '_ {
        let tools = build_read_only_tools(&self.sources, self.startup_epoch, &self.startup_allowed);
        std::future::ready(Ok(ListToolsResult::with_all_items(tools)))
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = std::result::Result<CallToolResponse, McpError>> + Send + '_ {
        let sources = self.sources.clone();
        let store = self.store.clone();
        let startup_epoch = self.startup_epoch;
        let startup_allowed = self.startup_allowed.clone();
        async move {
            let name = request.name.into_owned();
            let args = request
                .arguments
                .map(Value::Object)
                .unwrap_or_else(|| json!({}));

            let err_resp = |msg: String| {
                CallToolResponse::from(CallToolResult::error(vec![ContentBlock::text(
                    json!({"error": msg}).to_string(),
                )]))
            };
            let ok_resp = |data: Value| {
                let mut res = CallToolResult::success(vec![ContentBlock::text(data.to_string())]);
                if data.is_object() {
                    res.structured_content = Some(data);
                }
                CallToolResponse::from(res)
            };

            if sources.epoch() != startup_epoch {
                return Ok(err_resp(
                    "Data source permissions changed since local MCP started; restart the local MCP server in Traday Settings".into(),
                ));
            }

            let live_names: BTreeSet<String> =
                build_read_only_tools(&sources, startup_epoch, &startup_allowed)
                    .into_iter()
                    .map(|t| t.name.to_string())
                    .collect();
            if !live_names.contains(&name) {
                return Ok(err_resp(format!(
                    "Tool '{name}' is not allowed or currently disabled in read-only local MCP mode"
                )));
            }

            if name == "read_research_methods" {
                return match crate::methods::read_enabled_methods_page(&store, args) {
                    Ok(page) => Ok(ok_resp(page)),
                    Err(e) => Ok(err_resp(e)),
                };
            }

            if name == "list_portfolio_plans" {
                match sources.source_enabled("portfolio", startup_epoch) {
                    Ok(true) => {}
                    Ok(false) => {
                        return Ok(err_resp(
                            "Portfolio data source is currently disabled".into(),
                        ));
                    }
                    Err(e) => return Ok(err_resp(e)),
                }
                let parsed: std::result::Result<ListPlansArgs, _> =
                    crate::tools::parse_validated(args);
                return match parsed {
                    Ok(a) => match crate::portfolio::list_portfolio_plans(
                        &sources.warehouse,
                        a.account_scope.as_deref(),
                    ) {
                        Ok(plans) => Ok(ok_resp(json!({"plans": plans}))),
                        Err(e) => Ok(err_resp(e)),
                    },
                    Err(e) => Ok(err_resp(e)),
                };
            }

            match sources
                .run(Caller::Agent, &name, args, "", startup_epoch)
                .await
            {
                Ok(data) => Ok(ok_resp(data)),
                Err(e) => Ok(err_resp(e)),
            }
        }
    }
}

pub(crate) fn is_allowed_loopback_host(host: &str, expected_port: u16) -> bool {
    let trimmed = host.trim().to_ascii_lowercase();
    let with_port = |base: &str| format!("{base}:{expected_port}");
    trimmed == "127.0.0.1"
        || trimmed == with_port("127.0.0.1")
        || trimmed == "localhost"
        || trimmed == with_port("localhost")
        || trimmed == "[::1]"
        || trimmed == with_port("[::1]")
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn handle_loopback_request(
    mut req: Request<Incoming>,
    expected_port: u16,
    expected_auth: &str,
    mcp_service: &StreamableHttpService<LocalReadOnlyMcpHandler, NeverSessionManager>,
) -> Response<BoxBody<Bytes, Infallible>> {
    // Reject any browser Origin header to defeat cross-origin / DNS-rebinding requests.
    if req.headers().contains_key(header::ORIGIN) {
        return Response::builder()
            .status(StatusCode::FORBIDDEN)
            .body(Full::new(Bytes::from_static(b"Origin header is not allowed")).boxed())
            .unwrap();
    }
    let host_ok = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|h| is_allowed_loopback_host(h, expected_port));
    if !host_ok {
        return Response::builder()
            .status(StatusCode::FORBIDDEN)
            .body(Full::new(Bytes::from_static(b"Invalid Host header")).boxed())
            .unwrap();
    }
    let auth_ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| constant_time_eq(v.as_bytes(), expected_auth.as_bytes()));
    if !auth_ok {
        return Response::builder()
            .status(StatusCode::UNAUTHORIZED)
            .body(Full::new(Bytes::new()).boxed())
            .unwrap();
    }
    if *req.method() == Method::POST {
        let accepts_both = req
            .headers()
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("application/json") && v.contains("text/event-stream"));
        if !accepts_both {
            req.headers_mut().insert(
                header::ACCEPT,
                HeaderValue::from_static("application/json, text/event-stream"),
            );
        }
    }
    mcp_service.handle(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn host_validation_constant_time_eq_and_read_only_allowlist() {
        assert!(is_allowed_loopback_host("127.0.0.1:43123", 43123));
        assert!(is_allowed_loopback_host("localhost:43123", 43123));
        assert!(is_allowed_loopback_host("[::1]:43123", 43123));
        assert!(!is_allowed_loopback_host("evil.example.com:43123", 43123));
        assert!(!is_allowed_loopback_host("127.0.0.1:9999", 43123));

        assert!(constant_time_eq(b"Bearer abc", b"Bearer abc"));
        assert!(!constant_time_eq(b"Bearer abc", b"Bearer abd"));
        assert!(!constant_time_eq(b"Bearer abc", b"Bearer ab"));

        for forbidden in [
            "sync_portfolio",
            "propose_portfolio_plan",
            "save_company_financials",
            "propose_journal_entry",
            "propose_journal_day",
            "propose_method",
            "traday_present",
            "openui_create_script",
        ] {
            assert!(!READ_ONLY_SOURCE_TOOLS.contains(&forbidden));
            assert!(!WORKSPACE_READ_TOOLS.contains(&forbidden));
        }

        let claude = format_client_config("claude", "http://127.0.0.1:4321/mcp", "tok").unwrap();
        assert!(claude.contains("claude mcp add --transport http"));
        let codex = format_client_config("codex", "http://127.0.0.1:4321/mcp", "tok").unwrap();
        assert!(codex.contains("[mcp_servers.traday_local]"));
        let cursor = format_client_config("cursor", "http://127.0.0.1:4321/mcp", "tok").unwrap();
        assert!(cursor.contains("traday-local"));
        assert!(format_client_config("unknown", "http://127.0.0.1:4321/mcp", "tok").is_err());
    }

    #[tokio::test]
    async fn loopback_local_mcp_enforces_origin_auth_and_read_only_tools() {
        let store = crate::store::open(Path::new(":memory:")).unwrap();
        // Save an enabled research rule containing a private source quote that MUST be redacted.
        let rule: crate::methods::Method = serde_json::from_value(json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "revision": 0,
            "kind": "rule",
            "title": "Margin discipline",
            "body": "Avoid shrinking gross margin.",
            "group": "",
            "tags": [],
            "scope": "",
            "quote": "PRIVATE USER QUOTE MUST NOT LEAK",
            "enabled": true,
            "updatedAt": ""
        }))
        .unwrap();
        store.change_method(rule, false).unwrap();

        // Seed a portfolio_plan -> journal_entry link containing target weights in `note`, plus a
        // normal journal_entry -> method link so we can verify entity_links authorization filtering.
        store
            .create_entity_link(crate::links::CreateEntityLinkInput {
                from_kind: crate::links::EntityKind::PortfolioPlan,
                from_id: "plan-1".into(),
                from_rev: 1,
                to_kind: crate::links::EntityKind::JournalEntry,
                to_id: "je-aapl".into(),
                to_rev: 1,
                relation: crate::links::LinkRelation::BacksAllocation,
                note: "SECRET PORTFOLIO TARGET AAPL 35%".into(),
            })
            .unwrap();
        store
            .create_entity_link(crate::links::CreateEntityLinkInput {
                from_kind: crate::links::EntityKind::JournalEntry,
                from_id: "je-aapl".into(),
                from_rev: 1,
                to_kind: crate::links::EntityKind::Method,
                to_id: "method-1".into(),
                to_rev: 1,
                relation: crate::links::LinkRelation::AppliesMethod,
                note: "public thesis link".into(),
            })
            .unwrap();

        let sources = Arc::new(Sources::new(true).with_store(store.clone()));
        // Seed an AAPL journal entry plus cached SEC, financials, and Yahoo daily price rows
        // after its session date so we can verify disabled sources never leak via journal_entries.
        let entry: crate::journal::JournalEntry = serde_json::from_value(json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "revision": 0,
            "symbol": "AAPL",
            "sessionDate": "2026-01-10",
            "stance": "holding",
            "anchorPrice": 100.0,
            "anchorObservedAt": "2026-01-10T21:00:00Z",
            "summary": "Core holding",
            "invalidation": "",
            "tags": [],
            "claims": [],
            "updatedAt": ""
        }))
        .unwrap();
        store.save_journal_entry(entry, false).unwrap();
        sources
            .warehouse
            .with(|c| {
                c.execute(
                    "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source)
                     VALUES('AAPL','2026-02-01',130.0,'2026-02-01T21:00:00Z','yahoo')",
                    [],
                )?;
                c.execute(
                    "INSERT INTO _sec_submissions(symbol,accession,form,filed_date,report_date,primary_document,items,description,doc_url,observed_at)
                     VALUES('AAPL','0001-26-0009','10-Q','2026-02-05','2025-12-31','doc.htm','','Q1','https://www.sec.gov/doc.htm','2026-02-05T00:00:00Z')",
                    [],
                )?;
                c.execute(
                    "INSERT INTO _company_financials(symbol,fiscal_year,fiscal_period,basis,period_end,filed_date,currency,form,accession,source_url,source_type,reported_by,verification,notes,batch_id,observed_at)
                     VALUES('AAPL',2026,'Q1','GAAP','2025-12-31','2026-02-06','USD','10-Q','0001-26-0009','https://www.sec.gov/doc.htm','sec_filing','test','sec_matched','','b1','2026-02-06T00:00:00Z')",
                    [],
                )
            })
            .unwrap();
        // Disable `fred` BEFORE startup to verify enabling it later never silently expands access.
        let ep0 = sources.epoch();
        sources
            .set_source(&store, ep0, "fred".into(), Some(false))
            .unwrap();

        let mgr = LocalMcpManager::default();
        let status = mgr
            .start(sources.clone(), store.clone(), Some(0))
            .await
            .unwrap();
        assert!(status.running);
        assert!(status.read_only);
        assert!(status.tool_count > 10);
        let url = status.url.unwrap();
        let cfg = mgr.client_config("http").unwrap();
        let token = cfg
            .lines()
            .find_map(|l| l.strip_prefix("Authorization: Bearer "))
            .unwrap()
            .to_owned();

        let client = reqwest::Client::builder().no_proxy().build().unwrap();

        // 1. Cross-origin browser request rejected with 403 even with valid token.
        let origin_resp = client
            .post(&url)
            .bearer_auth(&token)
            .header("Origin", "https://evil.example.com")
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
            .send()
            .await
            .unwrap();
        assert_eq!(origin_resp.status(), reqwest::StatusCode::FORBIDDEN);

        // 2. Missing bearer token rejected with 401.
        let unauth = client
            .post(&url)
            .json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

        // 3. Valid bearer token lists read-only tools matching live status count and excludes mutating tools.
        let listed: Value = client
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let names: Vec<&str> = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert_eq!(names.len(), status.tool_count);
        assert!(names.contains(&"read_research_methods"));
        assert!(names.contains(&"journal_entries"));
        assert!(names.contains(&"list_portfolio_plans"));
        assert!(!names.contains(&"macro_snapshot"));
        assert!(!names.contains(&"propose_journal_entry"));
        assert!(!names.contains(&"sync_portfolio"));

        // 4. Attempting to call a forbidden write tool returns an MCP error.
        let denied: Value = client
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"sync_portfolio","arguments":{}}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(denied["result"]["isError"], true);

        // 5. read_research_methods redacts private `quote` and respects pagination args.
        let ok: Value = client
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"read_research_methods","arguments":{"offset":0}}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ok["result"]["isError"], false);
        let methods_arr = ok["result"]["structuredContent"]["methods"]
            .as_array()
            .unwrap();
        assert_eq!(methods_arr.len(), 1);
        assert!(methods_arr[0].get("quote").is_none());
        assert!(!ok.to_string().contains("PRIVATE USER QUOTE"));

        // 5b. With `portfolio` enabled at startup, entity_links includes the portfolio_plan link.
        let links_enabled: Value = client
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({"jsonrpc":"2.0","id":51,"method":"tools/call","params":{"name":"entity_links","arguments":{"connection":"journal"}}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            links_enabled["result"]["isError"], false,
            "links_enabled={links_enabled}"
        );
        assert!(links_enabled
            .to_string()
            .contains("SECRET PORTFOLIO TARGET AAPL 35%"));

        // 5c. With sec/financials/yahoo enabled at startup, journal_entries includes live_price,
        //     new_filing, and price_move.
        let journal_enabled: Value = client
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({"jsonrpc":"2.0","id":52,"method":"tools/call","params":{"name":"journal_entries","arguments":{"connection":"journal","symbol":"AAPL"}}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            journal_enabled["result"]["isError"], false,
            "journal_enabled={journal_enabled}"
        );
        let j_en_rows = journal_enabled["result"]["structuredContent"]["rows"]
            .as_array()
            .unwrap();
        assert_eq!(j_en_rows.len(), 1);
        assert_eq!(j_en_rows[0]["live_price"], 130.0);
        let en_reasons: Vec<&str> = j_en_rows[0]["stale_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(en_reasons.contains(&"new_filing"));
        assert!(en_reasons.contains(&"price_move"));

        // 6. Enabling `fred` after startup bumps the permission epoch and MUST fail closed across
        //    shared query tools (`sqlite_tables`, `sqlite_query`, `journal_entries`, `macro_snapshot`),
        //    preventing silent scope expansion.
        let ep1 = sources.epoch();
        sources
            .set_source(&store, ep1, "fred".into(), Some(true))
            .unwrap();
        for (req_id, tool_name, arguments) in [
            (60, "sqlite_tables", json!({"connection":"warehouse"})),
            (
                61,
                "sqlite_query",
                json!({"connection":"warehouse","sql":"SELECT COUNT(*) AS n FROM macro_series"}),
            ),
            (62, "macro_snapshot", json!({"connection":"fred"})),
            (63, "journal_entries", json!({"connection":"journal"})),
            (64, "list_portfolio_plans", json!({})),
        ] {
            let denied: Value = client
                .post(&url)
                .bearer_auth(&token)
                .json(&json!({"jsonrpc":"2.0","id":req_id,"method":"tools/call","params":{"name":tool_name,"arguments":arguments}}))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(
                denied["result"]["isError"], true,
                "tool {tool_name} must fail closed after permission epoch changed"
            );
        }
        // Status auto-stops on permission epoch drift.
        assert!(!mgr.status().running);
        assert!(mgr.client_config("claude").is_err());

        // 7. Disable `portfolio`, `sec`, `financials`, `yahoo`, and `stooq` and restart MCP:
        //    - `list_portfolio_plans` and `portfolio_holdings` are excluded
        //    - `sqlite_tables` hides portfolio tables
        //    - `entity_links` filters out `portfolio_plan` / `backs_allocation` links
        //    - `journal_entries` does NOT leak `new_filing` / `price_move` / `live_price` from
        //      cached SEC, financials, or Yahoo tables while those providers are disabled.
        for src_id in ["portfolio", "sec", "financials", "yahoo", "stooq"] {
            let ep = sources.epoch();
            sources
                .set_source(&store, ep, src_id.into(), Some(false))
                .unwrap();
        }
        let restarted = mgr
            .start(sources.clone(), store.clone(), Some(0))
            .await
            .unwrap();
        assert!(restarted.running);
        assert!(!restarted
            .tool_names
            .contains(&"list_portfolio_plans".to_owned()));
        assert!(!restarted
            .tool_names
            .contains(&"portfolio_holdings".to_owned()));
        let url2 = restarted.url.unwrap();
        let cfg2 = mgr.client_config("http").unwrap();
        let token2 = cfg2
            .lines()
            .find_map(|l| l.strip_prefix("Authorization: Bearer "))
            .unwrap()
            .to_owned();

        let links_disabled: Value = client
            .post(&url2)
            .bearer_auth(&token2)
            .json(&json!({"jsonrpc":"2.0","id":70,"method":"tools/call","params":{"name":"entity_links","arguments":{"connection":"journal"}}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            links_disabled["result"]["isError"], false,
            "links_disabled={links_disabled}"
        );
        let link_rows = links_disabled["result"]["structuredContent"]["rows"]
            .as_array()
            .unwrap();
        assert_eq!(link_rows.len(), 1);
        assert_eq!(link_rows[0]["relation"], "applies_method");
        assert!(!links_disabled
            .to_string()
            .contains("SECRET PORTFOLIO TARGET AAPL 35%"));

        let journal_disabled: Value = client
            .post(&url2)
            .bearer_auth(&token2)
            .json(&json!({"jsonrpc":"2.0","id":72,"method":"tools/call","params":{"name":"journal_entries","arguments":{"connection":"journal","symbol":"AAPL"}}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            journal_disabled["result"]["isError"], false,
            "journal_disabled={journal_disabled}"
        );
        let j_rows = journal_disabled["result"]["structuredContent"]["rows"]
            .as_array()
            .unwrap();
        assert_eq!(j_rows.len(), 1);
        assert!(j_rows[0]["live_price"].is_null());
        assert_eq!(j_rows[0]["price_source"], "missing");
        assert!(j_rows[0]["holding_weight_pct"].is_null());
        let reasons: Vec<&str> = j_rows[0]["stale_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(
            !reasons.contains(&"new_filing"),
            "disabled sec/financials must not emit new_filing: {reasons:?}"
        );
        assert!(
            !reasons.contains(&"price_move"),
            "disabled yahoo/stooq must not emit price_move: {reasons:?}"
        );

        let tables_disabled: Value = client
            .post(&url2)
            .bearer_auth(&token2)
            .json(&json!({"jsonrpc":"2.0","id":71,"method":"tools/call","params":{"name":"sqlite_tables","arguments":{"connection":"warehouse"}}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            tables_disabled["result"]["isError"], false,
            "tables_disabled={tables_disabled}"
        );
        assert!(!tables_disabled.to_string().contains("portfolio_holdings"));

        // 8. Re-enable `portfolio` while keeping `yahoo` and `stooq` disabled, seed a holding and
        //    40 days of cached Yahoo closes, restart MCP, and confirm `portfolio_risk` returns
        //    `insufficient_data` instead of leaking analytics from disabled quote providers.
        let ep_re = sources.epoch();
        sources
            .set_source(&store, ep_re, "portfolio".into(), Some(true))
            .unwrap();
        let today_d = chrono::Utc::now().date_naive();
        sources
            .warehouse
            .with(|c| {
                c.execute(
                    "INSERT INTO _portfolio_holdings(
                        account_key,position_key,broker,account_id,symbol,underlying,name,asset_class,
                        market,currency,quantity,avg_cost,market_price,cost_basis,market_value,
                        unrealized_pnl,unrealized_pnl_pct,as_of,batch_id,observed_at
                     ) VALUES(
                        'ibkr:U1','AAPL:equity','ibkr','U1','AAPL','AAPL','Apple','equity',
                        'US','USD',10.0,100.0,130.0,1000.0,1300.0,
                        300.0,30.0,?1,'pb1','2026-02-01T00:00:00Z'
                     )",
                    [today_d.format("%Y-%m-%d").to_string()],
                )?;
                c.execute(
                    "INSERT INTO _portfolio_snapshots(
                        account_key,as_of,broker,account_id,account_name,account_type,base_currency,
                        net_liquidation,total_cash,market_value,unrealized_pnl,positions_count,
                        source_provider,notes,batch_id,observed_at
                     ) VALUES(
                        'ibkr:U1',?1,'ibkr','U1','Main','margin','USD',
                        1500.0,200.0,1300.0,300.0,1,
                        'test','','pb1','2026-02-01T00:00:00Z'
                     )",
                    [today_d.format("%Y-%m-%d").to_string()],
                )?;
                for i in 1..=45_i64 {
                    let d = (today_d - chrono::Duration::days(i))
                        .format("%Y-%m-%d")
                        .to_string();
                    let close = 100.0 + (i as f64) * 0.5 + if i % 2 == 0 { 1.0 } else { -1.0 };
                    c.execute(
                        "INSERT OR REPLACE INTO stock_daily(symbol,trade_date,close,observed_at,source)
                         VALUES('AAPL',?1,?2,'2026-02-01T00:00:00Z','yahoo')",
                        rusqlite::params![d, close],
                    )?;
                }
                Ok(())
            })
            .unwrap();

        let restarted3 = mgr
            .start(sources.clone(), store.clone(), Some(0))
            .await
            .unwrap();
        let url3 = restarted3.url.unwrap();
        let cfg3 = mgr.client_config("http").unwrap();
        let token3 = cfg3
            .lines()
            .find_map(|l| l.strip_prefix("Authorization: Bearer "))
            .unwrap()
            .to_owned();

        let risk_no_quotes: Value = client
            .post(&url3)
            .bearer_auth(&token3)
            .json(&json!({"jsonrpc":"2.0","id":80,"method":"tools/call","params":{"name":"portfolio_risk","arguments":{"connection":"portfolio"}}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            risk_no_quotes["result"]["isError"], false,
            "risk_no_quotes={risk_no_quotes}"
        );
        assert_eq!(
            risk_no_quotes["result"]["structuredContent"]["status"],
            "insufficient_data",
            "portfolio_risk must not compute volatility from disabled yahoo/stooq cached rows: {risk_no_quotes}"
        );
        assert!(risk_no_quotes["result"]["structuredContent"]["annualizedVolatilityPct"].is_null());

        let stopped = mgr.stop();
        assert!(!stopped.running);
        assert!(mgr.client_config("claude").is_err());
    }
}
