//! Reported, USD-denominated GAAP facts for the requested US issuers.
//! Keep each filing's own period, accession and date. A comparative column in
//! a newer filing does not belong to that filing's fiscal year.
mod facts;
mod insiders;
mod submissions;

use crate::warehouse::{transport::SecError, Stamp};
use crate::{
    model::Result,
    sources::Sources,
    tools::{Caller, ConnectionSource, SourceTool, SHARED},
};
use chrono::{Datelike, NaiveDate, Utc};
use facts::fetch_company_facts_context;
use insiders::fetch_insider_trades;
use rusqlite::{named_params, params, OptionalExtension};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use submissions::{fetch_submissions_list, sync_submissions};

fn example_symbols() -> Vec<String> {
    vec!["MU".into(), "NVDA".into()]
}
fn symbols(input: Vec<String>) -> Result<Vec<String>> {
    let list = input
        .into_iter()
        .map(|s| Sources::validated_equity_symbol(s.trim().replace('.', "-")))
        .collect::<Result<Vec<_>>>()?;
    if !(1..=6).contains(&list.len()) || list.iter().collect::<BTreeSet<_>>().len() != list.len() {
        return Err("sec.symbols".into());
    }
    Ok(list)
}
const REVENUE_TAGS: [&str; 3] = [
    "RevenueFromContractWithCustomerExcludingAssessedTax",
    "Revenues",
    "SalesRevenueNet",
];

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Reports {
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

#[derive(Deserialize, JsonSchema, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FactGroup {
    Income,
    Cashflow,
    Balance,
    #[default]
    All,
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

pub fn source() -> ConnectionSource {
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
                |ctx, params: Reports| {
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

fn parse_cutoff(raw: &str) -> Result<NaiveDate> {
    if raw.is_empty() {
        Ok(Utc::now().date_naive())
    } else {
        date(raw)
            .filter(|d| *d <= Utc::now().date_naive())
            .ok_or_else(|| "请选择有效的财报披露截止日".into())
    }
}

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

#[derive(Debug, Clone)]
struct Amounts {
    start: NaiveDate,
    revenue: i64,
    profit: i64,
    tag: String,
}
#[derive(Debug)]
struct Filing {
    filed: NaiveDate,
    end: NaiveDate,
    accession: String,
    observed: String,
    fy: i64,
    fp: String,
    direct: Option<Amounts>,
    cumulative: Option<Amounts>,
}
pub struct Company {
    filings: Vec<Filing>,
}

fn usd<'a>(data: &'a Value, name: &str) -> &'a [Value] {
    data["facts"]["us-gaap"][name]["units"]["USD"]
        .as_array()
        .map_or(&[], Vec::as_slice)
}

fn parse(data: &Value, cik: u32) -> Result<Company> {
    if data["cik"].as_u64() != Some(cik as u64) {
        return Err("SEC 返回的公司标识不匹配".into());
    }
    let mut revenues = BTreeMap::new();
    for tag in REVENUE_TAGS {
        for r in usd(data, tag) {
            if let (Some(id), Some(start), Some(end), Some(value)) = (
                r["accn"].as_str(),
                r["start"].as_str(),
                r["end"].as_str(),
                r["val"].as_i64(),
            ) {
                revenues.entry((id, start, end)).or_insert((value, tag));
            }
        }
    }
    // Use the current period of the filing, not the same quarter a year earlier.
    let mut periods = BTreeMap::new();
    for &(id, _, end) in revenues.keys() {
        periods
            .entry(id)
            .and_modify(|d: &mut &str| *d = (*d).max(end))
            .or_insert(end);
    }
    let mut filings = BTreeMap::new();
    for g in usd(data, "GrossProfit") {
        let (
            Some(id),
            Some(start),
            Some(end),
            Some(filed),
            Some(profit),
            Some(fp),
            Some(fy),
            Some(form),
        ) = (
            g["accn"].as_str(),
            g["start"].as_str(),
            g["end"].as_str(),
            g["filed"].as_str(),
            g["val"].as_i64(),
            g["fp"].as_str(),
            g["fy"].as_i64(),
            g["form"].as_str(),
        )
        else {
            continue;
        };
        if !matches!(
            (form, fp),
            ("10-Q" | "10-Q/A", "Q1" | "Q2" | "Q3") | ("10-K" | "10-K/A", "FY")
        ) || periods.get(id) != Some(&end)
        {
            continue;
        }
        let Some(&(revenue, tag)) = revenues.get(&(id, start, end)) else {
            continue;
        };
        let (Some(start), Some(end), Some(filed)) = (date(start), date(end), date(filed)) else {
            continue;
        };
        if filed < end || revenue <= 0 {
            continue;
        }
        let filing = filings.entry(id).or_insert_with(|| Filing {
            accession: id.to_owned(),
            observed: Utc::now().to_rfc3339(),
            end,
            filed,
            fy,
            fp: fp.into(),
            direct: None,
            cumulative: None,
        });
        let amount = Amounts {
            start,
            revenue,
            profit,
            tag: tag.to_string(),
        };
        match ((end - start).num_days() + 1, fp) {
            (75..=105, _) => filing.direct = Some(amount),
            (255..=294, "Q3") | (350..=380, "FY") => filing.cumulative = Some(amount),
            _ => {}
        }
    }
    if filings.is_empty() {
        return Err("SEC 未提供可核对的美元营收和毛利额".into());
    }
    let mut filings: Vec<_> = filings.into_values().collect();
    filings.sort_by_key(|f| (f.filed, f.end));
    Ok(Company { filings })
}

fn single_quarter<'a>(f: &Filing, filings: &'a [Filing]) -> Option<(Amounts, Option<&'a Filing>)> {
    if let Some(amount) = &f.direct {
        return Some((amount.clone(), None));
    }
    if f.fp != "FY" {
        return None;
    }
    // Q4 is only derivable from the same fiscal year's annual and nine-month
    // statements. Never subtract a single quarter or another revenue tag.
    let annual = f.cumulative.as_ref()?;
    let q3 = filings.iter().rev().find(|p| {
        p.fp == "Q3"
            && p.fy == f.fy
            && p.filed <= f.filed
            && (75..=105).contains(&(f.end - p.end).num_days())
            && p.cumulative
                .as_ref()
                .is_some_and(|v| v.start == annual.start && v.tag == annual.tag)
    })?;
    let nine = q3.cumulative.as_ref()?;
    let revenue = annual.revenue.checked_sub(nine.revenue)?;
    if revenue <= 0 {
        return None;
    }
    Some((
        Amounts {
            start: q3.end.succ_opt()?,
            revenue,
            profit: annual.profit.checked_sub(nine.profit)?,
            tag: annual.tag.clone(),
        },
        Some(q3),
    ))
}

