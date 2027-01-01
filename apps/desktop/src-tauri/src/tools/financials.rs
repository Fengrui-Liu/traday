//! Structured company financials read (`company_financials`) and write (`save_company_financials`) tools.
use super::{ConnectionSource, SourceTool, ToolSpec, SHARED};
use crate::financials::{query_financials_tool, QueryFinancialsArgs, SaveBatchInput};
use serde_json::{json, Value};

pub(crate) fn save_company_financials_spec() -> ToolSpec {
    ToolSpec::agent::<SaveBatchInput>(
        "save_company_financials",
        "将分析核实后的公司财报数据直接写入本地数据仓库（company_financials 预设宽表 + company_financial_metrics 动态行业指标表），供后续看板、SQL 查询、日记和回测零 Token 复用。支持一次提交 1 至 8 期财报。请务必通过 amountUnit 指定金额单位（如财报表头为 in millions 则传 millions），宿主会自动换算为标准原始币种数值并执行日期、量级连续性、现金流与利润率交叉校验；未披露的字段传 null，不得编造 0。",
    )
}

pub(crate) fn source() -> ConnectionSource {
    ConnectionSource {
        id: "financials".into(),
        name: "公司财报库".into(),
        kind: "financials",
        external: true,
        summary: "本地结构化财报仓 · 33 项三表/指引预设字段 + 动态行业指标",
        probe: Value::Null,
        tools: vec![SourceTool::new(
            "company_financials",
            "读取已入仓的公司财报（含 33 项三表/现金流/指引预设字段及行业自定义指标 extraMetrics），严格按披露日 filed_date <= cutoff 过滤，支持 1 至 6 只美股/ADR 多期对比。",
            SHARED,
            json!({
                "asOf": "date",
                "rows": [{
                    "symbol": "string", "fiscal_year": "integer", "fiscal_period": "string",
                    "basis": "string", "period_end": "date", "filed_date": "date",
                    "currency": "string", "revenue": "number | null", "gross_profit": "number | null",
                    "operating_income": "number | null", "net_income": "number | null",
                    "eps_diluted": "number | null", "operating_cash_flow": "number | null",
                    "capex": "number | null", "free_cash_flow": "number | null",
                    "gross_margin_pct": "number | null", "operating_margin_pct": "number | null",
                    "net_margin_pct": "number | null", "fcf_margin_pct": "number | null",
                    "verification": "string"
                }]
            }),
            |ctx, args: QueryFinancialsArgs| {
                Box::pin(async move {
                    query_financials_tool(&ctx.sources.warehouse, ctx.date, args)
                })
            },
        )],
    }
}
