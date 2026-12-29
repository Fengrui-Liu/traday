use super::{dashboards, Request, Result};
use crate::{scripts, sources::Sources, tools::Caller};
use serde_json::{json, Value};
use std::collections::HashSet;

pub(super) const MAX_HTTP_CALLS: usize = 12;
pub(super) const MAX_RESULT_BYTES: usize = 320 * 1024;
const MAX_TOOL_BYTES: usize = 64 * 1024;

// The dashboard retains the full result. Keep the model's trial within its
// own message limit even if a single row is very large.
fn trial_preview(data: Value) -> Value {
    if data.to_string().len() <= MAX_TOOL_BYTES {
        return data;
    }
    let rows = data["rows"].as_array().unwrap();
    let mut preview = json!({
        "source": data["source"], "provider": data["provider"],
        "columns": data["columns"], "asOf": data["asOf"],
        "count": rows.len(), "rows": &rows[..rows.len().min(2)],
        "fields": data.as_object().unwrap().keys().collect::<Vec<_>>(),
        "truncated": true
    });
    if preview.to_string().len() > MAX_TOOL_BYTES {
        preview =
            json!({"source": data["source"], "count": rows.len(), "rows": [], "truncated": true});
    }
    if let Some(cache) = data.get("secCache") {
        preview["secCache"] = cache.clone();
    }
    preview
}

/// A short-lived adapter. No provider chooses its caller, report date or access epoch.
pub(super) struct AgentTools<'a> {
    sources: &'a Sources,
    pub(super) request: &'a Request,
    pub presentation: Option<Value>,
    pub definitions: Value,
    pub queried: std::collections::BTreeSet<String>,
    pub scripts: std::collections::BTreeMap<String, scripts::Script>,
    calls: HashSet<String>,
    pub emit: &'a (dyn Fn(Value) + Sync),
    pub builder: dashboards::Builder,
    pub method: Option<crate::methods::Suggestion>,
    pub journal: Option<crate::journal::JournalProposal>,
    pub financials_receipts: Vec<Value>,
}
pub(super) struct Outcome {
    pub success: bool,
    pub data: Value,
}
impl Outcome {
    pub fn codex(&self, structured: bool) -> Value {
        if !structured {
            json!({"success":self.success,"contentItems":[{"type":"inputText","text":self.data.to_string()}]})
        } else if self.success {
            json!({"success":true,"structuredContent":self.data})
        } else {
            json!({"success":false,"errorMessage":self.data["error"]})
        }
    }
}

fn persistent_session(provider: &str) -> bool {
    matches!(provider, "codex" | "claude" | "antigravity")
}

impl<'a> AgentTools<'a> {
    pub fn new(sources: &'a Sources, request: &'a Request) -> Result<Self> {
        let mut definitions = sources.descriptors(Caller::Agent, request.epoch)?;
        if definitions.as_array().unwrap().iter().any(|tool| {
            tool["callers"]
                .as_array()
                .is_some_and(|cs| cs.iter().any(|c| c == "dashboard"))
        }) {
            definitions
                .as_array_mut()
                .unwrap()
                .push(scripts::definition());
        }
        definitions
            .as_array_mut()
            .unwrap()
            .extend(dashboards::definitions());
        definitions
            .as_array_mut()
            .unwrap()
            .extend(request.research.tools());
        definitions
            .as_array_mut()
            .unwrap()
            .extend(request.journal.tools());
        definitions
            .as_array_mut()
            .unwrap()
            .extend(request.news.tools());
        if sources
            .authorized(request.epoch)
            .is_ok_and(|t| t.contains_key("company_financials"))
        {
            definitions
                .as_array_mut()
                .unwrap()
                .push(crate::financials::save_tool_definition());
        }
        // All providers submit OpenUI previews & patches via traday_present so the host
        // validates syntax/AST/tool-authorization immediately and returns autofix feedback.
        definitions.as_array_mut().unwrap().push(json!({
            "name":"traday_present","description":"仅用于本轮 Traday 窗口的图表或看板草稿。提交 OpenUI 供宿主即时校验；通过后再用自然语言简短回复。不会自动保存。",
            "parameters":{"type":"object","additionalProperties":false,"required":["action","library","title","source"],
              "properties":{"action":{"type":"string","enum":["preview","patch"]},"library":{"type":"string","enum":["intelligent-ui","dashboard"]},"title":{"type":"string"},"source":{"type":"string"}}},
            "callers":["agent"]
        }));
        if sources.access(request.epoch)?
            && (persistent_session(&request.provider) || request.question.contains("https://"))
        {
            definitions.as_array_mut().unwrap().push(json!({
             "name":"request_connection","description":"用户给出了完整公开 HTTPS JSON 表地址并要求接入时使用。按用户原文提供 url 和名称 name，数组路径 path 用 JSON Pointer，根数组用空字符串。仅创建连接申请，不发送网络请求。",
             "parameters":crate::tools::parameters::<crate::sources::Endpoint>(),
             "callers":["agent"]
            }));
        }
        Ok(Self {
            definitions,
            ..Self::empty(sources, request)
        })
    }

