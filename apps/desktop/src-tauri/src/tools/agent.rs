//! Core agent orchestration tools: OpenUI presentation (`traday_present`),
//! QuickJS script creation (`openui_create_script`), and custom HTTPS feed requests (`request_connection`).
use super::ToolSpec;
use crate::scripts::CREATE;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PresentAction {
    Preview,
    Patch,
}

impl PresentAction {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Preview => "preview",
            Self::Patch => "patch",
        }
    }
}

#[derive(Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
pub(crate) enum PresentLibrary {
    #[serde(rename = "intelligent-ui")]
    IntelligentUi,
    #[serde(rename = "dashboard")]
    Dashboard,
}

impl PresentLibrary {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::IntelligentUi => "intelligent-ui",
            Self::Dashboard => "dashboard",
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PresentArgs {
    pub(crate) action: PresentAction,
    pub(crate) library: PresentLibrary,
    #[schemars(length(min = 1, max = 80))]
    pub(crate) title: String,
    #[schemars(length(min = 1, max = 262144))]
    pub(crate) source: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateScriptArgs {
    #[schemars(regex(pattern = "^calc_[a-zA-Z0-9_]{1,56}$"))]
    pub(crate) name: String,
    #[schemars(length(min = 1, max = 32768))]
    pub(crate) code: String,
    pub(crate) args: BTreeMap<String, Value>,
}

pub(crate) fn traday_present_spec(en: bool) -> ToolSpec {
    ToolSpec::agent::<PresentArgs>(
        "traday_present",
        if en {
            "Submit an OpenUI chart or dashboard draft for this Traday window. The host validates it immediately; after it succeeds, reply briefly in plain language. Never auto-saves."
        } else {
            "仅用于本轮 Traday 窗口的图表或看板草稿。提交 OpenUI 供宿主即时校验；通过后再用自然语言简短回复。不会自动保存。"
        },
    )
}

pub(crate) fn request_connection_spec(en: bool) -> ToolSpec {
    ToolSpec::agent::<crate::sources::Endpoint>(
        "request_connection",
        if en {
            "Use when the user provides a full public HTTPS JSON table URL and asks to connect it. Pass the exact `url`, `name`, and JSON Pointer `path` (empty string for a top-level array). Creates a pending connection request only without fetching."
        } else {
            "用户给出了完整公开 HTTPS JSON 表地址并要求接入时使用。按用户原文提供 url 和名称 name，数组路径 path 用 JSON Pointer，根数组用空字符串。仅创建连接申请，不发送网络请求。"
        },
    )
}

pub(crate) fn openui_create_script_spec() -> ToolSpec {
    ToolSpec::agent::<CreateScriptArgs>(
        CREATE,
        "创建或更新一个命名的本地计算脚本并用真实数据试跑。name 用 calc_ 开头。code 为同步 JavaScript 函数体（不包函数），用 args 读取筛选参数，以 tool('工具名', {connection:连接id, ...}) 读取已授权的共享数据工具。至少一次，最多8次。禁止网络、文件、异步和模拟数据。return {rows:[对象,...], 其他字段...}。args 为本次试跑的真实参数。成功后在 OpenUI 使用 Query('脚本名', {同名参数:筛选值}, {rows:[]})，字符串使用双引号。脚本随用户确认的组件保存，错误可修改后重试。",
    )
}
