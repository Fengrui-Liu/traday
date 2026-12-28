use super::{
    agent_tools::{self, AgentTools},
    Result,
};
use reqwest::StatusCode;
use serde_json::{json, Value};
use std::{future::Future, path::Path, time::Duration};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HttpConnectionInput {
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub local_only: bool,
}

// The WebView only receives an opaque connection id, a model name and the public host.
// A changed URL, model or key requires a new selection before any history is sent.
#[derive(Default)]
pub struct Connections(std::sync::Mutex<Option<(String, Endpoint)>>);
impl Connections {
    pub fn detect(&self, dir: &Path) -> Result<Value> {
        let mut active = self.0.lock().map_err(|_| "无法检测模型配置")?;
        let http = Endpoint::read(dir).ok();
        if active.as_ref().map(|(_, endpoint)| endpoint) != http.as_ref() {
            *active = http.map(|endpoint| (uuid::Uuid::new_v4().to_string(), endpoint));
        }
        let codex_path = super::executable();
        let claude_path = super::claude::executable();
        let antigravity_path = super::antigravity::executable();
        Ok(json!({
            "codex": codex_path.is_some(),
            "codexPath": codex_path.map(|p| p.display().to_string()),
            "claude": claude_path.is_some(),
            "claudePath": claude_path.map(|p| p.display().to_string()),
            "antigravity": antigravity_path.is_some(),
            "antigravityPath": antigravity_path.map(|p| p.display().to_string()),
            "http": active.as_ref().map(|(id, e)| json!({
                "id": id,
                "model": e.model,
                "host": e.url.host_str(),
                "baseUrl": e.base_url(),
                "local": e.is_local(),
                "hasKey": !e.key.is_empty()
            }))
        }))
    }

    pub fn select(&self, dir: &Path, id: Option<&str>) -> Result<Endpoint> {
        self.checked(Endpoint::read(dir)?, id)
    }
    fn checked(&self, current: Endpoint, id: Option<&str>) -> Result<Endpoint> {
        let active = self.0.lock().map_err(|_| "无法检测模型配置")?;
        if active
            .as_ref()
            .is_some_and(|(token, e)| Some(token.as_str()) == id && e == &current)
        {
            Ok(current)
        } else {
            Err("error.changed".into())
        }
    }
}

fn validate_env_value(value: &str, label: &str) -> Result<()> {
    if value.chars().any(|c| c == '\n' || c == '\r' || c == '\0') {
        return Err(format!("{label} 不能包含换行或控制字符"));
    }
    Ok(())
}

fn format_env_value(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.' | '-' | '_' | '[' | ']'))
    {
        value.to_owned()
    } else {
        let escaped = value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('$', "\\$");
        format!("\"{escaped}\"")
    }
}

fn parse_endpoint_url(base: &str, model: &str, local_only: bool) -> Result<reqwest::Url> {
    let trimmed_base = base.trim().trim_end_matches('/');
    let trimmed_model = model.trim();
    if trimmed_model.is_empty() {
        return Err("error.modelRequired".into());
    }
    let url = reqwest::Url::parse(&format!("{trimmed_base}/chat/completions"))
        .map_err(|_| "error.endpoint")?;
    let is_loopback = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("error.credentials".into());
    }
    if local_only {
        if !(is_loopback && matches!(url.scheme(), "http" | "https")) {
            return Err("error.local".into());
        }
    } else if !(url.scheme() == "https" || (url.scheme() == "http" && is_loopback)) {
        return Err("error.https".into());
    }
    Ok(url)
}

#[derive(PartialEq, Eq)]
pub struct Endpoint {
    url: reqwest::Url,
    model: String,
    key: String,
}
impl Endpoint {
    pub fn base_url(&self) -> String {
        let raw = self.url.as_str();
        raw.strip_suffix("/chat/completions")
            .unwrap_or(raw)
            .to_owned()
    }

    pub fn is_local(&self) -> bool {
        matches!(
            self.url.host_str(),
            Some("127.0.0.1" | "localhost" | "[::1]")
        )
    }

    pub fn read(dir: &Path) -> Result<Self> {
        Self::resolve(dir, None)
    }

    pub fn from_input(dir: &Path, input: &HttpConnectionInput) -> Result<Self> {
        validate_env_value(&input.base_url, "API 端点")?;
        validate_env_value(&input.model, "模型 ID")?;
        Self::resolve(dir, Some(input))
    }

