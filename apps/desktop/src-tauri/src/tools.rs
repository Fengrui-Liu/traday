//! Unified AI & OpenUI tool framework and catalog.
//!
//! All built-in static tool definitions live under `src/tools/`:
//! - `tools::market` & `tools::indicators` — price history, comparison, technical/liquidity indicators
//! - `tools::sec` — SEC EDGAR reports, filings list, XBRL company facts, Form 4 insiders
//! - `tools::macro_data` — FRED macro series/snapshots, US Treasury, Finnhub fundamentals/calendar/ratings
//! - `tools::financials` — structured company financials read & batch save
//! - `tools::portfolio` — holdings, snapshots, EWMA risk, rebalance check, plan diff, sync, plan proposal
//! - `tools::journal` — journal entries, provenance links, read/propose entry & daily review
//! - `tools::context` — research methods & financial news context tools
//! - `tools::sql` — local SQLite warehouse discovery & bounded read-only SQL
//! - `tools::agent` — `traday_present`, `openui_create_script`, `request_connection`
//!
//! Dynamic user-configured HTTP feeds & MCP tools are synthesized at runtime by `sources::{feed, mcp}`,
//! and dashboard CRUD tools come from the upstream manifest in `model::dashboards`.
pub(crate) mod agent;
pub(crate) mod context;
pub(crate) mod financials;
pub(crate) mod indicators;
pub(crate) mod journal;
pub(crate) mod macro_data;
pub(crate) mod market;
pub(crate) mod portfolio;
pub(crate) mod sec;
pub(crate) mod sql;

use crate::{model::Result, sources::Sources};
use schemars::{generate::SchemaSettings, JsonSchema};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    any::TypeId,
    collections::{BTreeSet, HashMap},
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Caller {
    Agent,
    Dashboard,
}
pub const SHARED: &[Caller] = &[Caller::Agent, Caller::Dashboard];

pub fn i18n_err(key: &str, params: Value) -> String {
    json!({"key": key, "params": params}).to_string()
}

/// Unified typed descriptor for any tool exposed to an LLM or MCP bridge.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Value>,
    #[serde(default)]
    pub callers: Vec<Caller>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external: Option<bool>,
}

impl ToolSpec {
    pub fn agent<Args: JsonSchema>(
        name: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters: parameters::<Args>(),
            output: None,
            callers: vec![Caller::Agent],
            connection: None,
            external: None,
        }
    }

    pub fn has_caller(&self, caller: Caller) -> bool {
        self.callers.contains(&caller)
    }

    pub fn to_codex_value(&self) -> Value {
        json!({
            "type": "function",
            "name": self.name,
            "description": self.description,
            "inputSchema": self.parameters,
            "deferLoading": false
        })
    }

    pub fn to_mcp_value(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.parameters
        })
    }

    pub fn to_chat_completion_value(&self) -> Value {
        json!({
            "type": "function",
            "function": {
                "name": self.name,
                "description": self.description,
                "parameters": self.parameters
            }
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterpreterRequest {
    pub name: String,
    #[serde(default = "empty_object")]
    pub arguments: Value,
}
fn empty_object() -> Value {
    json!({})
}

pub struct Context<'a> {
    pub sources: &'a Sources,
    pub date: &'a str,
    pub epoch: u64,
    pub caller: Caller,
    pub connection: Option<&'a ConnectionSource>,
}
type Task<'a> = Pin<Box<dyn Future<Output = Result<Value>> + Send + 'a>>;
type Handler = dyn for<'a> Fn(Context<'a>, Value) -> Task<'a> + Send + Sync;

#[derive(Serialize)]
pub struct SourceTool {
    name: String,
    description: String,
    parameters: Value,
    output: Value,
    callers: &'static [Caller],
    #[serde(skip)]
    validator: Option<Arc<jsonschema::Validator>>,
    #[serde(skip)]
    execute: Box<Handler>,
}

// Tool descriptors travel without a definitions section, so nested types must be inline.
pub fn parameters<T: JsonSchema>() -> Value {
    let settings = SchemaSettings::draft07().with(|s| s.inline_subschemas = true);
    let mut schema = json!(settings.into_generator().into_root_schema_for::<T>());
    if let Some(obj) = schema.as_object_mut() {
        obj.remove("$schema");
        obj.remove("title");
    }
    schema
}

fn compile_validator(schema: &Value) -> std::result::Result<jsonschema::Validator, String> {
    jsonschema::draft7::options()
        .build(schema)
        .or_else(|_| jsonschema::validator_for(schema))
        .map_err(|e| {
            json!({
                "key": "error.toolSchemaInvalid",
                "params": {"detail": e.to_string()}
            })
            .to_string()
        })
}

fn localize_validation_error(err: &jsonschema::ValidationError<'_>) -> Value {
    use jsonschema::error::ValidationErrorKind;
    let raw_path = err.instance_path().to_string();
    let path = if raw_path.is_empty() {
        "error.toolValidation.root".to_owned()
    } else {
        raw_path.clone()
    };
    match err.kind() {
        ValidationErrorKind::Required { property } => {
            let prop = property
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| property.to_string());
            let field = if raw_path.is_empty() {
                prop
            } else {
                format!("{raw_path}/{prop}")
            };
            json!({
                "key": "error.toolValidation.required",
                "params": {"field": field}
            })
        }
        ValidationErrorKind::AdditionalProperties { unexpected } => json!({
            "key": "error.toolValidation.additionalProperties",
            "params": {"fields": unexpected.join(", ")}
        }),
        ValidationErrorKind::Enum { .. } => json!({
            "key": "error.toolValidation.enum",
            "params": {"path": path}
        }),
        ValidationErrorKind::Type { .. } => json!({
            "key": "error.toolValidation.type",
            "params": {"path": path}
        }),
        ValidationErrorKind::Pattern { .. } => json!({
            "key": "error.toolValidation.pattern",
            "params": {"path": path}
        }),
        ValidationErrorKind::MinLength { .. } | ValidationErrorKind::MaxLength { .. } => json!({
            "key": "error.toolValidation.length",
            "params": {"path": path}
        }),
        ValidationErrorKind::Minimum { .. }
        | ValidationErrorKind::Maximum { .. }
        | ValidationErrorKind::ExclusiveMinimum { .. }
        | ValidationErrorKind::ExclusiveMaximum { .. } => json!({
            "key": "error.toolValidation.range",
            "params": {"path": path}
        }),
        ValidationErrorKind::MinItems { .. } | ValidationErrorKind::MaxItems { .. } => json!({
            "key": "error.toolValidation.items",
            "params": {"path": path}
        }),
        _ => json!({
            "key": "error.toolValidation.detail",
            "params": {"path": path, "detail": err.to_string()}
        }),
    }
}