fn quarters(c: &Company, cutoff: NaiveDate) -> BTreeMap<i32, (&Filing, Amounts, Option<&Filing>)> {
    let mut by_quarter = BTreeMap::new();
    for f in c.filings.iter().filter(|f| f.filed <= cutoff) {
        let key = f.end.year() * 4 + f.end.month0() as i32 / 3;
        if let Some((amount, prior)) = single_quarter(f, &c.filings) {
            by_quarter.insert(key, (f, amount, prior));
        }
    }
    by_quarter
}

fn compare(
    companies: &[Company],
    tickers: &[String],
    cutoff: NaiveDate,
    count: usize,
) -> Result<Value> {
    let series: Vec<_> = companies.iter().map(|c| quarters(c, cutoff)).collect();
    let last = series
        .iter()
        .filter_map(|s| s.keys().next_back())
        .max()
        .copied()
        .ok_or("error.secMissing")?;
    let mut rows = vec![];
    let mut filings = vec![];
    let mut as_of = None;
    let mut ends = json!({});
    for key in last + 1 - count as i32..=last {
        let label = format!("{}Q{}", key / 4, key % 4 + 1);
        let mut row = json!({"quarter":label});
        for (i, symbol) in tickers.iter().map(String::as_str).enumerate() {
            let end_key = format!("{symbol}_end");
            let Some((f, a, q3)) = series[i].get(&key) else {
                row[symbol] = Value::Null;
                row[end_key] = Value::Null;
                continue;
            };
            let margin = (a.profit as f64 / a.revenue as f64 * 10_000.).round() / 100.;
            row[symbol] = json!(margin);
            row[end_key] = json!(f.end.to_string());
            ends[symbol] = json!(f.end.to_string());
            as_of = as_of.max(Some(f.filed));
            filings.push(json!({"symbol":symbol,"quarter":label,"fy":f.fy,
                "fp":if f.fp=="FY"{"Q4"}else{&f.fp},"start":a.start.to_string(),"end":f.end.to_string(),
                "filed":f.filed.to_string(),"accession":f.accession,"revenueTag":a.tag,"unit":"USD",
                "revenue":a.revenue,"grossProfit":a.profit,"grossMarginPct":margin,
                "method":if q3.is_some(){"annual_minus_nine_months"}else{"reported"},
                "nineMonthAccession":q3.map(|p|&p.accession),"observedAt":f.observed}));
        }
        rows.push(row);
    }
    Ok(
        json!({"rows":rows,"asOf":as_of.ok_or("所选日期前没有可用财报")?.to_string(),"periodEnds":ends,"filings":filings}),
    )
}

