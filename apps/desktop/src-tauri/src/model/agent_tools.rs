use super::{dashboards, Provider, Request, Result};
use crate::{
    scripts,
    sources::Sources,
    tools::{Caller, ToolSpec},
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum PresentAction {
    Preview,
    Patch,
}

impl PresentAction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Preview => "preview",
            Self::Patch => "patch",
        }
    }
}

#[derive(Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
enum PresentLibrary {
    #[serde(rename = "intelligent-ui")]
    IntelligentUi,
    #[serde(rename = "dashboard")]
    Dashboard,
}

impl PresentLibrary {
    fn as_str(self) -> &'static str {
        match self {
            Self::IntelligentUi => "intelligent-ui",
            Self::Dashboard => "dashboard",
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PresentArgs {
    action: PresentAction,
    library: PresentLibrary,
    #[schemars(length(min = 1, max = 80))]
    title: String,
    #[schemars(length(min = 1, max = 262144))]
    source: String,
}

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
    pub definitions: Vec<ToolSpec>,
    pub queried: std::collections::BTreeSet<String>,
    pub scripts: std::collections::BTreeMap<String, scripts::Script>,
    calls: HashSet<String>,
    pub emit: &'a (dyn Fn(Value) + Sync),
    pub builder: dashboards::Builder,
    pub method: Option<crate::methods::Suggestion>,
    pub journal: Option<crate::journal::JournalProposal>,
    pub journal_day: Option<crate::journal::JournalDayProposal>,
    pub portfolio_plan: Option<crate::portfolio::PortfolioPlanProposal>,
    pub financials_receipts: Vec<Value>,
    pub portfolio_receipts: Vec<Value>,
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

impl<'a> AgentTools<'a> {
    fn table_enabled(&self, table: &str) -> bool {
        self.sources
            .authorized(self.request.epoch)
            .is_ok_and(|t| t.contains_key(table))
    }

    pub fn new(sources: &'a Sources, request: &'a Request) -> Result<Self> {
        let mut definitions = sources.tool_specs(Caller::Agent, request.epoch)?;
        if !sources.finnhub_configured() {
            definitions.retain(|t| t.connection.as_deref() != Some("finnhub"));
        }
        if definitions.iter().any(|t| t.has_caller(Caller::Dashboard)) {
            definitions.push(scripts::definition());
        }
        definitions.extend(dashboards::definitions());
        definitions.extend(request.research.tools());
        definitions.extend(request.journal.tools());
        definitions.extend(request.news.tools());
        let authorized = sources.authorized(request.epoch).ok();
        if authorized
            .as_ref()
            .is_some_and(|t| t.contains_key("company_financials"))
        {
            definitions.push(crate::financials::save_tool_definition());
        }
        if authorized
            .as_ref()
            .is_some_and(|t| t.contains_key("portfolio_holdings"))
        {
            definitions.push(crate::portfolio::save_tool_definition());
            definitions.push(crate::portfolio::propose_plan_tool_definition());
        }
        let en = super::is_english_locale(&request.locale);
        // All providers submit OpenUI previews & patches via traday_present so the host
        // validates syntax/AST/tool-authorization immediately and returns autofix feedback.
        definitions.push(ToolSpec::agent::<PresentArgs>(
            "traday_present",
            if en {
                "Submit an OpenUI chart or dashboard draft for this Traday window. The host validates it immediately; after it succeeds, reply briefly in plain language. Never auto-saves."
            } else {
                "仅用于本轮 Traday 窗口的图表或看板草稿。提交 OpenUI 供宿主即时校验；通过后再用自然语言简短回复。不会自动保存。"
            },
        ));
        if sources.access(request.epoch)?
            && (request.provider.is_cli() || request.question.contains("https://"))
        {
            definitions.push(ToolSpec::agent::<crate::sources::Endpoint>(
                "request_connection",
                if en {
                    "Use when the user provides a full public HTTPS JSON table URL and asks to connect it. Pass the exact `url`, `name`, and JSON Pointer `path` (empty string for a top-level array). Creates a pending connection request only without fetching."
                } else {
                    "用户给出了完整公开 HTTPS JSON 表地址并要求接入时使用。按用户原文提供 url 和名称 name，数组路径 path 用 JSON Pointer，根数组用空字符串。仅创建连接申请，不发送网络请求。"
                },
            ));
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
            definitions: Vec::new(),
            emit: &|_| {},
            builder: Default::default(),
            method: None,
            journal: None,
            journal_day: None,
            portfolio_plan: None,
            financials_receipts: Vec::new(),
            portfolio_receipts: Vec::new(),
            presentation: None,
            calls: HashSet::new(),
            queried: Default::default(),
            scripts: Default::default(),
        }
    }

    fn registered_tools(&self) -> Vec<ToolSpec> {
        let mut out = self.definitions.clone();
        if self.request.provider.is_cli() && !out.is_empty() {
            for extra in self.request.research.registration() {
                if !out.iter().any(|x| x.name == extra.name) {
                    out.push(extra);
                }
            }
        }
        out
    }

    pub fn codex(&self) -> Value {
        Value::Array(
            self.registered_tools()
                .iter()
                .map(ToolSpec::to_codex_value)
                .collect(),
        )
    }

    pub fn mcp_tools(&self) -> Value {
        Value::Array(
            self.registered_tools()
                .iter()
                .map(ToolSpec::to_mcp_value)
                .collect(),
        )
    }

    pub fn chat_completions(&self) -> Value {
        Value::Array(
            self.definitions
                .iter()
                .map(ToolSpec::to_chat_completion_value)
                .collect(),
        )
    }
    pub fn check(&self) -> Result<()> {
        self.sources.access(self.request.epoch).map(|_| ())
    }
    // Native searches are progress events only. They never grant a chart a
    // data binding, consume an app query, or expose the query text in chat.
    pub fn web_search_progress(&self, id: &str, completed: bool) {
        emit_web_search_progress(self.emit, &self.request.run_id, id, completed);
    }

    // External CLI MCP/Connector calls (e.g. IBKR Connector) are progress events only.
    // Never expose raw arguments/payloads or grant chart bindings until normalized via Traday tools.
    pub fn external_mcp_progress(&self, id: &str, label: &str, completed: bool, failed: bool) {
        emit_external_mcp_progress(
            self.emit,
            &self.request.run_id,
            id,
            label,
            completed,
            failed,
        );
    }
    fn emit_tool_start(&self, tool_id: &str, name: &str, args: &Value) {
        (self.emit)(json!({"type":"TOOL_CALL_START","toolCallId":tool_id,"toolCallName":name}));
        (self.emit)(json!({"type":"TOOL_CALL_ARGS","toolCallId":tool_id,"delta":args.to_string()}));
        (self.emit)(json!({"type":"TOOL_CALL_END","toolCallId":tool_id}));
    }

    fn emit_tool_result(&self, tool_id: &str, receipt: &Value, is_error: bool) {
        (self.emit)(json!({
            "type": "TOOL_CALL_RESULT",
            "messageId": format!("{tool_id}-result"),
            "toolCallId": tool_id,
            "content": receipt.to_string(),
            "isError": is_error,
            "error": receipt.get("error")
        }));
    }

    fn receipt_for(name: &str, data: &Value, err_receipt: Option<Value>) -> Value {
        let mut receipt = if let Some(err_receipt) = err_receipt {
            err_receipt
        } else if let Some(rows) = data["rows"].as_array() {
            let count = if name == scripts::CREATE && data["truncated"] == true {
                data["count"].as_u64().unwrap_or(rows.len() as u64)
            } else {
                rows.len() as u64
            };
            json!({"provider":data["provider"],"asOf":data["asOf"],"rows":count,"columns":data["columns"],"truncated":data["truncated"]})
        } else if let Some(entries) = data.as_array() {
            json!({"count":entries.len()})
        } else if name == "sync_portfolio" && data["saved"] == true {
            json!({
                "saved": true,
                "broker": data["broker"],
                "account": data["accountName"],
                "positions": data["summary"]["positionsCount"],
                "asOf": data["asOf"]
            })
        } else if name == "save_company_financials" && data["saved"] == true {
            json!({
                "saved": true,
                "symbols": data["symbols"],
                "periods": data["items"].as_array().map(Vec::len).unwrap_or(0)
            })
        } else {
            json!({"title":data["title"],"pending":data["pending"]})
        };
        if let Some(cache) = data.get("secCache") {
            receipt["secCache"] = cache.clone();
        }
        receipt
    }

    pub async fn call(&mut self, id: &str, name: &str, args: Value) -> Result<Outcome> {
        self.check()?;
        if self.definitions.is_empty() {
            return Err("error.toolsNotAllowedInSchema".into());
        }
        // Codex owns its native turn loop. The HTTP adapter drives its own
        // retries and caps them separately from per-query authorization.
        if self.request.provider == Provider::Http && self.calls.len() >= MAX_HTTP_CALLS {
            return Err("error.toolCallLimit".into());
        }
        if id.is_empty() || id.len() > 512 || !self.calls.insert(id.into()) {
            return Err("error.toolCallIdInvalid".into());
        }
        let tool_id = format!("{}-tool-{}", self.request.run_id, self.calls.len());
        if name == "traday_present" {
            let summary = json!({
                "action": args["action"],
                "library": args["library"],
                "title": args["title"]
            });
            self.emit_tool_start(&tool_id, name, &summary);
            let (outcome, ui_error_receipt) = self.validate_presentation(&args)?;
            let receipt = if outcome.success {
                json!({"title": args["title"], "pending": true})
            } else {
                ui_error_receipt.unwrap_or_else(|| outcome.data.clone())
            };
            self.emit_tool_result(&tool_id, &receipt, !outcome.success);
            return Ok(outcome);
        }
        let managing = dashboards::manages(name);
        self.emit_tool_start(&tool_id, name, &args);
        let en = super::is_english_locale(&self.request.locale);
        let result = match name {
            n if n == scripts::CREATE => {
                // The trial and a saved dashboard use exactly the same runtime.
                // Failed scripts never enter a proposal, even for an HTTP model.
                scripts::create(self.sources, args, &self.request.date, self.request.epoch)
                    .await
                    .map(|(script, data)| {
                        self.queried.insert(script.name.clone());
                        self.scripts.insert(script.name.clone(), script);
                        trial_preview(data)
                    })
            }
            "read_research_methods" => self.request.research.read(args),
            "read_journal" => self.request.journal.read(args),
            "read_news" => self.request.news.read(args),
            "save_company_financials" => {
                if !self.table_enabled("company_financials") {
                    Err("error.financialsDisabled".into())
                } else {
                    crate::financials::save_batch(
                        &self.sources.warehouse,
                        args,
                        self.request.provider.as_str(),
                    )
                    .inspect(|receipt| {
                        self.queried.insert("company_financials".into());
                        self.financials_receipts.push(receipt.clone());
                    })
                }
            }
            "sync_portfolio" => {
                if !self.table_enabled("portfolio_holdings") {
                    Err("error.portfolioDisabled".into())
                } else {
                    crate::portfolio::sync_batch(
                        &self.sources.warehouse,
                        args,
                        self.request.provider.as_str(),
                    )
                    .inspect(|receipt| {
                        self.queried.insert("portfolio_holdings".into());
                        self.queried.insert("portfolio_snapshots".into());
                        self.portfolio_receipts.push(receipt.clone());
                    })
                }
            }
            "propose_journal_entry" => self
                .request
                .journal
                .proposal(args, &self.request.date, self.sources.store.as_ref())
                .map(|draft| {
                    self.journal = Some(draft);
                    json!({
                        "pending": true,
                        "saved": false,
                        "next": if en {
                            "Ask the user to review the targets, direction, claims, stance, and review date in the journal confirmation card before saving."
                        } else {
                            "请用户在投资日记确认卡片中核对立场、研究方向、目标价与可组合预测断言、复核日期，确认后再写入本机数据库。"
                        }
                    })
                }),
            "propose_journal_day" => self
                .request
                .journal
                .day_proposal(args, &self.request.date)
                .map(|draft| {
                    self.journal_day = Some(draft);
                    json!({
                        "pending": true,
                        "saved": false,
                        "next": if en {
                            "Ask the user to review the daily macro judgments and shared events in the confirmation card before saving."
                        } else {
                            "请用户在交易日分层研判确认卡片中核对宏观判断与共享事件，确认后再写入本机数据库。"
                        }
                    })
                }),
            "propose_portfolio_plan" => {
                if !self.table_enabled("portfolio_holdings") {
                    Err("error.portfolioDisabled".into())
                } else {
                    crate::portfolio::build_portfolio_plan_proposal(
                        self.sources,
                        self.request.epoch,
                        args,
                    )
                    .await
                    .map(|draft| {
                        let summary = json!({
                            "pending": true,
                            "saved": false,
                            "title": draft.title,
                            "policyMode": draft.policy_mode,
                            "policyPassed": draft.policy_passed,
                            "violationsCount": draft.policy_violations.len(),
                            "next": if en {
                                "Ask the user to review the 3-way allocation diff, risk impact, and policy check in the portfolio plan card before saving."
                            } else {
                                "请用户在目标组合方案确认卡片中核对三方仓位对照、风险变化与约束检查，确认后再保存版本。"
                            }
                        });
                        self.portfolio_plan = Some(draft);
                        summary
                    })
                }
            }
            "propose_method" => self
                .request
                .research
                .proposal(args, &self.request.question)
                .map(|draft| {
                    self.method = Some(draft);
                    json!({
                        "pending": true,
                        "saved": false,
                        "next": if en {
                            "Ask the user to review the method draft before saving."
                        } else {
                            "请用户核对方法草稿，确认后才能保存。"
                        }
                    })
                }),
            "request_connection" if self.sources.access(self.request.epoch)? => {
                if self.builder.plan.is_some() {
                    Err("error.toolPendingAction".into())
                } else {
                    crate::sources::Endpoint::proposal(args, &self.request.question).map(|plan| {
                        self.builder.plan = Some(plan);
                        json!({
                            "pending": true,
                            "connected": false,
                            "next": if en {
                                "Reply with a brief answer asking the user to review the connection request."
                            } else {
                                "用 answer 请用户核对连接。确认后可在新对话中读取该来源。"
                            }
                        })
                    })
                }
            }
            _ if managing => self.builder.call(&self.request.workspace, name, &args),
            _ => {
                self.sources
                    .run(
                        Caller::Agent,
                        name,
                        args,
                        &self.request.date,
                        self.request.epoch,
                    )
                    .await
            }
        };
        self.check()?;
        let (outcome, ui_error_receipt) = match result {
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
                (
                    Outcome {
                        success: true,
                        data,
                    },
                    None,
                )
            }
            failure => {
                let raw = failure
                    .err()
                    .unwrap_or_else(|| "error.toolResultTooLarge".into());
                let (model_error, receipt) = self.format_tool_error(&raw);
                (
                    Outcome {
                        success: false,
                        data: json!({"error": model_error}),
                    },
                    Some(receipt),
                )
            }
        };
        let receipt = Self::receipt_for(name, &outcome.data, ui_error_receipt);
        self.emit_tool_result(&tool_id, &receipt, !outcome.success);
        Ok(outcome)
    }

    fn format_tool_error(&self, raw: &str) -> (String, Value) {
        use crate::warehouse::transport::SecError;
        let sec_err = SecError::from_code(raw);
        let sec_wait = if matches!(sec_err, Some(SecError::Cooldown | SecError::RateLimited)) {
            self.sources.warehouse.sec_cooldown_remaining_secs()
        } else {
            None
        };
        let mut receipt = json!({"error": raw});
        if let Some(secs) = sec_wait {
            receipt["retryAfterSeconds"] = json!(secs);
        }
        let model_error = match sec_err {
            Some(SecError::Cooldown) => {
                let wait_text = sec_wait
                    .map(|s| format!(" (~{s}s remaining)"))
                    .unwrap_or_default();
                format!(
                    "sec.cooldown: SEC EDGAR is in rate-limit cooldown{wait_text} across www.sec.gov and data.sec.gov. Do not retry any SEC tools (reports, sec_filings_list, sec_company_facts, sec_insider_trades) in this turn; use cached local tables or public research instead."
                )
            }
            Some(SecError::RateLimited) => {
                let wait_text = sec_wait
                    .map(|s| format!(" (~{s}s cooldown)"))
                    .unwrap_or_else(|| " (10-minute cooldown)".into());
                format!(
                    "sec.rateLimited: SEC EDGAR rate limit reached{wait_text}. Do not retry any SEC tools in this turn; use cached local tables or public research instead."
                )
            }
            Some(SecError::Undeclared) => {
                "sec.undeclared: SEC EDGAR rejected the request (HTTP 403 undeclared automated tool). Do not retry SEC tools in this turn; suggest configuring a contact email in Settings -> Data Sources -> SEC EDGAR.".into()
            }
            Some(SecError::Forbidden) => {
                "sec.forbidden: SEC EDGAR denied access (HTTP 403). Do not retry SEC tools in this turn; use cached local tables or public research instead.".into()
            }
            Some(SecError::Disabled) => {
                "sec.disabled: SEC EDGAR data source is disabled in Traday settings. Do not retry SEC tools in this turn.".into()
            }
            Some(SecError::Unavailable) => raw.to_owned(),
            None if raw == "finnhub.missingKey" => {
                "finnhub.missingKey: FINNHUB_API_KEY is not configured in Traday Settings -> Data Sources -> Finnhub. Do not retry Finnhub tools in this turn; use other available tools or public research instead.".into()
            }
            None => raw.to_owned(),
        };
        (model_error, receipt)
    }

    fn validate_presentation(&mut self, args: &Value) -> Result<(Outcome, Option<Value>)> {
        let parsed: PresentArgs = match crate::tools::parse_validated(args.clone()) {
            Ok(v) => v,
            Err(error) => {
                return Ok((
                    Outcome {
                        success: false,
                        data: json!({"error": error}),
                    },
                    Some(json!({"error": error})),
                ));
            }
        };
        let action = parsed.action.as_str();
        let library = parsed.library.as_str();
        let title = parsed.title.trim();
        let source = parsed.source.trim();
        if title.is_empty() || source.is_empty() {
            return Ok((
                Outcome {
                    success: false,
                    data: json!({"error":"`title` and `source` cannot be blank"}),
                },
                Some(json!({"error": "error.presentBlankFields"})),
            ));
        }
        if let Some(plan) = &self.builder.plan {
            match plan["op"].as_str() {
                Some("create") if action != "preview" || library != "dashboard" => {
                    return Ok((
                        Outcome {
                            success: false,
                            data: json!({"error":"After calling `create_dashboard`, call `traday_present` with action='preview' and library='dashboard'"}),
                        },
                        Some(json!({"error": "error.presentNeedPreview"})),
                    ));
                }
                Some("edit") if action != "patch" || library != "dashboard" => {
                    return Ok((
                        Outcome {
                            success: false,
                            data: json!({"error":"After calling `edit_dashboard`, call `traday_present` with action='patch' and library='dashboard'"}),
                        },
                        Some(json!({"error": "error.presentNeedPatch"})),
                    ));
                }
                _ => {}
            }
        } else if action == "patch" {
            return Ok((
                Outcome {
                    success: false,
                    data: json!({"error":"Call `read_dashboard` and `edit_dashboard` before using action='patch'"}),
                },
                Some(json!({"error": "error.presentNeedReadAndEdit"})),
            ));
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
                let ui_err = json!({
                    "key": "error.presentValidationFailed",
                    "params": {"detail": diag}
                })
                .to_string();
                return Ok((
                    Outcome {
                        success: false,
                        data: json!({
                            "error": format!("OpenUI validation failed; fix source and call `traday_present` again: {diag}")
                        }),
                    },
                    Some(json!({"error": ui_err})),
                ));
            }
        };
        if let Some(unqueried) = queries
            .iter()
            .find(|q| !self.queried.contains(*q) && !existing_queries.contains(*q))
        {
            let ui_err = json!({
                "key": "error.presentUnqueriedTool",
                "params": {"tool": unqueried}
            })
            .to_string();
            return Ok((
                Outcome {
                    success: false,
                    data: json!({
                        "error": format!("OpenUI references data tool `{unqueried}` that has not been queried in this turn; call `{unqueried}` first then call `traday_present` again")
                    }),
                },
                Some(json!({"error": ui_err})),
            ));
        }
        self.presentation = Some(json!({
            "action": action,
            "library": library,
            "title": title,
            "source": source
        }));
        Ok((
            Outcome {
                success: true,
                data: json!({"pending": true, "saved": false}),
            },
            None,
        ))
    }
}

