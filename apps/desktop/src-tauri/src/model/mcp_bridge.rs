//! In-process loopback Streamable HTTP MCP bridge shared by local CLI providers
//! (Antigravity ACP and Claude Code CLI). Powered by the official `rmcp` SDK
//! (`ServerHandler` + `StreamableHttpService`) behind a Bearer-token auth guard.
use super::{agent_tools::Outcome, Result};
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
use serde_json::{json, Value};
use std::{
    convert::Infallible,
    future::Future,
    sync::{Arc, Mutex as StdMutex},
};
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub(super) const MCP_SERVER_NAME: &str = "traday";
const MAX_BODY_BYTES: usize = 1_048_576;

pub(super) struct McpCall {
    pub(super) name: String,
    pub(super) args: Value,
    pub(super) reply: oneshot::Sender<Outcome>,
}

struct TurnSlot {
    tools: Vec<Tool>,
    tx: Option<mpsc::Sender<McpCall>>,
}

fn parse_mcp_tools(raw: &Value) -> Vec<Tool> {
    raw.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| serde_json::from_value::<Tool>(v.clone()).ok())
        .collect()
}

pub(super) struct TurnGuard(Arc<StdMutex<TurnSlot>>);
impl Drop for TurnGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.0.lock() {
            guard.tx = None;
        }
    }
}

#[derive(Clone)]
struct TradayMcpHandler {
    slot: Arc<StdMutex<TurnSlot>>,
}

impl ServerHandler for TradayMcpHandler {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(MCP_SERVER_NAME, "0.1.0"))
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = std::result::Result<ListToolsResult, McpError>> + Send + '_ {
        let tools = self
            .slot
            .lock()
            .ok()
            .map(|g| g.tools.clone())
            .unwrap_or_default();
        std::future::ready(Ok(ListToolsResult::with_all_items(tools)))
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = std::result::Result<CallToolResponse, McpError>> + Send + '_ {
        let slot = self.slot.clone();
        async move {
            let err_result = |msg: &str| {
                CallToolResponse::from(CallToolResult::error(vec![ContentBlock::text(
                    json!({"error": msg}).to_string(),
                )]))
            };
            let tx = slot.lock().ok().and_then(|g| g.tx.clone());
            let Some(tx) = tx else {
                return Ok(err_result("Turn has already ended"));
            };
            let args = request
                .arguments
                .map(Value::Object)
                .unwrap_or_else(|| json!({}));
            let (reply_tx, reply_rx) = oneshot::channel();
            if tx
                .send(McpCall {
                    name: request.name.into_owned(),
                    args,
                    reply: reply_tx,
                })
                .await
                .is_err()
            {
                return Ok(err_result("Turn has already ended"));
            }
            match reply_rx.await {
                Ok(outcome) => {
                    let content = vec![ContentBlock::text(outcome.data.to_string())];
                    let mut res = if outcome.success {
                        CallToolResult::success(content)
                    } else {
                        CallToolResult::error(content)
                    };
                    if outcome.success && outcome.data.is_object() {
                        res.structured_content = Some(outcome.data);
                    }
                    Ok(CallToolResponse::from(res))
                }
                Err(_) => Ok(err_result("Tool call was cancelled")),
            }
        }
    }
}

pub(super) struct McpBridge {
    url: String,
    token: String,
    slot: Arc<StdMutex<TurnSlot>>,
    shutdown: CancellationToken,
}