const INDEX: &str = "sec/issuer-index";
const INDEX_TTL: i64 = 7 * 86_400; // 7 days (ticker <-> CIK map rarely changes)
const FILINGS_TTL: i64 = 21_600; // 6 hours (quarterly/event filings)
const FORM4_RETRY_TTL: i64 = 21_600; // 6 hours before retrying a failed Form 4 XML fetch
fn parse_index(data: &Value) -> Result<BTreeMap<String, u32>> {
    let mut result = BTreeMap::new();
    for record in data.as_object().ok_or("sec.index")?.values() {
        let Some(ticker) = record["ticker"].as_str() else {
            continue;
        };
        let Some(cik) = record["cik_str"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v > 0)
        else {
            continue;
        };
        let symbol = ticker.to_ascii_uppercase();
        if result
            .insert(symbol.clone(), cik)
            .is_some_and(|prior| prior != cik)
        {
            result.insert(symbol, 0);
        }
    }
    result.retain(|_, v| *v != 0);
    if result.is_empty() {
        return Err("sec.index".into());
    }
    Ok(result)
}

async fn sync_index(http: &reqwest::Client, s: &Sources, epoch: u64) -> Result<()> {
    let w = &s.warehouse;
    let _guard = w.lock(INDEX).await;
    let stamp = w.stamp(INDEX)?;
    if stamp.fresh() {
        return Ok(());
    }
    let (json, updated) = s
        .download(
            epoch,
            "www.sec.gov",
            http.get("https://www.sec.gov/files/company_tickers.json"),
            &stamp,
            INDEX_TTL,
            8 * 1024 * 1024,
        )
        .await?;
    let index = json.as_ref().map(parse_index).transpose()?;
    s.access(epoch)?;
    w.with_blocking(move |db| {
        let tx = db.transaction()?;
        if let Some(index) = index {
            tx.execute("DELETE FROM _sec_issuers", [])?;
            let mut insert = tx.prepare("INSERT INTO _sec_issuers(symbol,cik) VALUES (?1,?2)")?;
            for (symbol, cik) in index {
                insert.execute(params![symbol, cik])?;
            }
        }
        updated.save(&tx, INDEX)?;
        tx.commit()
    })
    .await
}

pub(crate) struct Batch {
    companies: Vec<Company>,
    pub(crate) cache: Option<Value>,
}

const DEFAULT_SEC_CONTACT: &str = "contact@traday.cloud.run";

fn client_id(dir: &std::path::Path, process: Option<String>) -> Result<String> {
    let configured = match process.filter(|v| !v.trim().is_empty()) {
        Some(v) => Some(v),
        None => crate::connection_env::read_file(dir)?.remove("TRADAY_SEC_USER_AGENT"),
    };
    let id = configured.as_deref().unwrap_or("").trim();
    if id.bytes().any(|b| !b.is_ascii_graphic() && b != b' ') || id.len() > 256 {
        return Err("error.secClient".into());
    }
    let app = concat!("traday-desktop/", env!("CARGO_PKG_VERSION"));
    Ok(if id.is_empty() {
        // SEC EDGAR Fair Access requires a space-separated `AppName/Version email@domain` token
        // (parenthesized comments or missing emails are rejected with HTTP 403 by SEC Akamai WAF).
        format!("{app} {DEFAULT_SEC_CONTACT}")
    } else if !id.contains(' ') && id.contains('@') {
        format!("{app} {id}")
    } else {
        id.to_owned()
    })
}