pub(super) fn emit_web_search_progress(
    emit: &(dyn Fn(Value) + Sync),
    run_id: &str,
    id: &str,
    completed: bool,
) {
    let call = format!("{run_id}-search-{id}");
    if completed {
        emit(json!({"type":"TOOL_CALL_RESULT","toolCallId":call,
            "messageId":format!("{call}-result"),"content":"{}"}));
    } else {
        emit(json!({"type":"TOOL_CALL_START","toolCallId":call,"toolCallName":"web_search"}));
        emit(json!({"type":"TOOL_CALL_ARGS","toolCallId":call,"delta":"{}"}));
        emit(json!({"type":"TOOL_CALL_END","toolCallId":call}));
    }
}

pub(super) fn emit_external_mcp_progress(
    emit: &(dyn Fn(Value) + Sync),
    run_id: &str,
    id: &str,
    label: &str,
    completed: bool,
    failed: bool,
) {
    if id.is_empty() {
        return;
    }
    let call = format!("{run_id}-ext-{id}");
    if completed {
        emit(json!({
            "type": "TOOL_CALL_RESULT",
            "toolCallId": call,
            "messageId": format!("{call}-result"),
            "content": "{}",
            "isError": failed
        }));
    } else {
        let safe_label: String = label
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        let tool_name = if safe_label.is_empty() {
            "external_mcp".to_owned()
        } else {
            safe_label
        };
        emit(json!({
            "type": "TOOL_CALL_START",
            "toolCallId": call,
            "toolCallName": tool_name
        }));
        emit(json!({"type": "TOOL_CALL_ARGS", "toolCallId": call, "delta": "{}"}));
        emit(json!({"type": "TOOL_CALL_END", "toolCallId": call}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn sample_request() -> Request {
        serde_json::from_value(json!({
            "provider": "codex",
            "question": "Check cybersecurity valuation",
            "guide": "",
            "current": "",
            "runId": "r1",
            "history": "",
            "workspace": {"boards": []},
            "date": "",
            "epoch": 0,
            "locale": "zh-CN"
        }))
        .unwrap()
    }

    #[test]
    fn trial_preview_bounds_a_single_row() {
        let data = json!({"source": "calc_trial", "rows": [{"text":"x".repeat(MAX_TOOL_BYTES)}]});
        let preview = trial_preview(data);
        assert_eq!(preview["count"], 1);
        assert_eq!(preview["truncated"], true);
        assert!(preview.to_string().len() <= MAX_TOOL_BYTES);
    }

    #[test]
    fn unconfigured_finnhub_tools_are_omitted_from_agent_definitions() {
        if std::env::var("FINNHUB_API_KEY").is_ok() {
            return;
        }
        let sources = Sources::default();
        let req = sample_request();
        let without_key = AgentTools::new(&sources, &req).unwrap();
        assert!(
            !without_key
                .definitions
                .iter()
                .any(|t| t.connection.as_deref() == Some("finnhub")),
            "Finnhub tools should not be exposed to agents when FINNHUB_API_KEY is missing"
        );

        std::fs::write(
            sources.connection_dir.join("connection.env"),
            "FINNHUB_API_KEY=test_finnhub_token_12345\n",
        )
        .unwrap();
        let with_key = AgentTools::new(&sources, &req).unwrap();
        assert!(with_key
            .definitions
            .iter()
            .any(|t| t.name == "finnhub_metrics"));
    }

    #[tokio::test]
    async fn tool_errors_send_no_retry_guidance_to_model_and_structured_code_to_ui() {
        let sources = Sources::default();
        let now = chrono::Utc::now().timestamp_millis();
        sources
            .warehouse
            .with(|db| {
                db.execute(
                    "INSERT INTO _limits VALUES('www.sec.gov',?1,?2,1,'2026-12-30',1)",
                    rusqlite::params![now, now + 420_000],
                )?;
                Ok(())
            })
            .unwrap();
        let req = sample_request();
        let emitted = Mutex::new(Vec::<Value>::new());
        let emit_fn = |event: Value| {
            emitted.lock().unwrap().push(event);
        };
        let mut tools = AgentTools::new(&sources, &req).unwrap();
        tools.emit = &emit_fn;

        let outcome = tools
            .call(
                "call-sec-1",
                "sec_filings_list",
                json!({"connection": "sec", "symbol": "PANW"}),
            )
            .await
            .unwrap();
        assert!(!outcome.success);
        let model_msg = outcome.data["error"].as_str().unwrap();
        assert!(model_msg.starts_with("sec.cooldown:"));
        assert!(model_msg.contains("Do not retry"));
        assert!(model_msg.contains("remaining"));

        let events = emitted.lock().unwrap();
        let result_ev = events
            .iter()
            .find(|e| e["type"] == "TOOL_CALL_RESULT")
            .expect("TOOL_CALL_RESULT emitted");
        assert_eq!(result_ev["isError"], true);
        assert_eq!(result_ev["error"], "sec.cooldown");
        let parsed: Value = serde_json::from_str(result_ev["content"].as_str().unwrap()).unwrap();
        assert_eq!(parsed["error"], "sec.cooldown");
        let secs = parsed["retryAfterSeconds"].as_i64().unwrap();
        assert!((410..=425).contains(&secs));

        if std::env::var("FINNHUB_API_KEY").is_err() {
            let (fh_model, fh_receipt) = tools.format_tool_error("finnhub.missingKey");
            assert!(fh_model.contains("Do not retry Finnhub tools"));
            assert_eq!(fh_receipt, json!({"error": "finnhub.missingKey"}));
        }
    }

    #[tokio::test]
    async fn host_tool_errors_and_present_failures_emit_localized_receipt_keys() {
        let sources = Sources::new(true);
        let req = sample_request();
        let emitted = Mutex::new(Vec::<Value>::new());
        let emit_fn = |event: Value| {
            emitted.lock().unwrap().push(event);
        };
        let mut tools = AgentTools::new(&sources, &req).unwrap();
        tools.emit = &emit_fn;
        tools.builder.plan = Some(json!({"op": "create"}));

        let pending = tools
            .call(
                "call-req-1",
                "request_connection",
                json!({"url": "https://example.org/data.json", "name": "Demo"}),
            )
            .await
            .unwrap();
        assert!(!pending.success);
        assert_eq!(pending.data["error"], "error.toolPendingAction");

        let present = tools
            .call(
                "call-present-1",
                "traday_present",
                json!({
                    "action": "preview",
                    "library": "intelligent-ui",
                    "title": "Draft",
                    "source": "root = Col([Text(\"hi\")])"
                }),
            )
            .await
            .unwrap();
        assert!(!present.success);
        assert!(present.data["error"]
            .as_str()
            .unwrap()
            .contains("create_dashboard"));

        let events = emitted.lock().unwrap();
        let results: Vec<&Value> = events
            .iter()
            .filter(|e| e["type"] == "TOOL_CALL_RESULT")
            .collect();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["error"], "error.toolPendingAction");
        assert_eq!(results[1]["error"], "error.presentNeedPreview");
    }
}
