//! Local variant of OpenDashboards' source runner. The IPC route supplies
//! the caller, the host owns open connections, and only descriptors leave it.
use crate::{model::Result, sources::Sources};
use schemars::{generate::SchemaSettings, JsonSchema};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, future::Future, pin::Pin};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Caller {
    Agent,
    Dashboard,
}
pub const SHARED: &[Caller] = &[Caller::Agent, Caller::Dashboard];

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

impl SourceTool {
    // The same Rust type generates JSON Schema and deserializes both callers' arguments.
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
            execute: Box::new(move |ctx, value| match serde_json::from_value(value) {
                Ok(args) => execute(ctx, args),
                Err(_) => Box::pin(async {
                    Err("参数无效，请检查工具的必填字段、类型和取值范围".into())
                }),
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
        Self {
            name: name.into(),
            description: description.into(),
            parameters,
            output,
            callers,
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
    pub fn descriptors(&self, caller: Caller, online: bool) -> Value {
        Value::Array(
            self.tools_for(caller, online)
                .map(|(source, t)| {
                    let mut d = json!(t);
                    if let Some(s) = source {
                        d["connection"] = json!(s.id);
                        d["external"] = json!(s.external);
                    }
                    d
                })
                .collect(),
        )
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
            .ok_or("工具未注册或此调用方未获授权")?;
        if !args.is_object() || args.to_string().len() > 16_384 {
            return Err("工具参数必须为长度合理的对象".into());
        }
        if let Some(s) = source {
            let id = args.as_object_mut().unwrap().remove("connection");
            if id.as_ref().and_then(Value::as_str) != Some(s.id.as_str()) {
                return Err("连接未授权或与工具不匹配".into());
            }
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
                return Err("数据源未返回行集".into());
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