pub(crate) async fn fetch(sources: &Sources, epoch: u64, tickers: &[String]) -> Result<Batch> {
    use crate::warehouse::transport::SecError;
    if !sources.authorized(epoch)?.contains_key("sec_filings") {
        return Err(SecError::Disabled.into());
    }
    match refresh(sources, epoch, tickers).await {
        Ok(companies) => Ok(Batch {
            companies,
            cache: None,
        }),
        Err(reason)
            if SecError::from_code(&reason).is_some_and(SecError::allows_cache_fallback) =>
        {
            sources.access(epoch)?;
            cached_batch(&sources.warehouse, tickers, &reason)
        }
        Err(error) => Err(error),
    }
}

// Only transport failures may fall back to stored facts. Never replace a missing
// issuer, cross a known CIK change or advance a sync stamp on a failed refresh.
fn cached_batch(
    w: &crate::warehouse::Warehouse,
    tickers: &[String],
    reason: &str,
) -> Result<Batch> {
    let mut companies = Vec::with_capacity(tickers.len());
    let mut oldest: Option<String> = None;
    for symbol in tickers {
        let (conflict, missing, observed, company) = w.with(|db| {
            let (conflict, missing, observed): (bool, bool, Option<String>) = db.query_row(
                "SELECT
                   EXISTS(SELECT 1 FROM _sec_issuers i JOIN _filing_issuers f USING(symbol)
                          WHERE i.symbol=?1 AND i.cik<>f.cik),
                   EXISTS(SELECT 1 FROM _sec_issuers)
                     AND NOT EXISTS(SELECT 1 FROM _sec_issuers WHERE symbol=?1),
                   (SELECT observed FROM _sync WHERE resource=?2)",
                params![symbol, format!("sec/{symbol}")],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            Ok((conflict, missing, observed, read(db, symbol)?))
        })?;
        if conflict {
            return Err(format!("SEC EDGAR · {symbol} · CIK mismatch"));
        }
        if missing || company.filings.is_empty() {
            return Err(reason.to_owned());
        }
        let time = observed
            .filter(|v| chrono::DateTime::parse_from_rfc3339(v).is_ok())
            .ok_or(reason)?;
        if oldest.as_ref().is_none_or(|prior| time < *prior) {
            oldest = Some(time);
        }
        companies.push(company);
    }
    Ok(Batch {
        companies,
        cache: Some(json!({"reason":reason,"observedAt":oldest.ok_or(reason)?})),
    })
}

async fn refresh(sources: &Sources, epoch: u64, tickers: &[String]) -> Result<Vec<Company>> {
    let http = sec_http_client(sources)?;
    sync_index(&http, sources, epoch).await?;
    let mut resolved = Vec::with_capacity(tickers.len());
    for symbol in tickers {
        let cik = lookup_cik(&sources.warehouse, symbol)?;
        resolved.push((symbol.as_str(), cik));
    }
    let futs = resolved
        .into_iter()
        .map(|(symbol, cik)| {
            let http = &http;
            Box::pin(async move { get(http, sources, epoch, cik, symbol).await })
                as crate::warehouse::transport::BoxFuture<'_, Result<Company>>
        })
        .collect();
    let companies = crate::warehouse::transport::try_join_all(futs).await?;
    sources.access(epoch)?;
    Ok(companies)
}

fn read(db: &rusqlite::Connection, symbol: &str) -> rusqlite::Result<Company> {
    let mut q = db.prepare(
        "SELECT accession,filed,period_end,fy,fp,period_start,revenue,gross_profit,revenue_tag,
                cumulative_start,cumulative_revenue,cumulative_gross_profit,cumulative_tag,observed_at
         FROM _filings WHERE symbol=?1 ORDER BY filed,period_end,accession",
    )?;
    let rows = q.query_map([symbol], |r| {
        let direct = match r.get::<_, Option<NaiveDate>>("period_start")? {
            Some(start) => Some(Amounts {
                start,
                revenue: r.get("revenue")?,
                profit: r.get("gross_profit")?,
                tag: r.get("revenue_tag")?,
            }),
            None => None,
        };
        let cumulative = match r.get::<_, Option<NaiveDate>>("cumulative_start")? {
            Some(start) => Some(Amounts {
                start,
                revenue: r.get("cumulative_revenue")?,
                profit: r.get("cumulative_gross_profit")?,
                tag: r.get("cumulative_tag")?,
            }),
            None => None,
        };
        Ok(Filing {
            accession: r.get("accession")?,
            filed: r.get("filed")?,
            end: r.get("period_end")?,
            fy: r.get("fy")?,
            fp: r.get("fp")?,
            direct,
            cumulative,
            observed: r.get("observed_at")?,
        })
    })?;
    Ok(Company {
        filings: rows.collect::<rusqlite::Result<_>>()?,
    })
}

fn save(
    db: &mut rusqlite::Connection,
    key: &str,
    symbol: &str,
    company: &Company,
    stamp: &Stamp,
) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO _filings(
                symbol,accession,filed,period_end,fy,fp,
                period_start,revenue,gross_profit,revenue_tag,
                cumulative_start,cumulative_revenue,cumulative_gross_profit,cumulative_tag,
                observed_at
             ) VALUES(
                :symbol,:accession,:filed,:period_end,:fy,:fp,
                :period_start,:revenue,:gross_profit,:revenue_tag,
                :cumulative_start,:cumulative_revenue,:cumulative_gross_profit,:cumulative_tag,
                :observed_at
             )
             ON CONFLICT(symbol,accession) DO UPDATE SET
               (filed,period_end,fy,fp,period_start,revenue,gross_profit,revenue_tag,cumulative_start,cumulative_revenue,cumulative_gross_profit,cumulative_tag,observed_at)
               =(excluded.filed,excluded.period_end,excluded.fy,excluded.fp,excluded.period_start,excluded.revenue,excluded.gross_profit,excluded.revenue_tag,excluded.cumulative_start,excluded.cumulative_revenue,excluded.cumulative_gross_profit,excluded.cumulative_tag,excluded.observed_at)
             WHERE (filed,period_end,fy,fp,period_start,revenue,gross_profit,revenue_tag,cumulative_start,cumulative_revenue,cumulative_gross_profit,cumulative_tag)
               IS NOT (excluded.filed,excluded.period_end,excluded.fy,excluded.fp,excluded.period_start,excluded.revenue,excluded.gross_profit,excluded.revenue_tag,excluded.cumulative_start,excluded.cumulative_revenue,excluded.cumulative_gross_profit,excluded.cumulative_tag)",
        )?;
        for f in &company.filings {
            let d = f.direct.as_ref();
            let t = f.cumulative.as_ref();
            stmt.execute(named_params! {
                ":symbol": symbol,
                ":accession": f.accession,
                ":filed": f.filed,
                ":period_end": f.end,
                ":fy": f.fy,
                ":fp": f.fp,
                ":period_start": d.map(|a| a.start),
                ":revenue": d.map(|a| a.revenue),
                ":gross_profit": d.map(|a| a.profit),
                ":revenue_tag": d.map(|a| &a.tag),
                ":cumulative_start": t.map(|a| a.start),
                ":cumulative_revenue": t.map(|a| a.revenue),
                ":cumulative_gross_profit": t.map(|a| a.profit),
                ":cumulative_tag": t.map(|a| &a.tag),
                ":observed_at": stamp.observed,
            })?;
        }
    }
    stamp.save(&tx, key)?;
    tx.commit()
}
async fn get(
    http: &reqwest::Client,
    s: &Sources,
    epoch: u64,
    cik: u32,
    symbol: &str,
) -> Result<Company> {
    let w = &s.warehouse;
    let key = format!("sec/{symbol}");
    let _guard = w.lock(&key).await;
    let mut stamp = w.stamp(&key)?;
    let existing = w.with(|c| read(c, symbol))?;
    // An accession prefix may identify the filing agent, not the issuer.
    let prior_cik = s.warehouse.with(|db| {
        db.execute(
            "INSERT OR IGNORE INTO _filing_issuers VALUES (?1,?2)",
            params![symbol, cik],
        )?;
        db.query_row(
            "SELECT cik FROM _filing_issuers WHERE symbol=?1",
            [symbol],
            |r| r.get::<_, u32>(0),
        )
    })?;
    if prior_cik != cik {
        return Err(format!("SEC EDGAR · {symbol} · CIK mismatch"));
    }
    const HOST: &str = "data.sec.gov";
    if !existing.filings.is_empty() {
        if stamp.fresh() {
            return Ok(existing);
        }
        // Share the conditional-GET submissions cache with filings list & insider trades.
        // Avoid downloading the multi-MB companyfacts snapshot when the latest 10-K/10-Q
        // accession has already been imported.
        sync_submissions(http, s, epoch, cik, symbol).await?;
        let newest: Option<String> = w.with(|db| {
            db.query_row(
                "SELECT accession FROM _sec_submissions
                 WHERE symbol=?1 AND UPPER(form) IN ('10-K','10-Q','10-K/A','10-Q/A')
                 ORDER BY filed_date DESC, accession DESC LIMIT 1",
                [symbol],
                |r| r.get(0),
            )
            .optional()
        })?;
        if newest
            .as_deref()
            .is_some_and(|id| existing.filings.iter().any(|f| f.accession == id))
        {
            stamp.next_check = Utc::now().timestamp() + FILINGS_TTL;
            w.with(|db| stamp.save(db, &key))?;
            return Ok(existing);
        }
    }
    let req = http.get(format!(
        "https://{HOST}/api/xbrl/companyfacts/CIK{cik:010}.json"
    ));
    let (body, updated) = s
        .download(epoch, HOST, req, &stamp, FILINGS_TTL, 24 * 1024 * 1024)
        .await
        .map_err(|e| map_sec_error(symbol, e))?;
    let Some(data) = body else {
        w.with(|db| updated.save(db, &key))?;
        return Ok(existing);
    };
    let company = tokio::task::spawn_blocking(move || parse(&data, cik))
        .await
        .map_err(|_| "error.secParse")??;
    s.access(epoch)?;
    let key_owned = key.clone();
    let sym_owned = symbol.to_owned();
    w.with_blocking(move |db| {
        save(db, &key_owned, &sym_owned, &company, &updated)?;
        read(db, &sym_owned)
    })
    .await
}