impl McpBridge {
    pub(super) async fn start(tools: Value) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|_| "Failed to bind local MCP bridge port")?;
        let port = listener
            .local_addr()
            .map_err(|_| "Failed to inspect local MCP bridge port")?
            .port();
        let token = format!("{}-{}", Uuid::new_v4(), Uuid::new_v4());
        let slot = Arc::new(StdMutex::new(TurnSlot {
            tools: parse_mcp_tools(&tools),
            tx: None,
        }));
        let shutdown = CancellationToken::new();
        let auth = Arc::new(format!("Bearer {token}"));

        let handler_slot = slot.clone();
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_max_request_body_bytes(MAX_BODY_BYTES)
            .with_cancellation_token(shutdown.clone());
        let mcp_service = Arc::new(StreamableHttpService::new(
            move || {
                Ok(TradayMcpHandler {
                    slot: handler_slot.clone(),
                })
            },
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
                        let auth = auth.clone();
                        let mcp_service = mcp_service.clone();
                        tokio::spawn(async move {
                            let io = TokioIo::new(stream);
                            let svc = service_fn(move |req| {
                                let auth = auth.clone();
                                let mcp_service = mcp_service.clone();
                                async move {
                                    Ok::<_, Infallible>(
                                        handle_authorized(req, &auth, &mcp_service).await,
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
        Ok(Self {
            url: format!("http://127.0.0.1:{port}/mcp"),
            token,
            slot,
            shutdown,
        })
    }

    pub(super) fn activate(&self, tools: Value) -> (mpsc::Receiver<McpCall>, TurnGuard) {
        let (tx, rx) = mpsc::channel::<McpCall>(16);
        let mut guard = self.slot.lock().unwrap();
        guard.tools = parse_mcp_tools(&tools);
        guard.tx = Some(tx);
        (rx, TurnGuard(self.slot.clone()))
    }

    pub(super) fn acp_server(&self) -> agent_client_protocol::v1::schema::McpServer {
        use agent_client_protocol::v1::schema::{HttpHeader, McpServer, McpServerHttp};
        McpServer::Http(McpServerHttp::new(MCP_SERVER_NAME, &self.url).headers(vec![
            HttpHeader::new("Authorization", format!("Bearer {}", self.token)),
        ]))
    }

    pub(super) fn claude_config(&self) -> Value {
        json!({
            "mcpServers": {
                MCP_SERVER_NAME: {
                    "type": "http",
                    "url": self.url,
                    "headers": {
                        "Authorization": format!("Bearer {}", self.token)
                    }
                }
            }
        })
    }
}

impl Drop for McpBridge {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

async fn handle_authorized(
    mut req: Request<Incoming>,
    expected_auth: &str,
    mcp_service: &StreamableHttpService<TradayMcpHandler, NeverSessionManager>,
) -> Response<BoxBody<Bytes, Infallible>> {
    let auth_ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == expected_auth);
    if !auth_ok {
        return Response::builder()
            .status(StatusCode::UNAUTHORIZED)
            .body(Full::new(Bytes::new()).boxed())
            .unwrap();
    }
    // Some lightweight local callers omit the dual Accept header required by MCP Streamable HTTP;
    // normalize on authorized loopback POSTs while leaving standard MCP clients untouched.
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

    #[tokio::test]
    async fn loopback_mcp_bridge_enforces_auth_and_dispatches_tools() {
        let defs = json!([{
            "name": "ping_tool",
            "description": "test",
            "inputSchema": {"type": "object"}
        }]);
        let bridge = McpBridge::start(defs.clone()).await.unwrap();
        let (mut rx, guard) = bridge.activate(defs);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();

        // Missing auth -> 401
        let unauth = client
            .post(&bridge.url)
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

        // Authorized tools/list -> 200
        let listed: Value = client
            .post(&bridge.url)
            .bearer_auth(&bridge.token)
            .json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(listed["result"]["tools"][0]["name"], "ping_tool");

        // Authorized tools/call -> forwarded through channel and returns structuredContent
        let call_fut = client
            .post(&bridge.url)
            .bearer_auth(&bridge.token)
            .json(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ping_tool","arguments":{"x":7}}}))
            .send();
        let dispatch = async {
            let call = rx.recv().await.unwrap();
            assert_eq!(call.name, "ping_tool");
            assert_eq!(call.args["x"], 7);
            let _ = call.reply.send(Outcome {
                success: true,
                data: json!({"ok": true, "v": 42}),
            });
        };
        let (resp, _) = tokio::join!(call_fut, dispatch);
        let body: Value = resp.unwrap().json().await.unwrap();
        assert_eq!(body["result"]["isError"], false);
        assert_eq!(body["result"]["structuredContent"]["v"], 42);

        // Dropping TurnGuard rejects subsequent tool calls cleanly
        drop(guard);
        let after: Value = client
            .post(&bridge.url)
            .bearer_auth(&bridge.token)
            .json(&json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"ping_tool","arguments":{}}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(after["result"]["isError"], true);
    }
}