    fn resolve(dir: &Path, input: Option<&HttpConnectionInput>) -> Result<Self> {
        let file = crate::connection_env::read_file(dir)?;
        let get = |name: &str| file.get(name).map(String::as_str).unwrap_or("");
        let base = std::env::var("TRADAY_BASE_URL").ok();
        let model = std::env::var("TRADAY_MODEL").ok();
        let configured_base = base.as_deref().unwrap_or(get("TRADAY_BASE_URL"));
        let (target, model_id, local_only) = match input {
            Some(i) => (i.base_url.as_str(), i.model.as_str(), i.local_only),
            None => (
                configured_base,
                model.as_deref().unwrap_or(get("TRADAY_MODEL")),
                false,
            ),
        };
        let url = parse_endpoint_url(target, model_id, local_only)?;
        let matches =
            |base: &str| parse_endpoint_url(base, model_id, false).as_ref().ok() == Some(&url);
        let file_key = get("TRADAY_API_KEY").trim();
        let process_key = std::env::var("TRADAY_API_KEY").ok();
        // Never send a key to a different destination through a draft or a partial override.
        let would_move_file_key = !file_key.is_empty()
            && (input.is_some() || process_key.is_none())
            && !matches(get("TRADAY_BASE_URL"));
        let would_move_process_key =
            process_key.as_ref().is_some_and(|k| !k.trim().is_empty()) && !matches(configured_base);
        if would_move_file_key || would_move_process_key {
            return Err("error.envEndpoint".into());
        }
        if input.is_some()
            && (base.as_deref().is_some_and(|b| !matches(b))
                || model
                    .as_deref()
                    .is_some_and(|m| m.trim() != model_id.trim()))
        {
            return Err("error.envOverride".into());
        }
        Ok(Self {
            url,
            model: model_id.trim().to_owned(),
            key: process_key.as_deref().unwrap_or(file_key).trim().to_owned(),
        })
    }

    pub fn save(dir: &Path, input: HttpConnectionInput) -> Result<()> {
        let validated = Self::from_input(dir, &input)?;
        let path = dir.join("connection.env");
        let existing = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(_) => return Err("error.envFile".into()),
        };
        // Only the two non-secret fields belong to this form.
        let mut lines: Vec<_> = existing
            .lines()
            .filter(|line| {
                let key = line
                    .trim_start()
                    .strip_prefix("export ")
                    .unwrap_or(line)
                    .trim_start()
                    .split('=')
                    .next()
                    .unwrap_or("")
                    .trim();
                !matches!(key, "TRADAY_BASE_URL" | "TRADAY_MODEL")
            })
            .map(str::to_owned)
            .collect();
        lines.push(format!(
            "TRADAY_BASE_URL={}",
            format_env_value(&validated.base_url())
        ));
        lines.push(format!(
            "TRADAY_MODEL={}",
            format_env_value(&validated.model)
        ));
        super::cli::write_private_file(&path, format!("{}\n", lines.join("\n")).as_bytes())
    }

    pub async fn test_probe(&self) -> Result<String> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| "兼容接口初始化失败")?;
        let mut req = client.post(self.url.clone());
        if !self.key.is_empty() {
            req = req.bearer_auth(&self.key);
        }
        let body = json!({
            "model": self.model,
            "stream": false,
            "max_tokens": 8,
            "messages": [{"role": "user", "content": "Reply OK"}]
        });
        let response = req.json(&body).send().await.map_err(|e| {
            if e.is_timeout() {
                "error.timeout"
            } else {
                "error.unreachable"
            }
        })?;
        let status = response.status();
        if !status.is_success() {
            let msg = match status.as_u16() {
                401 | 403 => "error.denied".to_owned(),
                404 => "error.missing".to_owned(),
                429 => "error.quota".to_owned(),
                300..=399 => "error.redirect".to_owned(),
                code => format!("HTTP {code}"),
            };
            return Err(msg);
        }
        let bytes = response.bytes().await.map_err(|_| "error.testResponse")?;
        let parsed: Value = serde_json::from_slice(&bytes).map_err(|_| "error.invalidJson")?;
        if parsed["choices"].as_array().is_some_and(|c| !c.is_empty()) {
            Ok(self.model.clone())
        } else {
            Err("error.empty".into())
        }
    }
    pub(super) async fn complete(
        &self,
        system: &str,
        prompt: &str,
        tools: &mut AgentTools<'_>,
    ) -> Result<String> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(150))
            .build()
            .map_err(|_| "兼容接口初始化失败")?;
        let emit = tools.emit;
        chat(&self.model, system, prompt, tools, |body| {
            self.post(&client, body, emit)
        })
        .await
    }

    pub(super) async fn design_schema(
        &self,
        system: &str,
        prompt: &str,
        schema: Value,
        check: impl Fn() -> Result<()>,
    ) -> Result<crate::warehouse::dataset::Plan> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(70))
            .build()
            .map_err(|_| "兼容接口初始化失败")?;
        let noop = |_: Value| {};
        design_with_tool(&self.model, system, prompt, schema, check, |body| {
            self.post(&client, body, &noop)
        })
        .await
    }

    pub(super) async fn complete_json<T: serde::de::DeserializeOwned>(
        &self,
        tool_name: &str,
        tool_desc: &str,
        system: &str,
        prompt: &str,
        schema: Value,
    ) -> Result<T> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(85))
            .build()
            .map_err(|_| "兼容接口初始化失败")?;
        let noop = |_: Value| {};
        structured_with_tool(
            &self.model,
            tool_name,
            tool_desc,
            system,
            prompt,
            schema,
            || Ok(()),
            |body| self.post(&client, body, &noop),
        )
        .await
    }

    async fn post(
        &self,
        client: &reqwest::Client,
        body: Value,
        emit: &(dyn Fn(Value) + Sync),
    ) -> Result<(StatusCode, Vec<u8>)> {
        let mut r = client.post(self.url.clone());
        if !self.key.is_empty() {
            r = r.bearer_auth(&self.key)
        }
        let mut response = r.json(&body).send().await.map_err(|e| {
            if e.is_timeout() {
                "模型响应超时"
            } else {
                "无法连接兼容接口，请检查地址和服务状态"
            }
        })?;
        let status = response.status();
        let stream = status.is_success()
            && response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with("text/event-stream"));
        let mut bytes = vec![];
        let mut cursor = 0;
        let mut message = StreamMessage::default();
        while let Some(chunk) = response.chunk().await.map_err(|_| "兼容接口响应中断")? {
            if bytes.len() + chunk.len() > 512_000 {
                return Err("接口响应过大".into());
            }
            bytes.extend_from_slice(&chunk);
            if stream {
                while let Some(end) = bytes[cursor..].iter().position(|b| *b == b'\n') {
                    message.line(&bytes[cursor..cursor + end], emit)?;
                    cursor += end + 1;
                }
            }
        }
        if stream {
            message.line(&bytes[cursor..], emit)?;
            bytes = message.finish()?;
        }
        Ok((status, bytes))
    }
}