fn map_sec_error(symbol: &str, err: String) -> String {
    if err.starts_with("sec.") {
        err
    } else {
        format!("{symbol} SEC · {err}")
    }
}

fn sec_http_client(sources: &Sources) -> Result<reqwest::Client> {
    let id = client_id(
        &sources.connection_dir,
        std::env::var("TRADAY_SEC_USER_AGENT").ok(),
    )?;
    sources.sec_client(&id)
}

fn lookup_cik(warehouse: &crate::warehouse::Warehouse, symbol: &str) -> Result<u32> {
    warehouse
        .with(|db| {
            db.query_row(
                "SELECT cik FROM _sec_issuers WHERE symbol=?1",
                [symbol],
                |row| row.get::<_, u32>(0),
            )
            .optional()
        })?
        .ok_or_else(|| format!("SEC EDGAR · {symbol} · CIK unavailable"))
}

async fn resolve_cik(
    http: &reqwest::Client,
    sources: &Sources,
    epoch: u64,
    symbol: &str,
) -> Result<u32> {
    if !sources.authorized(epoch)?.contains_key("sec_filings") {
        return Err(SecError::Disabled.into());
    }
    sync_index(http, sources, epoch).await?;
    lookup_cik(&sources.warehouse, symbol)
}

async fn sec_context(
    sources: &Sources,
    epoch: u64,
    symbol: &str,
) -> Result<(reqwest::Client, u32)> {
    let http = sec_http_client(sources)?;
    let cik = resolve_cik(&http, sources, epoch, symbol).await?;
    Ok((http, cik))
}

#[cfg(test)]
mod tests;