fn format_validation_errors(validator: &jsonschema::Validator, args: &Value) -> Result<()> {
    let reasons: Vec<Value> = validator
        .iter_errors(args)
        .take(3)
        .map(|err| localize_validation_error(&err))
        .collect();
    if reasons.is_empty() {
        Ok(())
    } else {
        Err(json!({
            "key": "error.toolArgsInvalid",
            "params": {"detail": reasons}
        })
        .to_string())
    }
}

/// Validates `args` against an inline JSON Schema document (Draft-07 or newer, offline-only).
pub fn validate_schema(schema: &Value, args: &Value) -> Result<()> {
    let validator = compile_validator(schema)?;
    format_validation_errors(&validator, args)
}

/// Validates `args` against the process-cached JSON Schema generated from `T: JsonSchema`,
/// then deserializes `T`. Single source of truth for both LLM schema constraints and runtime checks.
pub fn parse_validated<T: DeserializeOwned + JsonSchema + 'static>(args: Value) -> Result<T> {
    static CACHE: OnceLock<Mutex<HashMap<TypeId, Arc<jsonschema::Validator>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = TypeId::of::<T>();
    let validator = {
        let map = cache.lock().unwrap();
        map.get(&key).cloned()
    };
    let validator = match validator {
        Some(v) => v,
        None => {
            let compiled = Arc::new(compile_validator(&parameters::<T>())?);
            cache.lock().unwrap().insert(key, compiled.clone());
            compiled
        }
    };
    format_validation_errors(&validator, &args)?;
    serde_json::from_value(args).map_err(|e| {
        json!({
            "key": "error.toolArgsInvalid",
            "params": {"detail": e.to_string()}
        })
        .to_string()
    })
}

impl SourceTool {
    // The same Rust type generates JSON Schema, enforces runtime schema rules, and deserializes arguments.
    pub fn new<Args: DeserializeOwned + JsonSchema + 'static>(
        name: impl Into<String>,
        description: impl Into<String>,
        callers: &'static [Caller],
        output: Value,
        execute: for<'a> fn(Context<'a>, Args) -> Task<'a>,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters: parameters::<Args>(),
            output,
            callers,
            validator: None,
            execute: Box::new(move |ctx, value| match parse_validated::<Args>(value) {
                Ok(args) => execute(ctx, args),
                Err(err) => Box::pin(async move { Err(err) }),
            }),
        }
    }
    pub fn dynamic(
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: Value,
        callers: &'static [Caller],
        output: Value,
        execute: Box<Handler>,
    ) -> Self {
        let validator = compile_validator(&parameters).ok().map(Arc::new);
        Self {
            name: name.into(),
            description: description.into(),
            parameters,
            output,
            callers,
            validator,
            execute,
        }
    }
}