    pub fn empty(sources: &'a Sources, request: &'a Request) -> Self {
        Self {
            sources,
            request,
            definitions: json!([]),
            emit: &|_| {},
            builder: Default::default(),
            method: None,
            journal: None,
            financials_receipts: Vec::new(),
            presentation: None,
            calls: HashSet::new(),
            queried: Default::default(),
            scripts: Default::default(),
        }
    }
    pub fn codex(&self) -> Value {
        Value::Array(
            self.definitions
                .as_array()
                .unwrap()
                .iter()
                .chain(self.request.research.registration().iter().filter(|d| {
                    persistent_session(&self.request.provider)
                        && !self.definitions.as_array().unwrap().is_empty()
                        && !self
                            .definitions
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|x| x["name"] == d["name"])
                }))
                .map(|d| {
                    json!({
                        "type":"function","name":d["name"],"description":d["description"],
                        "inputSchema":d["parameters"],"deferLoading":false
                    })
                })
                .collect(),
        )
    }
    pub fn mcp_tools(&self) -> Value {
        Value::Array(
            self.definitions
                .as_array()
                .unwrap()
                .iter()
                .chain(self.request.research.registration().iter().filter(|d| {
                    persistent_session(&self.request.provider)
                        && !self.definitions.as_array().unwrap().is_empty()
                        && !self
                            .definitions
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|x| x["name"] == d["name"])
                }))
                .map(|d| {
                    json!({
                        "name":d["name"],"description":d["description"],
                        "inputSchema":d["parameters"]
                    })
                })
                .collect(),
        )
    }
    pub fn chat_completions(&self) -> Value {
        Value::Array(self.definitions.as_array().unwrap().iter().map(|d| json!({
            "type":"function","function":{"name":d["name"],"description":d["description"],
                                           "parameters":d["parameters"]}
        })).collect())
    }
    pub fn check(&self) -> Result<()> {
        self.sources.access(self.request.epoch).map(|_| ())
    }
    // Native searches are progress events only. They never grant a chart a
    // data binding, consume an app query, or expose the query text in chat.
    pub fn web_search_progress(&self, id: &str, completed: bool) {
        let call = format!("{}-search-{id}", self.request.run_id);
        if completed {
            (self.emit)(json!({"type":"TOOL_CALL_RESULT","toolCallId":call,
                "messageId":format!("{call}-result"),"content":"{}"}));
        } else {
            (self.emit)(
                json!({"type":"TOOL_CALL_START","toolCallId":call,"toolCallName":"web_search"}),
            );
            (self.emit)(json!({"type":"TOOL_CALL_ARGS","toolCallId":call,"delta":"{}"}));
            (self.emit)(json!({"type":"TOOL_CALL_END","toolCallId":call}));
        }
    }
    pub async fn call(&mut self, id: &str, name: &str, args: Value) -> Result<Outcome> {
        self.check()?;
        if self.definitions.as_array().is_none_or(|v| v.is_empty()) {
            return Err("表结构设计不允许使用工具".into());
        }
        // Codex owns its native turn loop. The HTTP adapter drives its own
        // retries and caps them separately from per-query authorization.
        if self.request.provider == "http" && self.calls.len() >= MAX_HTTP_CALLS {
            return Err("本轮数据调用已达上限，请缩小查询范围".into());
        }
        if id.is_empty() || id.len() > 512 || !self.calls.insert(id.into()) {
            return Err("模型的工具调用 ID 缺失或重复".into());
        }
        if name == "traday_present" {
            let tool_id = format!("{}-tool-{}", self.request.run_id, self.calls.len());
            let summary = json!({
                "action": args["action"],
                "library": args["library"],
                "title": args["title"]
            });
            (self.emit)(json!({"type":"TOOL_CALL_START","toolCallId":tool_id,"toolCallName":name}));
            (self.emit)(
                json!({"type":"TOOL_CALL_ARGS","toolCallId":tool_id,"delta":summary.to_string()}),
            );
            (self.emit)(json!({"type":"TOOL_CALL_END","toolCallId":tool_id}));
            let outcome = self.validate_presentation(&args)?;
            let receipt = if outcome.success {
                json!({"title": args["title"], "pending": true})
            } else {
                outcome.data.clone()
            };
            (self.emit)(json!({
                "type": "TOOL_CALL_RESULT",
                "messageId": format!("{tool_id}-result"),
                "toolCallId": tool_id,
                "content": receipt.to_string(),
                "isError": !outcome.success,
                "error": receipt.get("error")
            }));
            return Ok(outcome);
        }
        let tool_id = format!("{}-tool-{}", self.request.run_id, self.calls.len());
        let managing = dashboards::manages(name);
        (self.emit)(json!({"type":"TOOL_CALL_START","toolCallId":tool_id,"toolCallName":name}));
        (self.emit)(json!({"type":"TOOL_CALL_ARGS","toolCallId":tool_id,"delta":args.to_string()}));
        (self.emit)(json!({"type":"TOOL_CALL_END","toolCallId":tool_id}));
        let result = if name == scripts::CREATE {
            // The trial and a saved dashboard use exactly the same runtime.
            // Failed scripts never enter a proposal, even for an HTTP model.
            scripts::create(self.sources, args, &self.request.date, self.request.epoch)
                .await
                .map(|(script, data)| {
                    self.queried.insert(script.name.clone());
                    self.scripts.insert(script.name.clone(), script);
                    trial_preview(data)
                })
        } else if name == "read_research_methods" {
            self.request.research.read(args)
        } else if name == "read_journal" {
            self.request.journal.read(args)
        } else if name == "read_news" {
            self.request.news.read(args)
        } else if name == "save_company_financials" {
            if !self
                .sources
                .authorized(self.request.epoch)
                .is_ok_and(|t| t.contains_key("company_financials"))
            {
                Err("公司财报库未启用".into())
            } else {
                crate::financials::save_batch(&self.sources.warehouse, args, &self.request.provider)
                    .inspect(|receipt| {
                        self.queried.insert("company_financials".into());
                        self.financials_receipts.push(receipt.clone());
                    })
            }
        } else if name == "propose_journal_entry" {
            self.request
                .journal
                .proposal(args, &self.request.date)
                .map(|draft| {
                    self.journal = Some(draft);
                    json!({
                        "pending": true,
                        "saved": false,
                        "next": "请用户在投资日记确认卡片中核对三档目标价、立场和复核日期，确认后再写入本机数据库。"
                    })
                })
        } else if name == "propose_method" {
            self.request
                .research
                .proposal(args, &self.request.question)
                .map(|draft| {
                    self.method = Some(draft);
                    json!({
                        "pending": true,
                        "saved": false,
                        "next":"请用户核对方法草稿，确认后才能保存。"
                    })
                })
        } else if name == "request_connection" && self.sources.access(self.request.epoch)? {
            if self.builder.plan.is_some() {
                Err("本轮已有待确认操作".into())
            } else {
                crate::sources::Endpoint::proposal(args,&self.request.question).map(|plan|{
                    self.builder.plan=Some(plan);
                    json!({"pending":true,"connected":false,"next":"用 answer 请用户核对连接。确认后可在新对话中读取该来源。"})
                })
            }
        } else if managing {
            self.builder.call(&self.request.workspace, name, &args)
        } else {
            self.sources
                .run(
                    Caller::Agent,
                    name,
                    args,
                    &self.request.date,
                    self.request.epoch,
                )
                .await
        };
        self.check()?;
        let outcome = match result {
            Ok(data)
                if data.to_string().len()
                    <= if managing {
                        MAX_RESULT_BYTES
                    } else {
                        MAX_TOOL_BYTES
                    } =>
            {
                if name != scripts::CREATE && data["rows"].is_array() {
                    self.queried.insert(name.to_owned());
                }
                Outcome {
                    success: true,
                    data,
                }
            }
            failure => {
                let message = failure
                    .err()
                    .unwrap_or_else(|| "数据过多，请缩小查询范围".into());
                Outcome {
                    success: false,
                    data: json!({"error":message}),
                }
            }
        };
        let data = &outcome.data;
        let mut receipt = if !outcome.success {
            data.clone()
        } else if let Some(rows) = data["rows"].as_array() {
            let count = if name == scripts::CREATE && data["truncated"] == true {
                data["count"].as_u64().unwrap_or(rows.len() as u64)
            } else {
                rows.len() as u64
            };
            json!({"provider":data["provider"],"asOf":data["asOf"],"rows":count,"columns":data["columns"],"truncated":data["truncated"]})
        } else if let Some(entries) = data.as_array() {
            json!({"count":entries.len()})
        } else {
            json!({"title":data["title"],"pending":data["pending"]})
        };
        if let Some(cache) = data.get("secCache") {
            receipt["secCache"] = cache.clone();
        }
        (self.emit)(
            json!({"type":"TOOL_CALL_RESULT","messageId":format!("{tool_id}-result"),"toolCallId":tool_id,"content":receipt.to_string(),"isError":!outcome.success,"error":receipt.get("error")}),
        );
        Ok(outcome)
    }

    fn validate_presentation(&mut self, args: &Value) -> Result<Outcome> {
        let Some(action) = args["action"]
            .as_str()
            .filter(|v| matches!(*v, "preview" | "patch"))
        else {
            return Ok(Outcome {
                success: false,
                data: json!({"error":"action 必须是 preview 或 patch"}),
            });
        };
        let Some(library) = args["library"]
            .as_str()
            .filter(|v| matches!(*v, "dashboard" | "intelligent-ui"))
        else {
            return Ok(Outcome {
                success: false,
                data: json!({"error":"library 必须是 dashboard 或 intelligent-ui"}),
            });
        };
        let Some(title) = args["title"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 80)
        else {
            return Ok(Outcome {
                success: false,
                data: json!({"error":"请提供 1-80 字以内的 title"}),
            });
        };
        let Some(source) = args["source"]
            .as_str()
            .map(str::trim)
            .filter(|v| !v.is_empty() && v.len() <= 262_144)
        else {
            return Ok(Outcome {
                success: false,
                data: json!({"error":"source 不能为空且不能超过 256 KB"}),
            });
        };
        if let Some(plan) = &self.builder.plan {
            match plan["op"].as_str() {
                Some("create") if action != "preview" || library != "dashboard" => {
                    return Ok(Outcome {
                        success: false,
                        data: json!({"error":"已调用 create_dashboard，请使用 action='preview' 且 library='dashboard' 重新调用 traday_present"}),
                    });
                }
                Some("edit") if action != "patch" || library != "dashboard" => {
                    return Ok(Outcome {
                        success: false,
                        data: json!({"error":"已调用 edit_dashboard，请使用 action='patch' 且 library='dashboard' 重新调用 traday_present"}),
                    });
                }
                _ => {}
            }
        } else if action == "patch" {
            return Ok(Outcome {
                success: false,
                data: json!({"error":"使用 patch 前必须先调用 read_dashboard 与 edit_dashboard"}),
            });
        }

        let mut base: Option<&str> = None;
        let mut all_scripts: Vec<String> = self.scripts.keys().cloned().collect();
        let mut existing_queries: HashSet<String> = HashSet::new();
        if action == "patch" {
            let target_id = self
                .builder
                .plan
                .as_ref()
                .and_then(|p| p["dashboard"].as_str())
                .unwrap_or(self.request.current.as_str());
            if let Some(board) = self.request.workspace["boards"]
                .as_array()
                .and_then(|arr| arr.iter().find(|b| b["id"].as_str() == Some(target_id)))
            {
                base = board["program"]["openUI"].as_str();
                for s in board["program"]["scripts"].as_array().into_iter().flatten() {
                    if let Some(name) = s["name"].as_str() {
                        if !all_scripts.iter().any(|x| x == name) {
                            all_scripts.push(name.to_owned());
                        }
                    }
                }
                if let Some(b) = base {
                    if let Ok(qs) = crate::openui::validate(&crate::openui::ValidationInput {
                        action: "preview",
                        library,
                        source: b,
                        base: None,
                        allowed_tools: None,
                        scripts: &all_scripts,
                        allow_text_citations: false,
                    }) {
                        existing_queries.extend(qs);
                    }
                }
            }
        }

        let dashboard_tools = self
            .sources
            .descriptors(Caller::Dashboard, self.request.epoch)?;
        let mut allowed_tools: Vec<String> = dashboard_tools
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| d["name"].as_str().map(str::to_owned))
            .collect();
        for existing in &existing_queries {
            if !allowed_tools.iter().any(|x| x == existing) {
                allowed_tools.push(existing.clone());
            }
        }
        for s in &all_scripts {
            if !allowed_tools.iter().any(|x| x == s) {
                allowed_tools.push(s.clone());
            }
        }

        let validation = crate::openui::validate(&crate::openui::ValidationInput {
            action,
            library,
            source,
            base,
            allowed_tools: Some(&allowed_tools),
            scripts: &all_scripts,
            allow_text_citations: true,
        });
        let queries = match validation {
            Ok(qs) => qs,
            Err(diag) => {
                return Ok(Outcome {
                    success: false,
                    data: json!({
                        "error": format!("OpenUI 校验未通过，请根据错误修正源码后重新调用 traday_present：{diag}")
                    }),
                });
            }
        };
        if let Some(unqueried) = queries
            .iter()
            .find(|q| !self.queried.contains(*q) && !existing_queries.contains(*q))
        {
            return Ok(Outcome {
                success: false,
                data: json!({
                    "error": format!("OpenUI 引用了本轮尚未查询成功的数据工具 `{unqueried}`，请先调用 `{unqueried}` 获取真实数据后再重新调用 traday_present")
                }),
            });
        }
        self.presentation = Some(json!({
            "action": action,
            "library": library,
            "title": title,
            "source": source
        }));
        Ok(Outcome {
            success: true,
            data: json!({"pending": true, "saved": false}),
        })
    }
}

#[cfg(test)]
#[test]
fn trial_preview_bounds_a_single_row() {
    let data = json!({"source": "calc_trial", "rows": [{"text":"x".repeat(MAX_TOOL_BYTES)}]});
    let preview = trial_preview(data);
    assert_eq!(preview["count"], 1);
    assert_eq!(preview["truncated"], true);
    assert!(preview.to_string().len() <= MAX_TOOL_BYTES);
}
