//! SEC EDGAR filings, quarterly gross-margin reports, XBRL company facts, and Form 4 insider tools.
use super::{Caller, ConnectionSource, SourceTool, SHARED};
use crate::sources::{
    sec::{
        compare, fetch, fetch_company_facts_context, fetch_insider_trades, fetch_submissions_list,
        parse_cutoff, symbols, FactGroup,
    },
    Sources,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

pub(crate) fn example_symbols() -> Vec<String> {
    vec!["MU".into(), "NVDA".into()]
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReportsArgs {
    #[serde(default = "example_symbols")]
    #[schemars(length(min = 1, max = 6))]
    symbols: Vec<String>,
    quarters: Quarters,
}

#[derive(Deserialize, JsonSchema)]
enum Quarters {
    #[serde(rename = "4")]
    Four = 4,
    #[serde(rename = "8")]
    Eight = 8,
}

fn default_forms() -> Vec<String> {
    vec![
        "10-K".into(),
        "10-Q".into(),
        "20-F".into(),
        "6-K".into(),
        "8-K".into(),
        "4".into(),
    ]
}
fn default_filings_limit() -> usize {
    20
}
fn default_insiders_limit() -> usize {
    15
}
fn default_facts_periods() -> usize {
    6
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FilingsListArgs {
    symbol: String,
    #[serde(default = "default_forms")]
    #[schemars(length(min = 1, max = 12))]
    forms: Vec<String>,
    #[serde(default = "default_filings_limit")]
    #[schemars(range(min = 1, max = 50))]
    limit: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CompanyFactsArgs {
    symbol: String,
    #[serde(default)]
    group: FactGroup,
    #[serde(default)]
    #[schemars(length(max = 20))]
    concepts: Vec<String>,
    #[serde(default = "default_facts_periods")]
    #[schemars(range(min = 1, max = 12))]
    periods: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InsiderArgs {
    symbol: String,
    #[serde(default = "default_insiders_limit")]
    #[schemars(range(min = 1, max = 30))]
    limit: usize,
}

pub(crate) fn source() -> ConnectionSource {
    ConnectionSource {
        id: "sec".into(),
        kind: "edgar",
        name: "SEC EDGAR".into(),
        external: true,
        summary: "SEC EDGAR · 10-Q / 10-K / 20-F / 8-K / Form 4",
        probe: json!({"name":"reports","arguments":{"quarters":"4"}}),
        tools: vec![
            SourceTool::new(
                "reports",
                "查询 1 到 6 家美股发行人的 SEC 季报，symbols 为指定代码数组，省略时仅示例 MU、NVDA。比较最近四季或八季，返回以大写代码为列名的单季毛利率（百分比）及代码_end 列。quarter 是财季结束日所在的自然季度，各公司财季截止日不同。缺报为 null。filings 保留营收、毛利额（美元）、财季起止、申报编号、申报日期和计算依据。财报披露截止日由宿主提供，默认最新。",
                SHARED,
                json!({"asOf":"披露日","rows":[{"quarter":"自然季度","MU":"number | null","NVDA":"number | null","MU_end":"date | null","NVDA_end":"date | null"}],"filings":"申报明细数组"}),
                |ctx, params: ReportsArgs| {
                    Box::pin(async move {
                        let cutoff = parse_cutoff(ctx.date)?;
                        let tickers = symbols(params.symbols)?;
                        let reports = fetch(ctx.sources, ctx.epoch, &tickers).await?;
                        let mut result = compare(
                            &reports.companies,
                            &tickers,
                            cutoff,
                            params.quarters as usize,
                        )?;
                        if let Some(cache) = reports.cache {
                            result["secCache"] = cache;
                        }
                        Ok(result)
                    })
                },
            ),
            SourceTool::new(
                "sec_filings_list",
                "查询指定美股/ADR 在 SEC EDGAR 的申报清单（支持 10-K、10-Q、20-F、6-K、8-K、Form 4），返回申报编号 accession、表格类型、披露日、报告期、8-K 条款代码（如 2.02 业绩公告、5.02 高管变动）及原文链接。严格按截止日过滤。",
                SHARED,
                json!({
                    "asOf": "date",
                    "rows": [{"symbol": "string", "accession": "string", "form": "string", "filed_date": "date", "report_date": "string", "items": "string", "description": "string", "doc_url": "string"}]
                }),
                |ctx, args: FilingsListArgs| {
                    Box::pin(async move {
                        let cutoff = parse_cutoff(ctx.date)?;
                        let sym = Sources::validated_equity_symbol(args.symbol.trim().replace('.', "-"))?;
                        let forms: Vec<String> = args
                            .forms
                            .into_iter()
                            .map(|f| f.trim().to_ascii_uppercase())
                            .filter(|f| !f.is_empty() && f.len() <= 12)
                            .collect();
                        if forms.is_empty() {
                            return Err("请至少指定一种 SEC 申报表格类型".into());
                        }
                        let limit = args.limit.clamp(1, 50);
                        fetch_submissions_list(ctx.sources, ctx.epoch, &sym, &forms, cutoff, limit)
                            .await
                    })
                },
            ),
            SourceTool::new(
                "sec_company_facts",
                "AI 财报取证工具：读取指定美股/ADR 在 SEC Company Facts (US-GAAP / IFRS-full / DEI) 中的真实三表科目原始数值（含营收、成本、毛利、研发、销管、营业利润、净利、EPS、SBC、经营现金流、CapEx、回购、分红、现金、负债、应收、存货、递延收入、总资产/权益、股本），严格按截止日过滤。供 AI 核实后调用 save_company_financials 入仓。",
                &[Caller::Agent],
                json!({
                    "asOf": "date",
                    "symbol": "string",
                    "cik": "integer",
                    "rows": [{"field": "string", "tag": "string", "taxonomy": "string", "unit": "string", "form": "string", "fy": "integer", "fp": "string", "start": "string | null", "end": "date", "filed": "date", "accession": "string", "val": "number"}]
                }),
                |ctx, args: CompanyFactsArgs| {
                    Box::pin(async move {
                        let cutoff = parse_cutoff(ctx.date)?;
                        let sym = Sources::validated_equity_symbol(args.symbol.trim().replace('.', "-"))?;
                        fetch_company_facts_context(
                            ctx.sources,
                            ctx.epoch,
                            &sym,
                            args.group,
                            &args.concepts,
                            args.periods.clamp(1, 12),
                            cutoff,
                        )
                        .await
                    })
                },
            ),
            SourceTool::new(
                "sec_insider_trades",
                "查询指定美股在 SEC EDGAR 最近披露的 Form 4 内部人交易记录（高管/董事买入 P、卖出 S、授予 A 等，含姓名、职位、股数、价格、金额与交易后持股）。严格按披露日过滤并本地缓存。",
                SHARED,
                json!({
                    "asOf": "date",
                    "rows": [{"symbol": "string", "accession": "string", "filed_date": "date", "transaction_date": "date", "insider_name": "string", "insider_title": "string", "is_director": "boolean", "is_officer": "boolean", "transaction_code": "string", "shares": "number", "price": "number | null", "total_value": "number | null", "acquired_disposed": "string", "shares_after": "number | null"}]
                }),
                |ctx, args: InsiderArgs| {
                    Box::pin(async move {
                        let cutoff = parse_cutoff(ctx.date)?;
                        let sym = Sources::validated_equity_symbol(args.symbol.trim().replace('.', "-"))?;
                        fetch_insider_trades(
                            ctx.sources,
                            ctx.epoch,
                            &sym,
                            cutoff,
                            args.limit.clamp(1, 30),
                        )
                        .await
                    })
                },
            ),
        ],
    }
}