#[derive(Default)]
struct StreamMessage {
    content: String,
    calls: std::collections::BTreeMap<u64, Value>,
    finished: bool,
}
impl StreamMessage {
    fn line(&mut self, line: &[u8], emit: &(dyn Fn(Value) + Sync)) -> Result<()> {
        let Some(raw) = line.strip_prefix(b"data:") else {
            return Ok(());
        };
        let raw = std::str::from_utf8(raw)
            .map_err(|_| "流式消息编码无效")?
            .trim();
        if raw == "[DONE]" {
            self.finished = true;
            return Ok(());
        }
        if raw.is_empty() {
            return Ok(());
        }
        let event: Value = serde_json::from_str(raw).map_err(|_| "无法解析流式消息")?;
        if !event["error"].is_null() {
            return Err("兼容接口在生成中返回错误".into());
        }
        let choice = &event["choices"][0];
        if !choice["finish_reason"].is_null() {
            self.finished = true
        }
        let delta = &choice["delta"];
        if let Some(text) = delta["content"].as_str() {
            self.content.push_str(text);
            emit(json!({"type":"model_delta","delta":text,"item":event["id"]}));
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            let index = call["index"].as_u64().unwrap_or(0);
            let current = self.calls.entry(index).or_insert_with(
                || json!({"id":"","type":"function","function":{"name":"","arguments":""}}),
            );
            if let Some(id) = call["id"].as_str().filter(|s| !s.is_empty()) {
                current["id"] = json!(id)
            }
            for key in ["name", "arguments"] {
                if let Some(part) = call["function"][key].as_str() {
                    current["function"][key] = json!(format!(
                        "{}{part}",
                        current["function"][key].as_str().unwrap_or_default()
                    ));
                }
            }
        }
        Ok(())
    }
    fn finish(self) -> Result<Vec<u8>> {
        if !self.finished {
            return Err("流式消息提前中断".into());
        }
        Ok(json!({"choices":[{"message":{"content":self.content,"tool_calls":self.calls.into_values().collect::<Vec<_>>()}}]}).to_string().into_bytes())
    }
}

