//! Reported, USD-denominated GAAP facts for the requested US issuers.
//! Keep each filing's own period, accession and date. A comparative column in
//! a newer filing does not belong to that filing's fiscal year.
use crate::warehouse::Stamp;
use crate::{
    model::Result,
    sources::Sources,
    tools::{Caller, ConnectionSource, SourceTool, SHARED},
};
use chrono::{Datelike, NaiveDate, Utc};
use rusqlite::{named_params, params, OptionalExtension};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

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
        format!("{app} (+https://github.com/Fengrui-Liu/traday; SEC financial statements)")
    } else if !id.contains(' ') && id.contains('@') {
        format!("{app} {id}")
    } else {
        id.to_owned()
    })
}

pub(crate) async fn fetch(sources: &Sources, epoch: u64, tickers: &[String]) -> Result<Batch> {
    if !sources.authorized(epoch)?.contains_key("sec_filings") {
        return Err("sec.disabled".into());
    }
    match refresh(sources, epoch, tickers).await {
        Ok(companies) => Ok(Batch {
            companies,
            cache: None,
        }),
        Err(reason)
            if matches!(
                reason.as_str(),
                "sec.forbidden"
                    | "sec.undeclared"
                    | "sec.rateLimited"
                    | "sec.cooldown"
                    | "sec.unavailable"
            ) =>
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
    use rusqlite::OptionalExtension;
    let http = sec_http_client(sources)?;
    sync_index(&http, sources, epoch).await?;
    let mut resolved = Vec::with_capacity(tickers.len());
    for symbol in tickers {
        let cik = sources
            .warehouse
            .with(|db| {
                db.query_row(
                    "SELECT cik FROM _sec_issuers WHERE symbol=?1",
                    [symbol],
                    |row| row.get::<_, u32>(0),
                )
                .optional()
            })?
            .ok_or_else(|| format!("SEC EDGAR · {symbol} · CIK unavailable"))?;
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
        .map_err(|e| {
            if e.starts_with("sec.") {
                e
            } else {
                format!("{symbol} SEC · {e}")
            }
        })?;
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

fn sec_http_client(sources: &Sources) -> Result<reqwest::Client> {
    let id = client_id(
        &sources.connection_dir,
        std::env::var("TRADAY_SEC_USER_AGENT").ok(),
    )?;
    sources.sec_client(&id)
}

async fn resolve_cik(
    http: &reqwest::Client,
    sources: &Sources,
    epoch: u64,
    symbol: &str,
) -> Result<u32> {
    if !sources.authorized(epoch)?.contains_key("sec_filings") {
        return Err("sec.disabled".into());
    }
    sync_index(http, sources, epoch).await?;
    sources
        .warehouse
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

pub(crate) fn parse_submissions_json(
    symbol: &str,
    cik: u32,
    manifest: &Value,
    observed: &str,
) -> Result<Vec<Value>> {
    let recent = &manifest["filings"]["recent"];
    let accns = recent["accessionNumber"]
        .as_array()
        .ok_or("error.secCatalog")?;
    let forms = recent["form"].as_array().ok_or("error.secCatalog")?;
    let filed = recent["filingDate"].as_array().ok_or("error.secCatalog")?;
    let report = recent["reportDate"].as_array();
    let docs = recent["primaryDocument"].as_array();
    let items = recent["items"].as_array();
    let descs = recent["primaryDocDescription"].as_array();

    // Persist all entries from SEC's `filings.recent` manifest (typically <= 1,000 rows)
    // so downstream form and Point-in-Time cutoff filters never miss older 10-K/10-Q filings
    // sitting behind bursts of recent Form 4 / 8-K submissions.
    const MAX_RECENT_SUBMISSIONS: usize = 5_000;
    let mut rows = Vec::new();
    let len = accns
        .len()
        .min(forms.len())
        .min(filed.len())
        .min(MAX_RECENT_SUBMISSIONS);
    for i in 0..len {
        let (Some(accn), Some(form), Some(filed_date)) =
            (accns[i].as_str(), forms[i].as_str(), filed[i].as_str())
        else {
            continue;
        };
        if date(filed_date).is_none() {
            continue;
        }
        let report_date = report
            .and_then(|a| a.get(i))
            .and_then(Value::as_str)
            .unwrap_or("");
        let primary_doc = docs
            .and_then(|a| a.get(i))
            .and_then(Value::as_str)
            .unwrap_or("");
        let item_str = match items.and_then(|a| a.get(i)) {
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(","),
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        };
        let description = descs
            .and_then(|a| a.get(i))
            .and_then(Value::as_str)
            .unwrap_or("");
        let clean_accn = accn.replace('-', "");
        let doc_url = if primary_doc.is_empty() {
            format!("https://www.sec.gov/Archives/edgar/data/{cik}/{clean_accn}/")
        } else {
            format!("https://www.sec.gov/Archives/edgar/data/{cik}/{clean_accn}/{primary_doc}")
        };
        rows.push(json!({
            "symbol": symbol,
            "accession": accn,
            "form": form,
            "filed_date": filed_date,
            "report_date": report_date,
            "primary_document": primary_doc,
            "items": item_str,
            "description": description,
            "doc_url": doc_url,
            "observed_at": observed,
        }));
    }
    Ok(rows)
}

async fn sync_submissions(
    http: &reqwest::Client,
    sources: &Sources,
    epoch: u64,
    cik: u32,
    symbol: &str,
) -> Result<()> {
    const HOST: &str = "data.sec.gov";
    let w = &sources.warehouse;
    let key = format!("sec/submissions/{symbol}");
    let _guard = w.lock(&key).await;
    let stamp = w.stamp(&key)?;
    if stamp.fresh() {
        return Ok(());
    }
    let req = http.get(format!("https://{HOST}/submissions/CIK{cik:010}.json"));
    let (body, updated) = sources
        .download(epoch, HOST, req, &stamp, FILINGS_TTL, 6_000_000)
        .await
        .map_err(|e| {
            if e.starts_with("sec.") {
                e
            } else {
                format!("{symbol} SEC · {e}")
            }
        })?;
    if let Some(manifest) = body {
        let rows = parse_submissions_json(symbol, cik, &manifest, &updated.observed)?;
        sources.access(epoch)?;
        let sym_owned = symbol.to_owned();
        let key_owned = key.clone();
        w.with_blocking(move |db| {
            let tx = db.transaction()?;
            {
                let mut stmt = tx.prepare(
                    "INSERT INTO _sec_submissions(
                       symbol,accession,form,filed_date,report_date,primary_document,items,description,doc_url,observed_at
                     ) VALUES(
                       :symbol,:accession,:form,:filed_date,:report_date,:primary_document,:items,:description,:doc_url,:observed_at
                     )
                     ON CONFLICT(symbol,accession) DO UPDATE SET
                       form=excluded.form, filed_date=excluded.filed_date, report_date=excluded.report_date,
                       primary_document=excluded.primary_document, items=excluded.items,
                       description=excluded.description, doc_url=excluded.doc_url, observed_at=excluded.observed_at",
                )?;
                for r in &rows {
                    stmt.execute(named_params! {
                        ":symbol": r["symbol"].as_str().unwrap_or(&sym_owned),
                        ":accession": r["accession"].as_str().unwrap_or(""),
                        ":form": r["form"].as_str().unwrap_or(""),
                        ":filed_date": r["filed_date"].as_str().unwrap_or(""),
                        ":report_date": r["report_date"].as_str().unwrap_or(""),
                        ":primary_document": r["primary_document"].as_str().unwrap_or(""),
                        ":items": r["items"].as_str().unwrap_or(""),
                        ":description": r["description"].as_str().unwrap_or(""),
                        ":doc_url": r["doc_url"].as_str().unwrap_or(""),
                        ":observed_at": &updated.observed,
                    })?;
                }
            }
            updated.save(&tx, &key_owned)?;
            tx.commit()
        })
        .await?;
    } else {
        w.with(|db| updated.save(db, &key))?;
    }
    Ok(())
}

async fn fetch_submissions_list(
    sources: &Sources,
    epoch: u64,
    symbol: &str,
    forms: &[String],
    cutoff: NaiveDate,
    limit: usize,
) -> Result<Value> {
    let http = sec_http_client(sources)?;
    let cik = resolve_cik(&http, sources, epoch, symbol).await?;
    sync_submissions(&http, sources, epoch, cik, symbol).await?;
    let cutoff_s = cutoff.to_string();
    let mut accepted_forms: Vec<String> = Vec::with_capacity(forms.len() * 2);
    for form in forms {
        let upper = form.to_ascii_uppercase();
        if !accepted_forms.contains(&upper) {
            accepted_forms.push(upper.clone());
        }
        let amended = format!("{upper}/A");
        if !accepted_forms.contains(&amended) {
            accepted_forms.push(amended);
        }
    }
    sources.warehouse.with(|db| {
        // Apply symbol, disclosure cutoff, and form filters in SQL *before* LIMIT so bursts of
        // unrelated filings (e.g. Form 4s) never truncate matching 10-K/10-Q rows.
        let placeholders = (0..accepted_forms.len())
            .map(|i| format!("?{}", i + 3))
            .collect::<Vec<_>>()
            .join(",");
        let limit_slot = accepted_forms.len() + 3;
        let sql = format!(
            "SELECT symbol,accession,form,filed_date,report_date,items,description,doc_url
             FROM _sec_submissions
             WHERE symbol=?1 AND filed_date<=?2 AND UPPER(form) IN ({placeholders})
             ORDER BY filed_date DESC, accession DESC
             LIMIT ?{limit_slot}"
        );
        let mut bind_values: Vec<rusqlite::types::Value> =
            Vec::with_capacity(accepted_forms.len() + 3);
        bind_values.push(symbol.to_owned().into());
        bind_values.push(cutoff_s.into());
        for f in &accepted_forms {
            bind_values.push(f.clone().into());
        }
        bind_values.push((limit as i64).into());

        let mut stmt = db.prepare(&sql)?;
        let rows: Vec<Value> = stmt
            .query_map(rusqlite::params_from_iter(bind_values), |r| {
                Ok(json!({
                    "symbol": r.get::<_, String>("symbol")?,
                    "accession": r.get::<_, String>("accession")?,
                    "form": r.get::<_, String>("form")?,
                    "filed_date": r.get::<_, String>("filed_date")?,
                    "report_date": r.get::<_, String>("report_date")?,
                    "items": r.get::<_, String>("items")?,
                    "description": r.get::<_, String>("description")?,
                    "doc_url": r.get::<_, String>("doc_url")?,
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let as_of = rows
            .first()
            .and_then(|r| r["filed_date"].as_str())
            .unwrap_or("")
            .to_owned();
        Ok(json!({"asOf": as_of, "rows": rows}))
    })
}

const PRESET_CONCEPTS: &[(&str, &str, &[&str])] = &[
    (
        "income",
        "revenue",
        &[
            "RevenueFromContractWithCustomerExcludingAssessedTax",
            "Revenues",
            "SalesRevenueNet",
            "Revenue",
        ],
    ),
    (
        "income",
        "cost_of_revenue",
        &["CostOfGoodsAndServicesSold", "CostOfRevenue", "CostOfSales"],
    ),
    ("income", "gross_profit", &["GrossProfit"]),
    (
        "income",
        "r_and_d",
        &[
            "ResearchAndDevelopmentExpense",
            "ResearchAndDevelopmentExpenseExcludingAcquiredInProcessCost",
        ],
    ),
    (
        "income",
        "sga",
        &[
            "SellingGeneralAndAdministrativeExpense",
            "GeneralAndAdministrativeExpense",
        ],
    ),
    (
        "income",
        "operating_income",
        &["OperatingIncomeLoss", "ProfitLossFromOperatingActivities"],
    ),
    ("income", "net_income", &["NetIncomeLoss", "ProfitLoss"]),
    (
        "income",
        "eps_basic",
        &["EarningsPerShareBasic", "BasicEarningsLossPerShare"],
    ),
    (
        "income",
        "eps_diluted",
        &["EarningsPerShareDiluted", "DilutedEarningsLossPerShare"],
    ),
    (
        "income",
        "sbc",
        &[
            "ShareBasedCompensation",
            "AllocatedShareBasedCompensationExpense",
        ],
    ),
    (
        "cashflow",
        "operating_cash_flow",
        &[
            "NetCashProvidedByUsedInOperatingActivities",
            "CashFlowsFromUsedInOperatingActivities",
        ],
    ),
    (
        "cashflow",
        "capex",
        &[
            "PaymentsToAcquirePropertyPlantAndEquipment",
            "PaymentsToAcquireProductiveAssets",
            "PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
        ],
    ),
    (
        "cashflow",
        "share_buybacks",
        &["PaymentsForRepurchaseOfCommonStock"],
    ),
    (
        "cashflow",
        "dividends_paid",
        &["PaymentsOfDividends", "PaymentsOfDividendsCommonStock"],
    ),
    (
        "balance",
        "cash_and_short_term_investments",
        &[
            "CashCashEquivalentsAndShortTermInvestments",
            "CashAndCashEquivalentsAtCarryingValue",
            "CashAndCashEquivalents",
        ],
    ),
    (
        "balance",
        "total_debt",
        &[
            "LongTermDebtAndCapitalLeaseObligations",
            "LongTermDebt",
            "DebtCurrent",
        ],
    ),
    (
        "balance",
        "accounts_receivable",
        &[
            "AccountsReceivableNetCurrent",
            "TradeAndOtherCurrentReceivables",
        ],
    ),
    ("balance", "inventory", &["InventoryNet", "Inventories"]),
    (
        "balance",
        "deferred_revenue",
        &[
            "ContractWithCustomerLiabilityCurrent",
            "DeferredRevenueCurrent",
            "ContractWithCustomerLiability",
        ],
    ),
    ("balance", "total_assets", &["Assets"]),
    ("balance", "total_liabilities", &["Liabilities"]),
    (
        "balance",
        "stockholders_equity",
        &["StockholdersEquity", "Equity"],
    ),
    (
        "balance",
        "shares_diluted",
        &[
            "WeightedAverageNumberOfDilutedSharesOutstanding",
            "EntityCommonStockSharesOutstanding",
        ],
    ),
];

pub(crate) fn extract_company_facts(
    data: &Value,
    group: FactGroup,
    custom_concepts: &[String],
    periods: usize,
    cutoff: NaiveDate,
) -> Vec<Value> {
    let cutoff_s = cutoff.to_string();
    let mut rows = Vec::new();
    let mut targets: Vec<(String, Vec<String>)> = Vec::new();
    if !custom_concepts.is_empty() {
        for c in custom_concepts {
            let trimmed = c.trim();
            if !trimmed.is_empty() && trimmed.len() <= 128 {
                targets.push((trimmed.to_owned(), vec![trimmed.to_owned()]));
            }
        }
    } else {
        for &(grp, field, tags) in PRESET_CONCEPTS {
            let include = match group {
                FactGroup::All => true,
                FactGroup::Income => grp == "income",
                FactGroup::Cashflow => grp == "cashflow",
                FactGroup::Balance => grp == "balance",
            };
            if include {
                targets.push((
                    field.to_owned(),
                    tags.iter().map(|s| (*s).to_owned()).collect(),
                ));
            }
        }
    }

    for (field, tags) in targets {
        let mut found_for_field = Vec::new();
        for tag in &tags {
            for taxonomy in ["us-gaap", "ifrs-full", "dei"] {
                let Some(units) = data["facts"][taxonomy][tag]["units"].as_object() else {
                    continue;
                };
                for (unit, list) in units {
                    let Some(arr) = list.as_array() else {
                        continue;
                    };
                    let mut candidates: Vec<&Value> = arr
                        .iter()
                        .filter(|item| {
                            let form = item["form"].as_str().unwrap_or("");
                            let filed = item["filed"].as_str().unwrap_or("");
                            matches!(
                                form,
                                "10-Q" | "10-Q/A" | "10-K" | "10-K/A" | "20-F" | "20-F/A" | "6-K"
                            ) && !filed.is_empty()
                                && filed <= cutoff_s.as_str()
                                && item["end"].is_string()
                                && item["val"].is_number()
                        })
                        .collect();
                    candidates.sort_by(|a, b| {
                        let ka = (
                            a["end"].as_str().unwrap_or(""),
                            a["filed"].as_str().unwrap_or(""),
                        );
                        let kb = (
                            b["end"].as_str().unwrap_or(""),
                            b["filed"].as_str().unwrap_or(""),
                        );
                        kb.cmp(&ka)
                    });
                    // Deduplicate by (start, end, fp) keeping latest filing
                    let mut seen = BTreeSet::new();
                    for item in candidates {
                        let start = item["start"].as_str().unwrap_or("").to_owned();
                        let end = item["end"].as_str().unwrap_or("").to_owned();
                        let fp = item["fp"].as_str().unwrap_or("").to_owned();
                        if !seen.insert((start.clone(), end.clone(), fp.clone())) {
                            continue;
                        }
                        found_for_field.push(json!({
                            "field": field,
                            "tag": tag,
                            "taxonomy": taxonomy,
                            "unit": unit,
                            "form": item["form"],
                            "fy": item["fy"],
                            "fp": fp,
                            "start": item["start"],
                            "end": end,
                            "filed": item["filed"],
                            "accession": item["accn"],
                            "val": item["val"],
                        }));
                        if found_for_field.len() >= periods {
                            break;
                        }
                    }
                    if !found_for_field.is_empty() {
                        break;
                    }
                }
                if !found_for_field.is_empty() {
                    break;
                }
            }
            if !found_for_field.is_empty() {
                break;
            }
        }
        rows.extend(found_for_field);
    }
    rows
}

async fn fetch_company_facts_context(
    sources: &Sources,
    epoch: u64,
    symbol: &str,
    group: FactGroup,
    custom_concepts: &[String],
    periods: usize,
    cutoff: NaiveDate,
) -> Result<Value> {
    const HOST: &str = "data.sec.gov";
    let http = sec_http_client(sources)?;
    let cik = resolve_cik(&http, sources, epoch, symbol).await?;
    let key = format!("sec/facts-raw/{symbol}");
    let _guard = sources.warehouse.lock(&key).await;
    let req = http.get(format!(
        "https://{HOST}/api/xbrl/companyfacts/CIK{cik:010}.json"
    ));
    let (body, _stamp) = sources
        .download(epoch, HOST, req, &Stamp::default(), 3600, 24 * 1024 * 1024)
        .await
        .map_err(|e| {
            if e.starts_with("sec.") {
                e
            } else {
                format!("{symbol} SEC · {e}")
            }
        })?;
    let data = body.ok_or("error.secMissing")?;
    let custom = custom_concepts.to_vec();
    let rows = tokio::task::spawn_blocking(move || {
        extract_company_facts(&data, group, &custom, periods, cutoff)
    })
    .await
    .map_err(|_| "error.secParse")?;
    let as_of = rows
        .iter()
        .filter_map(|r| r["filed"].as_str())
        .max()
        .unwrap_or("")
        .to_owned();
    Ok(json!({
        "symbol": symbol,
        "cik": cik,
        "asOf": as_of,
        "rows": rows,
    }))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Doc {
    #[serde(rename = "reportingOwner")]
    owners: Vec<Form4Owner>,
    non_derivative_table: Form4Table,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Owner {
    reporting_owner_id: Form4OwnerId,
    reporting_owner_relationship: Form4Rel,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4OwnerId {
    rpt_owner_name: String,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Rel {
    is_director: String,
    is_officer: String,
    officer_title: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Form4Table {
    #[serde(rename = "nonDerivativeTransaction")]
    txs: Vec<Form4Tx>,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Tx {
    transaction_date: Form4Val,
    transaction_coding: Form4Coding,
    transaction_amounts: Form4Amounts,
    post_transaction_amounts: Form4Post,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Coding {
    transaction_code: String,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Amounts {
    transaction_shares: Form4Val,
    transaction_price_per_share: Form4Val,
    transaction_acquired_disposed_code: Form4Val,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Post {
    shares_owned_following_transaction: Form4Val,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Form4Val {
    #[serde(rename = "$text")]
    text: String,
    value: String,
}
impl Form4Val {
    fn as_str(&self) -> &str {
        let v = self.value.trim();
        if v.is_empty() {
            self.text.trim()
        } else {
            v
        }
    }
    fn parse_f64(&self, positive_only: bool) -> Option<f64> {
        self.as_str()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && if positive_only { *v > 0.0 } else { *v >= 0.0 })
    }
}

pub(crate) fn parse_form4_xml(xml: &str) -> Vec<Value> {
    let Ok(doc) = quick_xml::de::from_str::<Form4Doc>(xml) else {
        return Vec::new();
    };
    let owner = doc.owners.first();
    let insider_name = owner
        .map(|o| o.reporting_owner_id.rpt_owner_name.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown");
    let insider_title = owner
        .map(|o| o.reporting_owner_relationship.officer_title.trim())
        .unwrap_or("");
    let flag = |s: &str| matches!(s.trim(), "1" | "true" | "True");
    let is_director = owner.is_some_and(|o| flag(&o.reporting_owner_relationship.is_director));
    let is_officer = owner.is_some_and(|o| flag(&o.reporting_owner_relationship.is_officer));

    doc.non_derivative_table
        .txs
        .into_iter()
        .filter_map(|tx| {
            let tx_date = tx.transaction_date.as_str();
            date(tx_date)?;
            let shares = tx.transaction_amounts.transaction_shares.parse_f64(true)?;
            Some(json!({
                "transaction_date": tx_date,
                "insider_name": insider_name,
                "insider_title": insider_title,
                "is_director": is_director,
                "is_officer": is_officer,
                "transaction_code": tx.transaction_coding.transaction_code.trim(),
                "shares": shares,
                "price": tx.transaction_amounts.transaction_price_per_share.parse_f64(false),
                "acquired_disposed": tx.transaction_amounts.transaction_acquired_disposed_code.as_str(),
                "shares_after": tx.post_transaction_amounts.shares_owned_following_transaction.parse_f64(false),
            }))
        })
        .collect()
}

fn strip_xslt_prefix(doc: &str) -> &str {
    // Submissions primaryDocument for Form 4 often has "xslF345X05/form4.xml".
    match doc.rsplit_once('/') {
        Some((_, filename)) if filename.to_ascii_lowercase().ends_with(".xml") => filename,
        _ => doc,
    }
}

async fn fetch_insider_trades(
    sources: &Sources,
    epoch: u64,
    symbol: &str,
    cutoff: NaiveDate,
    limit: usize,
) -> Result<Value> {
    let http = sec_http_client(sources)?;
    let cik = resolve_cik(&http, sources, epoch, symbol).await?;
    sync_submissions(&http, sources, epoch, cik, symbol).await?;
    let cutoff_s = cutoff.to_string();

    let _insider_guard = sources
        .warehouse
        .lock(&format!("sec/insiders/{symbol}"))
        .await;
    let now_ts = Utc::now().timestamp();
    // Find up to 10 most recent Form 4 filings not yet parsed into _sec_insiders
    // and not already marked processed (or cooling down after a transient error) in _sync.
    let pending: Vec<(String, String, String)> = sources.warehouse.with(|db| {
        let mut stmt = db.prepare(
            "SELECT s.accession, s.filed_date, s.primary_document
             FROM _sec_submissions s
             WHERE s.symbol=?1 AND s.form='4' AND s.filed_date<=?2
               AND NOT EXISTS(SELECT 1 FROM _sec_insiders i WHERE i.symbol=s.symbol AND i.accession=s.accession)
               AND NOT EXISTS(
                 SELECT 1 FROM _sync sy
                 WHERE sy.resource = ('sec/form4/' || s.symbol || '/' || s.accession)
                   AND sy.next_check > ?3
               )
             ORDER BY s.filed_date DESC, s.accession DESC
             LIMIT 10",
        )?;
        let rows = stmt.query_map(params![symbol, cutoff_s, now_ts], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        rows.collect()
    })?;

    if !pending.is_empty() {
        enum Form4Outcome {
            Parsed {
                accn: String,
                filed_date: String,
                txs: Vec<Value>,
                observed: String,
            },
            PermanentSkip {
                accn: String,
                observed: String,
            },
            RetryLater {
                accn: String,
                observed: String,
            },
            CooldownSkip,
        }

        let now_rfc3339 = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let futs = pending
            .into_iter()
            .map(|(accn, filed_date, primary_doc)| {
                let http = &http;
                let now_rfc3339 = now_rfc3339.clone();
                Box::pin(async move {
                    let raw_xml_name = strip_xslt_prefix(&primary_doc);
                    if !raw_xml_name.to_ascii_lowercase().ends_with(".xml") {
                        return Form4Outcome::PermanentSkip {
                            accn,
                            observed: now_rfc3339,
                        };
                    }
                    let clean_accn = accn.replace('-', "");
                    let url = format!(
                        "https://www.sec.gov/Archives/edgar/data/{cik}/{clean_accn}/{raw_xml_name}"
                    );
                    match sources
                        .download_text(
                            epoch,
                            "www.sec.gov",
                            http.get(url),
                            &Stamp::default(),
                            86400,
                            1_000_000,
                        )
                        .await
                    {
                        Ok((Some(xml), stamp)) => {
                            let txs = parse_form4_xml(&xml);
                            Form4Outcome::Parsed {
                                accn,
                                filed_date,
                                txs,
                                observed: stamp.observed,
                            }
                        }
                        Ok((None, stamp)) => Form4Outcome::PermanentSkip {
                            accn,
                            observed: stamp.observed,
                        },
                        Err(e)
                            if matches!(
                                e.as_str(),
                                "sec.rateLimited"
                                    | "sec.cooldown"
                                    | "sec.undeclared"
                                    | "sec.forbidden"
                            ) =>
                        {
                            Form4Outcome::CooldownSkip
                        }
                        Err(_) => Form4Outcome::RetryLater {
                            accn,
                            observed: now_rfc3339,
                        },
                    }
                }) as crate::warehouse::transport::BoxFuture<'_, Form4Outcome>
            })
            .collect();
        let outcomes = crate::warehouse::transport::join_all(futs).await;
        sources.access(epoch)?;
        let sym_owned = symbol.to_owned();
        let retry_until = Utc::now().timestamp() + FORM4_RETRY_TTL;
        sources
            .warehouse
            .with_blocking(move |db| {
                let tx = db.transaction()?;
                {
                    let mut stmt = tx.prepare(
                        "INSERT OR REPLACE INTO _sec_insiders(
                           symbol,accession,seq,filed_date,transaction_date,insider_name,insider_title,
                           is_director,is_officer,transaction_code,shares,price,acquired_disposed,shares_after,observed_at
                         ) VALUES(
                           :symbol,:accession,:seq,:filed_date,:transaction_date,:insider_name,:insider_title,
                           :is_director,:is_officer,:transaction_code,:shares,:price,:acquired_disposed,:shares_after,:observed_at
                         )",
                    )?;
                    for outcome in outcomes {
                        match outcome {
                            Form4Outcome::Parsed {
                                accn,
                                filed_date,
                                txs,
                                observed,
                            } => {
                                for (seq, item) in txs.iter().enumerate() {
                                    stmt.execute(named_params! {
                                        ":symbol": &sym_owned,
                                        ":accession": &accn,
                                        ":seq": seq as i64,
                                        ":filed_date": &filed_date,
                                        ":transaction_date": item["transaction_date"].as_str().unwrap_or(""),
                                        ":insider_name": item["insider_name"].as_str().unwrap_or(""),
                                        ":insider_title": item["insider_title"].as_str().unwrap_or(""),
                                        ":is_director": item["is_director"].as_bool().unwrap_or(false) as i64,
                                        ":is_officer": item["is_officer"].as_bool().unwrap_or(false) as i64,
                                        ":transaction_code": item["transaction_code"].as_str().unwrap_or(""),
                                        ":shares": item["shares"].as_f64().unwrap_or(0.0),
                                        ":price": item["price"].as_f64(),
                                        ":acquired_disposed": item["acquired_disposed"].as_str().unwrap_or(""),
                                        ":shares_after": item["shares_after"].as_f64(),
                                        ":observed_at": &observed,
                                    })?;
                                }
                                // Mark parsed Form 4 accessions permanently processed (Form 4s are
                                // immutable), so derivative-only filings never re-download.
                                let marker = Stamp {
                                    observed,
                                    next_check: i64::MAX / 2,
                                    ..Default::default()
                                };
                                marker.save(&tx, &format!("sec/form4/{sym_owned}/{accn}"))?;
                            }
                            Form4Outcome::PermanentSkip { accn, observed } => {
                                let marker = Stamp {
                                    observed,
                                    next_check: i64::MAX / 2,
                                    ..Default::default()
                                };
                                marker.save(&tx, &format!("sec/form4/{sym_owned}/{accn}"))?;
                            }
                            Form4Outcome::RetryLater { accn, observed } => {
                                let marker = Stamp {
                                    observed,
                                    next_check: retry_until,
                                    ..Default::default()
                                };
                                marker.save(&tx, &format!("sec/form4/{sym_owned}/{accn}"))?;
                            }
                            Form4Outcome::CooldownSkip => {}
                        }
                    }
                }
                tx.commit()
            })
            .await?;
    }

    sources.warehouse.with(|db| {
        let mut stmt = db.prepare(
            "SELECT symbol,accession,filed_date,transaction_date,insider_name,insider_title,
                    is_director,is_officer,transaction_code,shares,price,acquired_disposed,shares_after
             FROM _sec_insiders
             WHERE symbol=?1 AND filed_date<=?2
             ORDER BY filed_date DESC, transaction_date DESC, seq ASC
             LIMIT ?3",
        )?;
        let rows: Vec<Value> = stmt
            .query_map(params![symbol, cutoff_s, limit as i64], |r| {
                let shares: f64 = r.get("shares")?;
                let price: Option<f64> = r.get("price")?;
                let total_value = price.map(|p| ((shares * p) * 100.0).round() / 100.0);
                Ok(json!({
                    "symbol": r.get::<_, String>("symbol")?,
                    "accession": r.get::<_, String>("accession")?,
                    "filed_date": r.get::<_, String>("filed_date")?,
                    "transaction_date": r.get::<_, String>("transaction_date")?,
                    "insider_name": r.get::<_, String>("insider_name")?,
                    "insider_title": r.get::<_, String>("insider_title")?,
                    "is_director": r.get::<_, i64>("is_director")? != 0,
                    "is_officer": r.get::<_, i64>("is_officer")? != 0,
                    "transaction_code": r.get::<_, String>("transaction_code")?,
                    "shares": shares,
                    "price": price,
                    "total_value": total_value,
                    "acquired_disposed": r.get::<_, String>("acquired_disposed")?,
                    "shares_after": r.get::<_, Option<f64>>("shares_after")?,
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let as_of = rows
            .first()
            .and_then(|r| r["filed_date"].as_str())
            .unwrap_or("")
            .to_owned();
        Ok(json!({"asOf": as_of, "rows": rows}))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Caller;
    // Subset of Company Facts for the three accessions below. No test data in the app.
    const MU: u32 = 723125;
    const NVDA: u32 = 1045810;
    #[test]
    fn contact_is_runtime_only_and_process_overrides_connection_file() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("connection.env"),
            "TRADAY_API_KEY=unrelated\nTRADAY_SEC_USER_AGENT=contact@example.org\n",
        )
        .unwrap();
        let id = client_id(tmp.path(), None).unwrap();
        assert!(id.starts_with("traday-desktop/"));
        assert!(id.ends_with(" contact@example.org"));
        assert!(!id.contains("unrelated"));
        let custom = "PrivateResearch/1.2 contact@example.org";
        assert_eq!(client_id(tmp.path(), Some(custom.into())).unwrap(), custom);
        assert_eq!(
            client_id(tmp.path(), Some("bad\nheader".into())).unwrap_err(),
            "error.secClient"
        );
    }

    #[tokio::test]
    async fn sec_cooldown_serves_only_complete_authorized_cache_without_refreshing_it() {
        let sources = Sources::default();
        let facts = parse(&facts()["723125"], MU).unwrap();
        let observed = "2026-10-10T12:00:00Z";
        let stamp = Stamp {
            observed: observed.to_string(),
            ..Default::default()
        };
        sources
            .warehouse
            .with(|db| {
                db.execute(
                    "INSERT INTO _limits VALUES('data.sec.gov',0,?1,1,'2026-10-10',1)",
                    [Utc::now().timestamp_millis() + 600_000],
                )?;
                save(db, "sec/MU", "MU", &facts, &stamp)
            })
            .unwrap();
        let args = json!({"connection":"sec","symbols":["MU"],"quarters":"4"});
        let report = sources
            .run(Caller::Dashboard, "reports", args.clone(), "2026-10-09", 0)
            .await
            .unwrap();
        assert_eq!(report["rows"][3]["MU"], 86.76);
        assert_eq!(
            report["secCache"],
            json!({"observedAt":observed,"reason":"sec.cooldown"})
        );
        let sql = json!({"connection":"warehouse","sql":"SELECT count(*) AS n FROM sec_filings","symbols":["MU"]});
        let data = sources
            .run(Caller::Agent, "sqlite_query", sql, "2026-10-09", 0)
            .await
            .unwrap();
        assert_eq!(data["secCache"], report["secCache"]);
        assert_eq!(data["asOf"], observed);
        assert!(!sources.warehouse.stamp("sec/MU").unwrap().fresh());
        assert_eq!(
            sources
                .run(
                    Caller::Agent,
                    "reports",
                    json!({"connection":"sec","symbols":["MU","AAPL"],"quarters":"4"}),
                    "",
                    0
                )
                .await
                .unwrap_err(),
            "sec.cooldown"
        );
        sources
            .warehouse
            .with(|db| {
                db.execute("INSERT INTO _sec_issuers VALUES('MU',?1)", [NVDA])?;
                db.execute("INSERT INTO _filing_issuers VALUES('MU',?1)", [MU])
            })
            .unwrap();
        assert!(sources
            .run(Caller::Agent, "reports", args.clone(), "", 0)
            .await
            .unwrap_err()
            .contains("CIK mismatch"));
        sources.allow_market(false);
        assert!(sources
            .run(Caller::Agent, "reports", args, "", 1)
            .await
            .is_err());
        assert_eq!(
            sources
                .warehouse
                .requests
                .load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }

    #[test]
    fn accepts_other_issuers_and_rejects_ambiguous_tickers() {
        let parsed=parse_index(&json!({"0":{"ticker":"aapl","cik_str":320193},"1":{"ticker":"XYZ","cik_str":100},"2":{"ticker":"XYZ","cik_str":200}})).unwrap();
        assert_eq!(parsed.get("AAPL"), Some(&320193));
        assert!(!parsed.contains_key("XYZ"));
        assert!(symbols(vec!["AAPL".into(), "aapl".into()]).is_err());
        assert!(symbols(vec![]).is_err());
        assert_eq!(symbols(vec!["brk.b".into()]).unwrap(), vec!["BRK-B"]);
        let co = parse(&facts()["723125"], MU).unwrap();
        let data = compare(&[co], &["TEST".into()], date("2026-10-09").unwrap(), 4).unwrap();
        assert_eq!(data["rows"][3]["TEST"], 86.76);
        assert!(data["rows"][3].get("MU").is_none());
    }
    fn facts() -> Value {
        serde_json::from_str(include_str!("../tests/fixtures/sec-facts.json")).unwrap()
    }
    #[test]
    fn direct_and_derived_margins_follow_real_filing_dates() {
        let raw = facts();
        let companies = [
            parse(&raw["723125"], MU).unwrap(),
            parse(&raw["1045810"], NVDA).unwrap(),
        ];
        let before = compare(
            &companies,
            &example_symbols(),
            date("2026-10-08").unwrap(),
            2,
        )
        .unwrap();
        let after = compare(
            &companies,
            &example_symbols(),
            date("2026-10-09").unwrap(),
            2,
        )
        .unwrap();
        assert_eq!(before["rows"][1]["NVDA"], 74.98);
        assert_eq!(before["asOf"], "2026-08-26");
        assert!(before["rows"][1]["MU"].is_null());
        assert_eq!(after["rows"][1]["MU"], 86.76);
        assert_eq!(after["rows"][1]["MU_end"], "2026-09-03");
        assert_eq!(after["rows"][1]["NVDA_end"], "2026-07-26");
        assert_eq!(after["filings"][1]["accession"], "0000723125-26-000023");
        assert_eq!(
            after["filings"][1]["nineMonthAccession"],
            "0000723125-26-000015"
        );
        assert_eq!(after["filings"][1]["start"], "2026-05-29");
        assert_eq!(after["filings"][2]["grossProfit"], 72_142_000_000_i64);
        assert_eq!(after["filings"][2]["revenue"], 96_221_000_000_i64);
        assert!(compare(
            &companies,
            &example_symbols(),
            date("2026-06-24").unwrap(),
            4
        )
        .is_err());
    }
    #[test]
    fn no_invented_quarter_or_cross_company_pairing() {
        let raw = facts();
        assert!(parse(&raw["723125"], NVDA).is_err());
        let mut mu = parse(&raw["723125"], MU).unwrap();
        mu.filings.retain(|f| f.fp != "Q3");
        assert!(quarters(&mu, date("2026-10-09").unwrap()).is_empty());
    }
    #[tokio::test]
    async fn arbitrary_cached_ticker_resolves_and_reassignment_fails_closed() {
        let sources = Sources::default();
        let stamp = Stamp {
            observed: "2026-10-10T12:00:00Z".into(),
            next_check: Utc::now().timestamp() + 3600,
            ..Default::default()
        };
        // A fictional ticker for the fixture isolates the lookup from the demo pair.
        let company = parse(&facts()["723125"], MU).unwrap();
        sources
            .warehouse
            .with(|db| {
                db.execute("INSERT INTO _sec_issuers VALUES ('SAMPLE',?1)", [MU])?;
                stamp.save(db, INDEX)?;
                save(db, "sec/SAMPLE", "SAMPLE", &company, &stamp)
            })
            .unwrap();
        let args = json!({"connection":"sec","symbols":["sample"],"quarters":"4"});
        let report = sources
            .run(Caller::Agent, "reports", args.clone(), "2026-10-09", 0)
            .await
            .unwrap();
        assert_eq!(report["rows"][3]["SAMPLE"], 86.76);
        assert!(report["rows"][3].get("NVDA").is_none());
        sources
            .warehouse
            .with(|db| db.execute("UPDATE _sec_issuers SET cik=?1", [NVDA]))
            .unwrap();
        let error = sources
            .run(Caller::Dashboard, "reports", args, "2026-10-09", 0)
            .await
            .unwrap_err();
        assert!(error.contains("CIK mismatch"));
        assert_eq!(
            sources
                .warehouse
                .requests
                .load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }

    #[tokio::test]
    async fn persisted_facts_share_the_disclosure_cutoff_with_sql() {
        let sources = Sources::default();
        let raw = facts();
        let stamp = Stamp {
            observed: "2026-10-10T12:00:00Z".into(),
            next_check: Utc::now().timestamp() + 3600,
            ..Default::default()
        };
        sources
            .warehouse
            .with(|db| {
                db.execute(
                    "INSERT INTO _sec_issuers VALUES ('MU',?1),('NVDA',?2)",
                    params![MU, NVDA],
                )?;
                stamp.save(db, INDEX)
            })
            .unwrap();
        for (cik, ticker) in [(MU, "MU"), (NVDA, "NVDA")] {
            let company = parse(&raw[cik.to_string()], cik).unwrap();
            sources
                .warehouse
                .with(|db| save(db, &format!("sec/{ticker}"), ticker, &company, &stamp))
                .unwrap();
        }
        let reports = sources
            .run(
                Caller::Dashboard,
                "reports",
                json!({"connection":"sec","quarters":"4"}),
                "2026-10-09",
                0,
            )
            .await
            .unwrap();
        assert!(reports["filings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["observedAt"] == stamp.observed));
        for (cutoff, expected) in [("2026-10-08", 0), ("2026-10-09", 1)] {
            let sql = json!({"connection":"warehouse","sql":"SELECT accession FROM sec_filings WHERE accession=?","params":["0000723125-26-000023"]});
            let result = sources
                .run(Caller::Agent, "sqlite_query", sql, cutoff, 0)
                .await
                .unwrap();
            assert_eq!(result["rows"].as_array().unwrap().len(), expected);
        }
        assert_eq!(
            sources
                .warehouse
                .requests
                .load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }

    #[test]
    fn parses_submissions_extracts_company_facts_and_parses_form4_xml() {
        let manifest = json!({
            "filings": {
                "recent": {
                    "accessionNumber": ["0001045810-26-000010", "0001045810-26-000011"],
                    "form": ["10-Q", "4"],
                    "filingDate": ["2026-08-26", "2026-08-28"],
                    "reportDate": ["2026-07-26", "2026-08-26"],
                    "primaryDocument": ["nvda-20260726.htm", "xslF345X05/form4.xml"],
                    "items": [[], []],
                    "primaryDocDescription": ["10-Q", "FORM 4"]
                }
            }
        });
        let rows = parse_submissions_json("NVDA", NVDA, &manifest, "2026-08-29T00:00:00Z").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["form"], "10-Q");
        assert!(rows[0]["doc_url"]
            .as_str()
            .unwrap()
            .ends_with("/1045810/000104581026000010/nvda-20260726.htm"));
        assert_eq!(strip_xslt_prefix("xslF345X05/form4.xml"), "form4.xml");
        assert_eq!(strip_xslt_prefix("form4.xml"), "form4.xml");

        // Extract facts from fixture with cutoff filtering and custom concept
        let raw = facts();
        let extracted = extract_company_facts(
            &raw["1045810"],
            FactGroup::Income,
            &[],
            4,
            date("2026-10-10").unwrap(),
        );
        assert!(extracted.iter().any(|r| r["field"] == "revenue"));
        assert!(extracted.iter().any(|r| r["field"] == "gross_profit"));
        assert!(extracted
            .iter()
            .all(|r| r["filed"].as_str().unwrap() <= "2026-10-10"));
        let custom = extract_company_facts(
            &raw["1045810"],
            FactGroup::All,
            &["GrossProfit".into()],
            2,
            date("2026-10-10").unwrap(),
        );
        assert!(!custom.is_empty());
        assert!(custom.iter().all(|r| r["tag"] == "GrossProfit"));

        // Parse Form 4 XML
        let xml = r#"<ownershipDocument>
            <reportingOwner>
                <reportingOwnerId><rptOwnerName>Huang Jen Hsun</rptOwnerName></reportingOwnerId>
                <reportingOwnerRelationship>
                    <isDirector>1</isDirector>
                    <isOfficer>1</isOfficer>
                    <officerTitle>President and CEO</officerTitle>
                </reportingOwnerRelationship>
            </reportingOwner>
            <nonDerivativeTable>
                <nonDerivativeTransaction>
                    <transactionDate><value>2026-08-25</value></transactionDate>
                    <transactionCoding><transactionCode>S</transactionCode></transactionCoding>
                    <transactionAmounts>
                        <transactionShares><value>120000</value></transactionShares>
                        <transactionPricePerShare><value>130.25</value></transactionPricePerShare>
                        <transactionAcquiredDisposedCode><value>D</value></transactionAcquiredDisposedCode>
                    </transactionAmounts>
                    <postTransactionAmounts>
                        <sharesOwnedFollowingTransaction><value>75000000</value></sharesOwnedFollowingTransaction>
                    </postTransactionAmounts>
                </nonDerivativeTransaction>
            </nonDerivativeTable>
        </ownershipDocument>"#;
        let txs = parse_form4_xml(xml);
        assert_eq!(txs.len(), 1);
        assert_eq!(txs[0]["insider_name"], "Huang Jen Hsun");
        assert_eq!(txs[0]["insider_title"], "President and CEO");
        assert_eq!(txs[0]["is_director"], true);
        assert_eq!(txs[0]["is_officer"], true);
        assert_eq!(txs[0]["transaction_code"], "S");
        assert_eq!(txs[0]["shares"], 120000.0);
        assert_eq!(txs[0]["price"], 130.25);
        assert_eq!(txs[0]["acquired_disposed"], "D");
        assert_eq!(txs[0]["shares_after"], 75000000.0);
    }
    #[tokio::test]
    #[ignore = "SEC Company Facts, public financial statements"]
    async fn filings_live() {
        let s = Sources::default();
        let args = json!({"connection":"sec","quarters":"8"});
        let (agent, board) = tokio::join!(
            s.run(Caller::Agent, "reports", args.clone(), "", 0),
            s.run(Caller::Dashboard, "reports", args.clone(), "", 0)
        );
        let r = agent.unwrap();
        assert_eq!(r, board.unwrap());
        assert_eq!(r["rows"].as_array().unwrap().len(), 8);
        assert_eq!(r["provider"], "SEC EDGAR");
        eprintln!(
            "SEC through {}, {} filings, {}",
            r["asOf"],
            r["filings"].as_array().unwrap().len(),
            r["periodEnds"]
        );
        eprintln!("{}", r["rows"]);
        let historical = s
            .run(
                Caller::Dashboard,
                "reports",
                json!({"connection":"sec","quarters":"4"}),
                "2026-10-10",
                0,
            )
            .await
            .unwrap();
        let filings = historical["filings"].as_array().unwrap();
        assert!(filings
            .iter()
            .all(|v| v["filed"].as_str().unwrap() <= "2026-10-10"));
        assert!(filings.iter().any(|v| v["symbol"] == "MU"
            && v["end"] == "2026-09-03"
            && v["grossMarginPct"] == 86.76
            && v["method"] == "annual_minus_nine_months"));
        assert!(filings.iter().any(|v| v["symbol"] == "NVDA"
            && v["end"] == "2026-07-26"
            && v["grossProfit"] == 72_142_000_000_i64
            && v["revenue"] == 96_221_000_000_i64
            && v["grossMarginPct"] == 74.98
            && v["method"] == "reported"));
        assert!(s
            .run(Caller::Dashboard, "reports", args, "1970-01-01", 0)
            .await
            .is_err());
        s.allow_market(false);
        assert!(s
            .run(
                Caller::Agent,
                "reports",
                json!({"connection":"sec","quarters":"8"}),
                "",
                1
            )
            .await
            .is_err());
    }

    #[tokio::test]
    async fn insider_trades_skips_processed_form4_and_reports_reuses_fresh_submissions() {
        let sources = Sources::default();
        let fresh_stamp = Stamp {
            observed: "2026-10-10T12:00:00Z".into(),
            next_check: Utc::now().timestamp() + FILINGS_TTL,
            ..Default::default()
        };
        let stale_stamp = Stamp {
            observed: "2026-10-09T12:00:00Z".into(),
            next_check: 0,
            ..Default::default()
        };
        let company = parse(&facts()["723125"], MU).unwrap();
        let latest_accn = company.filings.last().unwrap().accession.clone();
        sources
            .warehouse
            .with(|db| {
                db.execute("INSERT INTO _sec_issuers VALUES ('MU',?1)", [MU])?;
                fresh_stamp.save(db, INDEX)?;
                // Stale reports stamp + fresh submissions cache containing the latest 10-K/10-Q.
                save(db, "sec/MU", "MU", &company, &stale_stamp)?;
                fresh_stamp.save(db, "sec/submissions/MU")?;
                db.execute(
                    "INSERT INTO _sec_submissions(symbol,accession,form,filed_date,report_date,primary_document,items,description,doc_url,observed_at)
                     VALUES('MU',?1,'10-K','2026-10-09','2026-09-03','mu.htm','','10-K','https://www.sec.gov/','2026-10-10T12:00:00Z')",
                    [&latest_accn],
                )?;
                // One Form 4 already marked processed (derivative-only, 0 rows in _sec_insiders)
                // and one non-XML Form 4 that should be marked permanently skipped without HTTP.
                db.execute(
                    "INSERT INTO _sec_submissions(symbol,accession,form,filed_date,report_date,primary_document,items,description,doc_url,observed_at)
                     VALUES('MU','0000723125-26-000901','4','2026-10-08','2026-10-07','form4.xml','','4','https://www.sec.gov/','2026-10-10T12:00:00Z'),
                           ('MU','0000723125-26-000902','4','2026-10-07','2026-10-06','form4.htm','','4','https://www.sec.gov/','2026-10-10T12:00:00Z')",
                    [],
                )?;
                Stamp {
                    observed: "2026-10-10T12:00:00Z".into(),
                    next_check: i64::MAX / 2,
                    ..Default::default()
                }
                .save(db, "sec/form4/MU/0000723125-26-000901")
            })
            .unwrap();

        // Reports reuses fresh _sec_submissions without hitting network and refreshes sec/MU stamp.
        let report = sources
            .run(
                Caller::Dashboard,
                "reports",
                json!({"connection":"sec","symbols":["MU"],"quarters":"4"}),
                "2026-10-09",
                0,
            )
            .await
            .unwrap();
        assert_eq!(report["rows"][3]["MU"], 86.76);
        assert!(sources.warehouse.stamp("sec/MU").unwrap().fresh());

        // Insider trades skips already-processed derivative-only Form 4 and marks non-XML skipped.
        let insiders = sources
            .run(
                Caller::Dashboard,
                "sec_insider_trades",
                json!({"connection":"sec","symbol":"MU","limit":10}),
                "2026-10-09",
                0,
            )
            .await
            .unwrap();
        assert_eq!(insiders["rows"], json!([]));
        assert!(sources
            .warehouse
            .stamp("sec/form4/MU/0000723125-26-000902")
            .unwrap()
            .fresh());
        assert_eq!(
            sources
                .warehouse
                .requests
                .load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }

    #[tokio::test]
    async fn submissions_parser_and_filter_apply_before_truncation() {
        // Build a manifest with 240 newer Form 4 entries followed by an older 10-K and 10-K/A.
        let mut accns = Vec::with_capacity(242);
        let mut forms = Vec::with_capacity(242);
        let mut filed = Vec::with_capacity(242);
        let mut report = Vec::with_capacity(242);
        let mut docs = Vec::with_capacity(242);
        for i in 0..240 {
            accns.push(json!(format!("0001045810-26-{:06}", 9000 - i)));
            forms.push(json!("4"));
            filed.push(json!("2026-09-01"));
            report.push(json!("2026-08-30"));
            docs.push(json!("form4.xml"));
        }
        accns.push(json!("0001045810-26-000100"));
        forms.push(json!("10-K/A"));
        filed.push(json!("2026-04-01"));
        report.push(json!("2026-01-25"));
        docs.push(json!("nvda-10ka.htm"));

        accns.push(json!("0001045810-26-000050"));
        forms.push(json!("10-K"));
        filed.push(json!("2026-02-26"));
        report.push(json!("2026-01-25"));
        docs.push(json!("nvda-10k.htm"));

        let manifest = json!({
            "filings": {
                "recent": {
                    "accessionNumber": accns,
                    "form": forms,
                    "filingDate": filed,
                    "reportDate": report,
                    "primaryDocument": docs,
                }
            }
        });

        let parsed =
            parse_submissions_json("NVDA", 1_045_810, &manifest, "2026-09-02T00:00:00Z").unwrap();
        assert_eq!(parsed.len(), 242);

        let sources = Sources::default();
        let fresh = Stamp {
            observed: "2026-09-02T00:00:00Z".into(),
            next_check: i64::MAX / 2,
            ..Default::default()
        };
        sources
            .warehouse
            .with(|db| {
                db.execute("INSERT INTO _sec_issuers VALUES('NVDA', 1045810)", [])?;
                fresh.save(db, INDEX)?;
                fresh.save(db, "sec/submissions/NVDA")?;
                let mut stmt = db.prepare(
                    "INSERT INTO _sec_submissions(symbol,accession,form,filed_date,report_date,primary_document,items,description,doc_url,observed_at)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                )?;
                for r in &parsed {
                    stmt.execute(params![
                        r["symbol"].as_str().unwrap(),
                        r["accession"].as_str().unwrap(),
                        r["form"].as_str().unwrap(),
                        r["filed_date"].as_str().unwrap(),
                        r["report_date"].as_str().unwrap(),
                        r["primary_document"].as_str().unwrap(),
                        r["items"].as_str().unwrap(),
                        r["description"].as_str().unwrap(),
                        r["doc_url"].as_str().unwrap(),
                        r["observed_at"].as_str().unwrap(),
                    ])?;
                }
                Ok(())
            })
            .unwrap();

        // Querying for 10-K with a cutoff after the 240 Form 4s must still return both 10-K/A and 10-K.
        let all_10k = sources
            .run(
                Caller::Agent,
                "sec_filings_list",
                json!({"connection": "sec", "symbol": "NVDA", "forms": ["10-K"], "limit": 10}),
                "2026-09-02",
                0,
            )
            .await
            .unwrap();
        let rows = all_10k["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["form"], "10-K/A");
        assert_eq!(rows[1]["form"], "10-K");

        // Historical cutoff between 10-K and 10-K/A returns only the original 10-K.
        let historical = sources
            .run(
                Caller::Agent,
                "sec_filings_list",
                json!({"connection": "sec", "symbol": "NVDA", "forms": ["10-K"], "limit": 10}),
                "2026-03-15",
                0,
            )
            .await
            .unwrap();
        let hist_rows = historical["rows"].as_array().unwrap();
        assert_eq!(hist_rows.len(), 1);
        assert_eq!(hist_rows[0]["form"], "10-K");
        assert_eq!(hist_rows[0]["filed_date"], "2026-02-26");
    }
}
