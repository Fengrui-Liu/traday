//! Conversation-scoped context tools: research methods (`read_research_methods`, `propose_method`)
//! and financial news (`read_news`).
use super::ToolSpec;
use crate::methods::Suggestion;
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReadMethodsArgs {
    #[serde(default)]
    pub(crate) offset: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ReadNewsArgs {
    #[serde(default)]
    pub(crate) symbol: Option<String>,
    #[serde(default)]
    pub(crate) saved_only: bool,
    #[serde(default)]
    #[schemars(range(min = 1, max = 40))]
    pub(crate) limit: Option<usize>,
}

pub(crate) fn propose_method_spec() -> ToolSpec {
    ToolSpec::agent::<Suggestion>(
        "propose_method",
        "当用户在本轮明确表达自己的投资经验、规则、长期偏好或要求修改上一份方法草稿时，提议可编辑的研究方法。kind 分别为 experience、rule、profile。quote 必须逐字摘录本轮用户原话，限 800 字。title 限 80 字，body 为完整自然语言内容，scope 为适用范围，未知填空字符串。仅供确认，不能保存或启用。",
    )
}

pub(crate) fn read_research_methods_spec() -> ToolSpec {
    ToolSpec::agent::<ReadMethodsArgs>(
        "read_research_methods",
        "分析投资问题前读取已启用的研究方法，按范围选择适用的画像、规则与经验。offset 从 0 开始，按 nextOffset 翻页。",
    )
}

pub(crate) fn read_news_spec() -> ToolSpec {
    ToolSpec::agent::<ReadNewsArgs>(
        "read_news",
        "读取当前资讯流中已拉取或用户收藏的财经新闻标题、摘要、发布时间、来源和关联标的。可按 symbol 或 savedOnly 筛选，用于结合投资日记和研究方法解读催化事件。",
    )
}