#[derive(Serialize)]
pub struct ConnectionSource {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub external: bool,
    // Only the local connection panel sees the probe. It runs through the same
    // dispatcher, authorization checks and descriptor as a normal dashboard.
    #[serde(skip)]
    pub probe: Value,
    #[serde(skip)]
    pub summary: &'static str,
    #[serde(skip)]
    pub tools: Vec<SourceTool>,
}

pub struct Registry {
    sources: Vec<ConnectionSource>,
    discovery: SourceTool,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

pub(crate) fn columns(rows: &Value) -> Value {
    json!(rows[0]
        .as_object()
        .map(|r| r.keys().collect::<Vec<_>>())
        .unwrap_or_default())
}

impl Registry {
    pub fn new(mut sources: Vec<ConnectionSource>) -> Self {
        let discovery = SourceTool::new(
            "list_connections",
            "列出当前已授权的连接及其 id、名称和类型。将 id 作为相应工具的 connection。",
            &[Caller::Agent],
            json!([{"id":"string","name":"string","type":"string"}]),
            |ctx, _: NoArgs| {
                Box::pin(async move { ctx.sources.connections(ctx.caller, ctx.epoch) })
            },
        );
        let mut names = BTreeSet::from([discovery.name.clone()]);
        let mut ids = BTreeSet::new();
        for source in &mut sources {
            assert!(ids.insert(source.id.clone()), "duplicate connection id");
            for tool in &mut source.tools {
                assert!(names.insert(tool.name.clone()), "duplicate tool name");
                let schema = &mut tool.parameters;
                if !schema.is_object() {
                    *schema = json!({"type": "object", "properties": {}});
                }
                if !schema["properties"].is_object() {
                    schema["properties"] = json!({});
                }
                schema["properties"]["connection"] =
                    json!({"type":"string","enum":[source.id],"description":"数据连接 id"});
                if !schema["required"].is_array() {
                    schema["required"] = json!([])
                }
                if !schema["required"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == "connection")
                {
                    schema["required"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!("connection"));
                }
                tool.output["columns"] = columns(&tool.output["rows"]);
                tool.output["truncated"] = json!(false);
                tool.output["source"] = json!(tool.name);
                tool.output["connection"] = json!(source.id);
                tool.output["provider"] = json!(source.name);
            }
        }
        Self { sources, discovery }
    }
    pub fn connections(&self, caller: Caller, online: bool) -> Value {
        json!(self
            .sources
            .iter()
            .filter(|s| (!s.external || online)
                && s.tools.iter().any(|tool| tool.callers.contains(&caller)))
            .collect::<Vec<_>>())
    }
    fn tools_for(
        &self,
        caller: Caller,
        online: bool,
    ) -> impl Iterator<Item = (Option<&ConnectionSource>, &SourceTool)> {
        std::iter::once((None, &self.discovery))
            .chain(
                self.sources
                    .iter()
                    .filter(move |s| !s.external || online)
                    .flat_map(|s| s.tools.iter().map(move |t| (Some(s), t))),
            )
            .filter(move |(_, t)| t.callers.contains(&caller))
    }
    pub fn tool_specs(&self, caller: Caller, online: bool) -> Vec<ToolSpec> {
        self.tools_for(caller, online)
            .map(|(source, t)| ToolSpec {
                name: t.name.clone(),
                description: t.description.clone(),
                parameters: t.parameters.clone(),
                output: Some(t.output.clone()),
                callers: t.callers.to_vec(),
                connection: source.map(|s| s.id.clone()),
                external: source.map(|s| s.external),
            })
            .collect()
    }
    pub fn descriptors(&self, caller: Caller, online: bool) -> Value {
        json!(self.tool_specs(caller, online))
    }
    pub async fn run(
        &self,
        sources: &Sources,
        caller: Caller,
        name: &str,
        mut args: Value,
        date: &str,
        epoch: u64,
    ) -> Result<Value> {
        let online = sources.access(epoch)?;
        let (source, tool) = self
            .tools_for(caller, online)
            .find(|(_, t)| t.name == name)
            .ok_or("error.toolUnauthorized")?;
        if !args.is_object() || args.to_string().len() > 16_384 {
            return Err("error.toolArgsObject".into());
        }
        if let Some(s) = source {
            let id = args.as_object_mut().unwrap().remove("connection");
            if id.as_ref().and_then(Value::as_str) != Some(s.id.as_str()) {
                return Err("error.toolConnectionMismatch".into());
            }
        }
        if let Some(validator) = &tool.validator {
            format_validation_errors(validator, &args)?;
        }
        let ctx = Context {
            sources,
            date,
            epoch,
            caller,
            connection: source,
        };
        let mut result = (tool.execute)(ctx, args).await?;
        sources.access(epoch)?;
        if let Some(s) = source {
            if !result["rows"].is_array() {
                return Err("error.toolMissingRows".into());
            }
            if !result["columns"].is_array() {
                result["columns"] = if result["rows"][0].is_object() {
                    columns(&result["rows"])
                } else {
                    tool.output["columns"].clone()
                };
            }
            if result.get("truncated").is_none() {
                result["truncated"] = json!(false)
            }
            result["source"] = json!(name);
            result["connection"] = json!(s.id);
            result["provider"] = match result["providers"].as_array() {
                Some(providers) if !providers.is_empty() => json!(providers
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" · ")),
                _ => json!(s.name),
            };
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_registered_tool_schemas_compile_and_enforce_constraints() {
        let sources = Sources::new(true);
        let descriptors = sources.descriptors(Caller::Agent, 0).unwrap();
        let arr = descriptors.as_array().unwrap();
        assert!(!arr.is_empty());
        let mut names = BTreeSet::new();
        for desc in arr {
            let name = desc["name"].as_str().unwrap_or("<unnamed>");
            assert!(
                names.insert(name.to_owned()),
                "duplicate source tool '{name}'"
            );
            assert!(
                compile_validator(&desc["parameters"]).is_ok(),
                "tool schema for '{name}' failed to compile with jsonschema"
            );
        }

        // Also validate every static agent-only ToolSpec defined across `tools/*`.
        let mut agent_specs = vec![
            agent::traday_present_spec(false),
            agent::request_connection_spec(false),
            agent::openui_create_script_spec(),
            context::propose_method_spec(),
            context::read_research_methods_spec(),
            context::read_news_spec(),
            financials::save_company_financials_spec(),
            portfolio::sync_portfolio_spec(),
            portfolio::propose_portfolio_plan_spec(),
        ];
        agent_specs.extend(journal::agent_specs());
        agent_specs.extend(crate::model::dashboards::definitions());
        for spec in agent_specs {
            assert!(
                names.insert(spec.name.clone()),
                "duplicate static tool '{}'",
                spec.name
            );
            assert!(
                compile_validator(&spec.parameters).is_ok(),
                "agent tool schema for '{}' failed to compile with jsonschema",
                spec.name
            );
        }

        // Verify `parse_validated` enforces `schemars` length/range/pattern rules at runtime.
        #[derive(Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        struct Sample {
            #[schemars(length(min = 3, max = 3), regex(pattern = r"^[A-Z]{3}$"))]
            code: String,
            #[schemars(range(min = 1, max = 10))]
            limit: usize,
        }
        let ok: Sample = parse_validated(json!({"code": "USD", "limit": 5})).unwrap();
        assert_eq!(ok.code, "USD");
        assert_eq!(ok.limit, 5);
        assert!(parse_validated::<Sample>(json!({"code": "US", "limit": 5})).is_err());
        assert!(parse_validated::<Sample>(json!({"code": "usd", "limit": 5})).is_err());
        assert!(parse_validated::<Sample>(json!({"code": "USD", "limit": 0})).is_err());
        assert!(parse_validated::<Sample>(json!({"code": "USD", "limit": 11})).is_err());
        let extra_err = parse_validated::<Sample>(json!({"code": "USD", "limit": 5, "extra": 1}))
            .err()
            .unwrap();
        let extra_json: Value = serde_json::from_str(&extra_err).unwrap();
        assert_eq!(extra_json["key"], "error.toolArgsInvalid");
        assert_eq!(
            extra_json["params"]["detail"][0]["key"],
            "error.toolValidation.additionalProperties"
        );
        let missing_err = parse_validated::<Sample>(json!({"limit": 5}))
            .err()
            .unwrap();
        let missing_json: Value = serde_json::from_str(&missing_err).unwrap();
        assert_eq!(missing_json["key"], "error.toolArgsInvalid");
        assert_eq!(
            missing_json["params"]["detail"][0]["key"],
            "error.toolValidation.required"
        );
        assert_eq!(
            missing_json["params"]["detail"][0]["params"]["field"],
            "code"
        );
    }
}