async fn chat<F>(
    model: &str,
    system: &str,
    prompt: &str,
    tools: &mut AgentTools<'_>,
    mut post: impl FnMut(Value) -> F,
) -> Result<String>
where
    F: Future<Output = Result<(StatusCode, Vec<u8>)>>,
{
    let mut messages = vec![
        json!({"role":"system","content":system}),
        json!({"role":"user","content":prompt}),
    ];
    let functions = tools.chat_completions();
    loop {
        tools.check()?;
        let mut body = json!({"model":model,"stream":true,"messages":messages});
        if functions.as_array().is_some_and(|f| !f.is_empty()) {
            body["tools"] = functions.clone();
        }
        let (status, bytes) = post(body).await?;
        tools.check()?;
        if !status.is_success() {
            return Err(format!("兼容接口返回 HTTP {status}"));
        }
        let response: Value = serde_json::from_slice(&bytes).map_err(|_| "接口响应格式不正确")?;
        let message = &response["choices"][0]["message"];
        let content = message["content"].as_str().unwrap_or_default();
        let calls = &message["tool_calls"];
        if calls.is_null() || calls.as_array().is_some_and(Vec::is_empty) {
            if content.trim().is_empty() {
                return Err("模型没有返回内容".into());
            }
            return Ok(content.to_owned());
        }
        let batch = calls
            .as_array()
            .filter(|a| a.len() <= agent_tools::MAX_HTTP_CALLS)
            .ok_or("模型返回了无效的工具调用列表")?;
        messages.push(json!({"role":"assistant","content":message["content"],"tool_calls":calls}));
        for call in batch {
            if call["type"] != "function" {
                return Err("接口仅支持函数调用".into());
            }
            let id = call["id"].as_str().ok_or("工具调用缺少 ID")?;
            let function = &call["function"];
            let name = function["name"].as_str().ok_or("缺少工具名")?;
            let args = match &function["arguments"] {
                Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Null),
                value => value.clone(),
            };
            let outcome = tools.call(id, name, args).await?;
            messages
                .push(json!({"role":"tool","tool_call_id":id,"content":outcome.data.to_string()}));
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn structured_with_tool<T, F>(
    model: &str,
    tool_name: &str,
    tool_desc: &str,
    system: &str,
    prompt: &str,
    schema: Value,
    check: impl Fn() -> Result<()>,
    mut post: impl FnMut(Value) -> F,
) -> Result<T>
where
    T: serde::de::DeserializeOwned,
    F: Future<Output = Result<(StatusCode, Vec<u8>)>>,
{
    let instructions =
        format!("{system}\n请调用 `{tool_name}` 工具提交结构化结果，不要调用其他工具。");
    let mut messages = vec![
        json!({"role":"system","content":instructions}),
        json!({"role":"user","content":prompt}),
    ];
    let tools = json!([{
        "type": "function",
        "function": {
            "name": tool_name,
            "description": tool_desc,
            "parameters": schema
        }
    }]);
    for _ in 0..4 {
        check()?;
        let body = json!({
            "model": model,
            "stream": true,
            "messages": messages,
            "tools": tools
        });
        let (status, bytes) = post(body).await?;
        check()?;
        if !status.is_success() {
            return Err(format!("兼容接口返回 HTTP {status}"));
        }
        let response: Value = serde_json::from_slice(&bytes).map_err(|_| "接口响应格式不正确")?;
        let message = &response["choices"][0]["message"];
        let calls = &message["tool_calls"];
        if let Some(batch) = calls.as_array().filter(|a| !a.is_empty()) {
            messages
                .push(json!({"role":"assistant","content":message["content"],"tool_calls":calls}));
            for call in batch {
                let id = call["id"].as_str().ok_or("工具调用缺少 ID")?;
                let function = &call["function"];
                let name = function["name"].as_str().unwrap_or_default();
                if name != tool_name {
                    return Err("不允许调用其他工具".into());
                }
                let args = match &function["arguments"] {
                    Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
                    value => value.clone(),
                };
                match serde_json::from_value::<T>(args) {
                    Ok(val) => return Ok(val),
                    Err(err) => {
                        messages.push(json!({
                            "role": "tool",
                            "tool_call_id": id,
                            "content": json!({"error": format!("参数校验失败，请修正后重新调用 {tool_name}：{err}")}).to_string()
                        }));
                    }
                }
            }
            continue;
        }
        let content = message["content"].as_str().unwrap_or_default();
        return serde_json::from_str(super::strip_fences(content))
            .map_err(|_| "模型返回的结构化内容无效".into());
    }
    Err("模型多次未能提交有效结果".into())
}

async fn design_with_tool<F>(
    model: &str,
    system: &str,
    prompt: &str,
    schema: Value,
    check: impl Fn() -> Result<()>,
    post: impl FnMut(Value) -> F,
) -> Result<crate::warehouse::dataset::Plan>
where
    F: Future<Output = Result<(StatusCode, Vec<u8>)>>,
{
    structured_with_tool(
        model,
        "submit_table_schema",
        "提交最终的 SQLite 表结构设计，参数必须严格符合给定 JSON Schema。",
        system,
        prompt,
        schema,
        check,
        post,
    )
    .await
    .map_err(|err| {
        if err.contains("表结构") || err.contains("兼容接口") || err.contains("已停止") {
            err
        } else {
            "模型返回的表结构无效，未接入数据".into()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Request, sources::Sources, tools::Caller};
    use std::future::ready;
    #[test]
    fn selected_connection_cannot_silently_change() {
        let endpoint = || Endpoint {
            url: "https://example.com/v1/chat/completions".parse().unwrap(),
            model: "one".into(),
            key: "first".into(),
        };
        let state = Connections::default();
        assert!(state.checked(endpoint(), None).is_err());
        *state.0.lock().unwrap() = Some(("a".into(), endpoint()));
        assert!(state.checked(endpoint(), Some("a")).is_ok());
        assert!(state.checked(endpoint(), Some("b")).is_err());
        assert!(state
            .checked(
                Endpoint {
                    key: "other".into(),
                    ..endpoint()
                },
                Some("a")
            )
            .is_err());
        assert!(state
            .checked(
                Endpoint {
                    model: "other".into(),
                    ..endpoint()
                },
                Some("a")
            )
            .is_err());
        assert!(state
            .checked(
                Endpoint {
                    url: "https://example.org".parse().unwrap(),
                    ..endpoint()
                },
                Some("a")
            )
            .is_err());
    }
    fn request() -> Request {
        Request {
            endpoint: None,
            research: Default::default(),
            journal: Default::default(),
            news: Default::default(),
            workspace: json!({"boards":[]}),
            draft_board: None,
            current: "test".into(),
            run_id: "test".into(),
            provider: "http".into(),
            question: "test".into(),
            history: String::new(),
            guide: String::new(),
            target: None,
            epoch: 0,
            date: String::new(),
            locale: String::new(),
        }
    }
    fn function(id: &str, name: &str, arguments: Value) -> Value {
        json!({"id":id,"type":"function","function":{"name":name,"arguments":arguments.to_string()}})
    }
    fn ok(message: Value) -> (StatusCode, Vec<u8>) {
        (
            StatusCode::OK,
            json!({"choices":[{"message":message}]})
                .to_string()
                .into_bytes(),
        )
    }
    #[tokio::test]
    async fn schema_design_has_no_data_or_action_tools() {
        let sources = Sources::default();
        let req = request();
        let mut isolated = AgentTools::empty(&sources, &req);
        assert_eq!(isolated.codex(), json!([]));
        let result = chat("test", "schema", "profile", &mut isolated, |body| {
            assert!(body.get("tools").is_none());
            let call = function("catalog", "list_connections", json!({}));
            async move { Ok(ok(json!({"role":"assistant","tool_calls":[call]}))) }
        })
        .await;
        assert!(result.unwrap_err().contains("不允许使用工具"));
    }

    #[tokio::test]
    async fn native_tool_calls_use_the_same_catalog_and_results_as_the_board() {
        let sources = Sources::new(false);
        let req = request();
        let mut tools = AgentTools::new(&sources, &req).unwrap();
        let args = json!({});
        let expected = sources
            .run(
                Caller::Agent,
                "list_connections",
                args.clone(),
                &req.date,
                0,
            )
            .await
            .unwrap();
        let codex = tools.codex();
        let mut step = 0;
        let answer=chat("local","system","question",&mut tools, |body|{
            step+=1;
            let msgs=&body["messages"];
            for (tool,dynamic) in body["tools"].as_array().unwrap().iter().zip(codex.as_array().unwrap()) {
                assert_eq!(tool["function"]["name"],dynamic["name"]);
                assert_eq!(tool["function"]["parameters"],dynamic["inputSchema"]);
            }
            assert!(!body["tools"].to_string().contains("price_history"));
            let response=match step {
                1 => ok(json!({"role":"assistant","tool_calls":[
                    function("a","list_connections",json!({})),
                    function("b","list_connections",json!({"caller":"dashboard"}))
                ]})),
                2 => {
                    assert_eq!(msgs[2]["role"],"assistant");
                    assert_eq!(msgs[3]["role"],"tool");
                    assert_eq!(msgs[3]["tool_call_id"],"a");
                    assert_eq!(msgs[4]["tool_call_id"],"b");
                    let data=|i:usize| serde_json::from_str::<Value>(msgs[i]["content"].as_str().unwrap()).unwrap();
                    assert_eq!(data(3),json!([]));
                    assert!(data(4)["error"].is_string());
                    ok(json!({"role":"assistant","tool_calls":[function("c","list_connections",args.clone())]}))
                },
                3 => {
                    assert_eq!(msgs[6]["tool_call_id"],"c");
                    assert_eq!(serde_json::from_str::<Value>(msgs[6]["content"].as_str().unwrap()).unwrap(),expected);
                    ok(json!({"role":"assistant","content":"done"}))
                },
                _=>panic!("unbounded loop")
            };
            ready(Ok(response))
        }).await.unwrap();
        assert_eq!(answer, "done");
        assert_eq!(step, 3);
    }
    #[tokio::test]
    async fn methods_are_agent_only_and_proposals_never_write() {
        let db = crate::store::open(Path::new(":memory:")).unwrap();
        let method = serde_json::from_value(json!({
            "id":uuid::Uuid::new_v4().to_string(),"revision":0,"kind":"rule","title":"核对存货",
            "body":"查看库存变化","scope":"制造业","group":"","tags":[],"quote":"原话只保存在本机",
            "updatedAt":"","enabled":true
        }))
        .unwrap();
        db.change_method(method, false).unwrap();
        let sources = Sources::new(false);
        let mut req = request();
        req.question = "我会检查现金流".into();
        req.research = serde_json::from_value(json!({"enabled":true,"suggest":true})).unwrap();
        req.research.prepare(&db).unwrap();
        let mut tools = AgentTools::new(&sources, &req).unwrap();
        for name in ["read_research_methods", "propose_method"] {
            assert!(tools
                .codex()
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["name"] == name));
            assert!(tools
                .chat_completions()
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["function"]["name"] == name));
            assert!(sources
                .run(Caller::Dashboard, name, json!({}), "", 0)
                .await
                .is_err());
        }
        let read = tools
            .call("read", "read_research_methods", json!({}))
            .await
            .unwrap();
        assert!(read.success);
        assert_eq!(read.data["methods"][0]["body"], "查看库存变化");
        assert!(!read.data.to_string().contains("原话只保存在本机"));
        let draft = json!({"kind":"experience","title":"现金流","body":"检查现金流","scope":"","quote":req.question});
        let proposed = tools
            .call("propose", "propose_method", draft)
            .await
            .unwrap();
        assert!(proposed.success && proposed.data["saved"] == false && tools.method.is_some());
        assert_eq!(db.methods(None).unwrap().len(), 1);
        let blocked = request();
        let mut closed = AgentTools::new(&sources, &blocked).unwrap();
        assert!(
            !closed
                .call("read", "read_research_methods", json!({}))
                .await
                .unwrap()
                .success
        );
    }

    #[tokio::test]
    async fn unsupported_tool_calls_do_not_retry_via_text() {
        let sources = Sources::new(false);
        let req = request();
        let mut tools = AgentTools::new(&sources, &req).unwrap();
        let mut requests = 0;
        let status = chat("local", "system", "question", &mut tools, |body| {
            requests += 1;
            assert!(body["tools"].is_array());
            ready(Ok((
                StatusCode::BAD_REQUEST,
                b"tools not supported".to_vec(),
            )))
        })
        .await
        .unwrap_err();
        assert!(status.contains("400"));
        assert_eq!(requests, 1);
    }
    #[tokio::test]
    async fn stale_call_and_replayed_ids_are_refused() {
        let sources = Sources::new(false);
        let req = request();
        let mut tools = AgentTools::new(&sources, &req).unwrap();
        let run = tools
            .call("a", "list_connections", json!({}))
            .await
            .unwrap();
        assert!(run.codex(true)["structuredContent"].is_array());
        assert_eq!(run.codex(false)["contentItems"][0]["type"], "inputText");
        assert!(tools
            .call("a", "list_connections", json!({}))
            .await
            .is_err());
        sources.allow_market(true);
        assert!(tools
            .call("b", "list_connections", json!({}))
            .await
            .is_err());
    }
    #[test]
    fn sse_joins_text_and_parallel_tool_fragments_and_checks_completion() {
        let mut stream = StreamMessage::default();
        assert!(StreamMessage::default().finish().is_err());
        let events = std::sync::Mutex::new(Vec::new());
        let send = |v| events.lock().unwrap().push(v);
        for delta in [
            json!({"content":"查询","tool_calls":[{"index":1,"id":"b","function":{"name":"reports","arguments":"{"}},{"index":0,"id":"a","function":{"name":"price_","arguments":"{"}}]}),
            json!({"content":"结果","tool_calls":[{"index":0,"function":{"name":"history","arguments":"}"}},{"index":1,"function":{"arguments":"}"}}]}),
        ] {
            let line = format!("data: {}\r", json!({"choices":[{"delta":delta}]}));
            stream.line(line.as_bytes(), &send).unwrap();
        }
        stream.line(b"data: [DONE]", &send).unwrap();
        let result: Value = serde_json::from_slice(&stream.finish().unwrap()).unwrap();
        let m = &result["choices"][0]["message"];
        assert_eq!(m["content"], "查询结果");
        assert_eq!(m["tool_calls"][0]["function"]["name"], "price_history");
        assert_eq!(m["tool_calls"][1]["function"]["arguments"], "{}");
        assert_eq!(events.lock().unwrap().len(), 2);
    }
    #[tokio::test]
    async fn pending_connections_are_bound_to_the_users_message_and_never_fetch() {
        let s = Sources::default();
        let mut req = request();
        req.question = "请接入 https://example.org/rates".into();
        let mut tools = AgentTools::new(&s, &req).unwrap();
        let args = |url: &str| json!({"url":url,"name":"rates","path":""});
        assert!(
            !tools
                .call("a", "request_connection", args("https://other.org/rates"))
                .await
                .unwrap()
                .success
        );
        let r = tools
            .call("b", "request_connection", args("https://example.org/rates"))
            .await
            .unwrap();
        assert!(r.success);
        assert_eq!(r.data["connected"], false);
        assert_eq!(s.catalog()["connections"].as_array().unwrap().len(), 7);
        assert_eq!(tools.builder.plan.unwrap()["op"], "connect");
    }
    #[tokio::test]
    async fn bounded_calls() {
        let sources = Sources::new(false);
        let req = request();
        let mut tools = AgentTools::new(&sources, &req).unwrap();
        for i in 0..agent_tools::MAX_HTTP_CALLS {
            let result = tools
                .call(&i.to_string(), "unknown", json!({}))
                .await
                .unwrap();
            assert!(!result.success);
            assert!(result.codex(true)["errorMessage"].is_string());
        }
        assert!(tools
            .call("last", "list_connections", json!({}))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn traday_present_autofixes_invalid_openui_in_same_turn() {
        let sources = Sources::new(false);
        let req = request();
        let mut tools = AgentTools::new(&sources, &req).unwrap();
        let mut step = 0;
        let answer = chat("local", "system", "question", &mut tools, |body| {
            step += 1;
            let msgs = &body["messages"];
            let response = match step {
                1 => ok(json!({"role":"assistant","tool_calls":[
                    function("p1", "traday_present", json!({
                        "action": "preview",
                        "library": "intelligent-ui",
                        "title": "坏图",
                        "source": "root = Col([HtmlView(\"<b>nope</b>\")])"
                    }))
                ]})),
                2 => {
                    let err: Value =
                        serde_json::from_str(msgs[3]["content"].as_str().unwrap()).unwrap();
                    assert!(err["error"].as_str().unwrap().contains("OpenUI 校验未通过"));
                    ok(json!({"role":"assistant","tool_calls":[
                        function("p2", "traday_present", json!({
                            "action": "preview",
                            "library": "intelligent-ui",
                            "title": "好图",
                            "source": "root = Col([Text(\"已修正\")])"
                        }))
                    ]}))
                }
                3 => {
                    let ok_res: Value =
                        serde_json::from_str(msgs[5]["content"].as_str().unwrap()).unwrap();
                    assert_eq!(ok_res["pending"], true);
                    ok(json!({"role":"assistant","content":"已生成预览"}))
                }
                _ => panic!("unexpected step {step}"),
            };
            ready(Ok(response))
        })
        .await
        .unwrap();
        assert_eq!(answer, "已生成预览");
        assert_eq!(tools.presentation.unwrap()["title"], "好图");
    }

    #[tokio::test]
    async fn http_schema_design_uses_submit_table_schema_with_autofix() {
        let schema = crate::tools::parameters::<crate::warehouse::dataset::Plan>();
        let mut step = 0;
        let plan = design_with_tool(
            "local",
            "schema",
            "{\"columns\":[]}",
            schema,
            || Ok(()),
            |body| {
                step += 1;
                assert_eq!(body["tools"].as_array().unwrap().len(), 1);
                assert_eq!(body["tools"][0]["function"]["name"], "submit_table_schema");
                let response = match step {
                    1 => ok(json!({"role":"assistant","tool_calls":[
                        function("s1", "submit_table_schema", json!({"columns": "invalid"}))
                    ]})),
                    2 => ok(json!({"role":"assistant","tool_calls":[
                        function("s2", "submit_table_schema", json!({
                            "columns": [{"name": "date", "type": "TEXT"}, {"name": "rate", "type": "REAL"}],
                            "primaryKey": ["date"],
                            "indexes": ["date"],
                            "timeColumn": "date",
                            "history": true
                        }))
                    ]})),
                    _ => panic!("unexpected step {step}"),
                };
                ready(Ok(response))
            },
        )
        .await
        .unwrap();
        assert_eq!(step, 2);
        assert_eq!(plan.primary_key, vec!["date"]);
        assert!(plan.history);
    }

    #[test]
    fn process_credentials_stay_in_the_host() {
        // Isolate environment overrides from other tests running in parallel.
        if std::env::var_os("TRADAY_ENV_TEST_CHILD").is_none() {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "model::http::tests::process_credentials_stay_in_the_host",
                ])
                .env_clear()
                .env("TRADAY_ENV_TEST_CHILD", "1")
                .env("TRADAY_BASE_URL", "https://example.org/v1")
                .env("TRADAY_MODEL", "env-model")
                .env("TRADAY_API_KEY", "env-model-token")
                .env("TRADAY_MCP_PRICES_URL", "https://example.org/mcp")
                .env("TRADAY_MCP_PRICES_TOKEN", "env-mcp-token")
                .env("FINNHUB_API_KEY", "env-news-token")
                .env("TRADAY_SEC_USER_AGENT", "contact-token@example.org")
                .output()
                .unwrap();
            assert!(
                child.status.success()
                    && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
                "{} {}",
                String::from_utf8_lossy(&child.stdout),
                String::from_utf8_lossy(&child.stderr)
            );
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let path = dir.join("connection.env");
        std::fs::write(&path, "TRADAY_BASE_URL=https://example.org/v1\nTRADAY_MODEL=file-model\nTRADAY_API_KEY=file-key\n").unwrap();
        let endpoint = Endpoint::read(dir).unwrap();
        assert_eq!(endpoint.model, "env-model");
        assert_eq!(endpoint.key, "env-model-token");
        Endpoint::save(
            dir,
            HttpConnectionInput {
                base_url: endpoint.base_url(),
                model: endpoint.model,
                local_only: false,
            },
        )
        .unwrap();
        let saved = std::fs::read_to_string(path).unwrap();
        assert!(saved.contains("TRADAY_API_KEY=file-key") && !saved.contains("-token"));
        let url = reqwest::Url::parse("https://example.org/mcp").unwrap();
        assert_eq!(
            crate::connection_env::mcp_token(dir, &url)
                .unwrap()
                .as_deref(),
            Some("env-mcp-token")
        );
        let mut cmd = tokio::process::Command::new("/usr/bin/env");
        crate::model::cli::remove_app_credentials(&mut cmd);
        assert!(
            !String::from_utf8(cmd.as_std_mut().output().unwrap().stdout)
                .unwrap()
                .contains("-token")
        );
    }

    #[test]
    fn save_http_connection_preserves_user_managed_keys_and_hides_them_from_ui() {
        let dir = std::env::temp_dir().join(format!("traday-http-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("connection.env"),
            "# keep comment\nTRADAY_BASE_URL=https://openrouter.ai/api/v1\nTRADAY_MODEL=previous\nFINNHUB_API_KEY=fh_secret_123\nTRADAY_API_KEY=sk-old-key\n",
        )
        .unwrap();

        Endpoint::save(
            &dir,
            HttpConnectionInput {
                base_url: "https://openrouter.ai/api/v1/".into(),
                model: "anthropic/claude-sonnet-4".into(),
                local_only: false,
            },
        )
        .unwrap();
        let saved = std::fs::read_to_string(dir.join("connection.env")).unwrap();
        assert!(saved.contains("FINNHUB_API_KEY=fh_secret_123"));
        assert!(saved.contains("TRADAY_API_KEY=sk-old-key"));
        assert!(saved.contains("# keep comment"));
        assert_eq!(Endpoint::read(&dir).unwrap().key, "sk-old-key");
        assert!(saved.contains("TRADAY_BASE_URL=https://openrouter.ai/api/v1"));
        assert!(saved.contains("TRADAY_MODEL=anthropic/claude-sonnet-4"));

        Endpoint::save(
            &dir,
            HttpConnectionInput {
                base_url: "https://openrouter.ai/api/v1".into(),
                model: "anthropic/claude-sonnet-4".into(),
                local_only: false,
            },
        )
        .unwrap();
        assert_eq!(
            saved,
            std::fs::read_to_string(dir.join("connection.env")).unwrap()
        );
        let connections = Connections::default();
        let detected = connections.detect(&dir).unwrap();
        let http = &detected["http"];
        assert_eq!(http["model"], "anthropic/claude-sonnet-4");
        assert_eq!(http["baseUrl"], "https://openrouter.ai/api/v1");
        assert_eq!(http["local"], false);
        assert_eq!(http["hasKey"], true);
        assert!(!detected.to_string().contains("sk-old-key"));
        assert!(!detected.to_string().contains("fh_secret_123"));

        let err = Endpoint::save(
            &dir,
            HttpConnectionInput {
                base_url: "https://openrouter.ai/api/v1".into(),
                model: "qwen2.5:14b".into(),
                local_only: true,
            },
        )
        .unwrap_err();
        assert_eq!(err, "error.local");

        let local = || HttpConnectionInput {
            base_url: "http://127.0.0.1:11434/v1".into(),
            model: "qwen2.5:14b".into(),
            local_only: true,
        };
        assert!(Endpoint::from_input(&dir, &local()).is_err());
        assert_eq!(
            Endpoint::save(&dir, local()).unwrap_err(),
            "error.envEndpoint"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("connection.env")).unwrap(),
            saved
        );
        std::fs::write(dir.join("connection.env"), saved.replace("sk-old-key", "")).unwrap();
        Endpoint::save(&dir, local()).unwrap();
        let detected2 = connections.detect(&dir).unwrap();
        assert_eq!(detected2["http"]["local"], true);
        assert_eq!(detected2["http"]["hasKey"], false);
        assert_eq!(detected2["http"]["baseUrl"], "http://127.0.0.1:11434/v1");

        assert!(Endpoint::save(
            &dir,
            HttpConnectionInput {
                base_url: "http://127.0.0.1:11434/v1".into(),
                model: "bad\nFINNHUB_API_KEY=evil".into(),
                local_only: true,
            },
        )
        .is_err());

        let mut draft = local();
        draft.model = "$FINNHUB_API_KEY".into();
        Endpoint::save(&dir, draft).unwrap();
        assert_eq!(Endpoint::read(&dir).unwrap().model, "$FINNHUB_API_KEY");
        assert!(serde_json::from_value::<HttpConnectionInput>(json!({
            "baseUrl":"https://example.org","model":"x","apiKey":"ignored"
        }))
        .is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
