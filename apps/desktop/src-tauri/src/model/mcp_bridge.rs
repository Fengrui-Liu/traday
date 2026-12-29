//! In-process loopback Streamable HTTP MCP bridge shared by local CLI providers
//! (Antigravity ACP and Claude Code CLI). Powered by `hyper` HTTP/1.1 server.
use super::{agent_tools::Outcome, Result};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::Incoming, header, server::conn::http1, service::service_fn, Method, Request, Response,
    StatusCode,
};
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot, watch},
};
use uuid::Uuid;

pub(super) const MCP_SERVER_NAME: &str = "traday";
const MAX_BODY_BYTES: usize = 1_048_576;

pub(super) struct McpCall {
    pub(super) name: String,
    pub(super) args: Value,
    pub(super) reply: oneshot::Sender<Outcome>,
}

struct TurnSlot {
    tools: Value,
    tx: Option<mpsc::Sender<McpCall>>,
}

pub(super) struct TurnGuard(Arc<StdMutex<TurnSlot>>);
impl Drop for TurnGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.0.lock() {
            guard.tx = None;
        }
    }
}

pub(super) struct McpBridge {
    url: String,
    token: String,
    slot: Arc<StdMutex<TurnSlot>>,
    shutdown: watch::Sender<bool>,
}

impl McpBridge {
    pub(super) async fn start(tools: Value) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|_| "无法启动本机 MCP 桥接端口")?;
        let port = listener
            .local_addr()
            .map_err(|_| "无法获取本机 MCP 端口")?
            .port();
        let token = format!("{}-{}", Uuid::new_v4(), Uuid::new_v4());
        let slot = Arc::new(StdMutex::new(TurnSlot { tools, tx: None }));
        let (shutdown, mut stop_rx) = watch::channel(false);
        let auth = Arc::new(format!("Bearer {token}"));
        let server_slot = slot.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = stop_rx.changed() => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break };
                        let auth = auth.clone();
                        let slot = server_slot.clone();
                        tokio::spawn(async move {
                            let io = TokioIo::new(stream);
                            let svc = service_fn(move |req| {
                                let auth = auth.clone();
                                let slot = slot.clone();
                                async move {
                                    Ok::<_, std::convert::Infallible>(
                                        handle_request(req, &auth, &slot).await,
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
        guard.tools = tools;
        guard.tx = Some(tx);
        (rx, TurnGuard(self.slot.clone()))
    }

    pub(super) fn acp_config(&self) -> Value {
        json!({
            "type": "http",
            "name": MCP_SERVER_NAME,
            "url": self.url,
            "headers": [{"name": "Authorization", "value": format!("Bearer {}", self.token)}]
        })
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
        let _ = self.shutdown.send(true);
    }
}

fn empty_response(status: StatusCode) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .body(Full::new(Bytes::new()))
        .unwrap()
}

fn json_response(status: StatusCode, value: &Value) -> Response<Full<Bytes>> {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(bytes)))
        .unwrap()
}

async fn handle_request(
    req: Request<Incoming>,
    expected_auth: &str,
    slot: &Arc<StdMutex<TurnSlot>>,
) -> Response<Full<Bytes>> {
    let auth_ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == expected_auth);
    if !auth_ok {
        return empty_response(StatusCode::UNAUTHORIZED);
    }
    match *req.method() {
        Method::GET => return empty_response(StatusCode::METHOD_NOT_ALLOWED),
        Method::DELETE => return empty_response(StatusCode::OK),
        Method::POST => {}
        _ => return empty_response(StatusCode::METHOD_NOT_ALLOWED),
    }

    let Ok(collected) = Limited::new(req.into_body(), MAX_BODY_BYTES)
        .collect()
        .await
    else {
        return empty_response(StatusCode::PAYLOAD_TOO_LARGE);
    };
    let Ok(msg) = serde_json::from_slice::<Value>(&collected.to_bytes()) else {
        return empty_response(StatusCode::BAD_REQUEST);
    };
    let Some(id) = msg.get("id").filter(|v| !v.is_null()).cloned() else {
        return empty_response(StatusCode::ACCEPTED);
    };

    let rpc_method = msg["method"].as_str().unwrap_or_default();
    let params = &msg["params"];
    let resp = match rpc_method {
        "initialize" => {
            let proto = params["protocolVersion"].as_str().unwrap_or("2025-11-25");
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": proto,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": MCP_SERVER_NAME, "version": "0.1.0"}
                }
            })
        }
        "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
        "tools/list" => {
            let tools = slot
                .lock()
                .map(|g| g.tools.clone())
                .unwrap_or_else(|_| json!([]));
            json!({"jsonrpc": "2.0", "id": id, "result": {"tools": tools}})
        }
        "tools/call" => dispatch_tool_call(id, params, slot).await,
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("Method not found: {rpc_method}")}
        }),
    };
    json_response(StatusCode::OK, &resp)
}

async fn dispatch_tool_call(id: Value, params: &Value, slot: &Arc<StdMutex<TurnSlot>>) -> Value {
    let err_result = |msg: &str| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "content": [{"type": "text", "text": json!({"error": msg}).to_string()}],
                "isError": true
            }
        })
    };
    let tx = slot.lock().ok().and_then(|g| g.tx.clone());
    let Some(tx) = tx else {
        return err_result("本轮对话已结束");
    };
    let name = params["name"].as_str().unwrap_or_default().to_owned();
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let (reply_tx, reply_rx) = oneshot::channel();
    if tx
        .send(McpCall {
            name,
            args,
            reply: reply_tx,
        })
        .await
        .is_err()
    {
        return err_result("本轮对话已结束");
    }
    match reply_rx.await {
        Ok(outcome) => {
            let mut res = json!({
                "content": [{"type": "text", "text": outcome.data.to_string()}],
                "isError": !outcome.success
            });
            if outcome.success && outcome.data.is_object() {
                res["structuredContent"] = outcome.data;
            }
            json!({"jsonrpc": "2.0", "id": id, "result": res})
        }
        Err(_) => err_result("工具调用已取消"),
    }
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

        // After TurnGuard drops -> returns error cleanly without hanging
        drop(guard);
        let late: Value = client
            .post(&bridge.url)
            .bearer_auth(&bridge.token)
            .json(&json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"ping_tool","arguments":{}}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(late["result"]["isError"], true);
    }
}
