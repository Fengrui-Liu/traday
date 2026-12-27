//! Host-side OpenUI Lang validation powered by the exact bundled
//! `@openuidev/lang-core` parser running inside an isolated QuickJS runtime.
//! Used both during `traday_present` (for immediate model autofix) and before
//! persisting dashboard revisions into SQLite.
use crate::model::Result;
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use serde::Serialize;
use serde_json::Value;

pub const GUIDE: &str = include_str!("../openui/openui_guide.txt");
const VALIDATOR_JS: &str = include_str!("../openui/openui_validator.js");

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationInput<'a> {
    pub action: &'a str,
    pub library: &'a str,
    pub source: &'a str,
    pub base: Option<&'a str>,
    pub allowed_tools: Option<&'a [String]>,
    pub scripts: &'a [String],
    pub allow_text_citations: bool,
}

/// Validates an OpenUI program (or incremental patch against `base`) and returns
/// the distinct query tool names referenced by the resulting AST.
pub fn validate(input: &ValidationInput<'_>) -> Result<Vec<String>> {
    let max_bytes = if input.library == "dashboard" {
        262_144
    } else {
        65_536
    };
    if input.source.len() > max_bytes {
        return Err("组件定义过长".into());
    }
    let payload = serde_json::to_string(input).map_err(|_| "无法序列化 OpenUI 校验参数")?;
    let rt = Runtime::new().map_err(|_| "无法初始化 OpenUI 校验器")?;
    rt.set_memory_limit(16 * 1024 * 1024);
    rt.set_max_stack_size(512 * 1024);
    let ctx = Context::full(&rt).map_err(|_| "无法创建 OpenUI 校验上下文")?;
    let raw: String = ctx.with(|ctx| -> Result<String> {
        ctx.eval::<(), _>(VALIDATOR_JS)
            .catch(&ctx)
            .map_err(|e| format!("OpenUI 校验器初始化失败: {e}"))?;
        let check: Function = ctx
            .globals()
            .get("__tradayValidateOpenUI")
            .map_err(|_| "缺少 OpenUI 校验入口")?;
        check
            .call((payload,))
            .catch(&ctx)
            .map_err(|e| format!("OpenUI 校验执行失败: {e}"))
    })?;
    let outcome: Value = serde_json::from_str(&raw).map_err(|_| "OpenUI 校验返回格式无效")?;
    if outcome["ok"] == true {
        Ok(outcome["queries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect())
    } else {
        Err(outcome["error"]
            .as_str()
            .unwrap_or("OpenUI 语法或结构校验未通过")
            .to_owned())
    }
}

/// Validates a persisted dashboard document's OpenUI program (without checking live tool permissions,
/// since sources can be temporarily disabled while keeping saved dashboards intact).
pub fn validate_saved_dashboard(source: &str, scripts: &[String]) -> Result<()> {
    validate(&ValidationInput {
        action: "preview",
        library: "dashboard",
        source,
        base: None,
        allowed_tools: None,
        scripts,
        allow_text_citations: false,
    })
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_good_dashboard_and_catches_bad_openui_for_autofix() {
        let valid = r#"root = Dashboard([sec])
sec = Section("概览", [p1])
p1 = Panel(c1, 0, 0, 24, 16)
c1 = Card("行情", [chart], "full")
data = Query("price_history", {connection: "yahoo", symbol: "NFLX", days: "60"}, {rows: []})
chart = TimeSeries(data.rows.date, [s1], "line")
s1 = Series("收盘", data.rows.close)"#;

        let allowed = vec!["price_history".to_owned()];
        let queries = validate(&ValidationInput {
            action: "preview",
            library: "dashboard",
            source: valid,
            base: None,
            allowed_tools: Some(&allowed),
            scripts: &[],
            allow_text_citations: true,
        })
        .unwrap();
        assert_eq!(queries, vec!["price_history"]);

        // Reject unauthorized tool
        let empty: Vec<String> = vec![];
        assert!(validate(&ValidationInput {
            action: "preview",
            library: "dashboard",
            source: valid,
            base: None,
            allowed_tools: Some(&empty),
            scripts: &[],
            allow_text_citations: true,
        })
        .is_err());

        // Reject forbidden component
        let bad_comp = r#"root = Col([HtmlView("<b>hi</b>")])"#;
        assert!(validate(&ValidationInput {
            action: "preview",
            library: "intelligent-ui",
            source: bad_comp,
            base: None,
            allowed_tools: Some(&allowed),
            scripts: &[],
            allow_text_citations: true,
        })
        .is_err());

        // Reject embedded query default data
        let bad_default = r#"root = Col([Text("x")])
d = Query("price_history", {connection: "yahoo"}, {rows: [{close: 100}]})"#;
        assert!(validate(&ValidationInput {
            action: "preview",
            library: "intelligent-ui",
            source: bad_default,
            base: None,
            allowed_tools: Some(&allowed),
            scripts: &[],
            allow_text_citations: true,
        })
        .is_err());

        // Reject nested @Each
        let nested_each = r#"root = Col([Text("x")])
a = @Each([1, 2], "x", @Each([3, 4], "y", x + y))"#;
        assert!(validate(&ValidationInput {
            action: "preview",
            library: "intelligent-ui",
            source: nested_each,
            base: None,
            allowed_tools: Some(&allowed),
            scripts: &[],
            allow_text_citations: true,
        })
        .is_err());

        // Support patch merged against base
        let patch = r#"c1 = Card("新标题", [chart], "full")"#;
        let merged = validate(&ValidationInput {
            action: "patch",
            library: "dashboard",
            source: patch,
            base: Some(valid),
            allowed_tools: Some(&allowed),
            scripts: &[],
            allow_text_citations: true,
        })
        .unwrap();
        assert_eq!(merged, vec!["price_history"]);

        // Reject broken patch with unresolved ref
        let broken_patch = r#"c1 = Card("坏图", [missingChart], "full")"#;
        assert!(validate(&ValidationInput {
            action: "patch",
            library: "dashboard",
            source: broken_patch,
            base: Some(valid),
            allowed_tools: Some(&allowed),
            scripts: &[],
            allow_text_citations: true,
        })
        .is_err());

        // Accept extended finance pure functions and native ValuationBand / Candlestick primitives
        let finance_dash = r#"root = Dashboard([sec])
sec = Section("投研", [p1])
p1 = Panel(c1, 0, 0, 24, 16)
data = Query("price_history", {connection: "yahoo", symbol: "NVDA", days: "60"}, {rows: []})
vp = @ValuationPercentile(data.rows.close)
ma10 = @SMA(data.rows.close, 10)
c1 = Card("价格分位", [band], "full")
band = ValuationBand("60日分位", vp.current, vp.min, vp.max, vp.median, vp.p25, vp.p75, vp.percentile, "$")"#;
        assert_eq!(
            validate(&ValidationInput {
                action: "preview",
                library: "dashboard",
                source: finance_dash,
                base: None,
                allowed_tools: Some(&allowed),
                scripts: &[],
                allow_text_citations: true,
            })
            .unwrap(),
            vec!["price_history"]
        );
    }
}
