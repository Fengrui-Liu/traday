//! Reported, USD-denominated GAAP facts for the requested US issuers.
//! Keep each filing's own period, accession and date. A comparative column in
//! a newer filing does not belong to that filing's fiscal year.
use crate::warehouse::Stamp;
use crate::{
    model::Result,
    sources::Sources,
    tools::{ConnectionSource, SourceTool, SHARED},
};
use chrono::{Datelike, NaiveDate, Utc};
use rusqlite::params;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Duration};

fn example_symbols() -> Vec<String> {
    vec!["MU".into(), "NVDA".into()]
}
fn symbols(input: Vec<String>) -> Result<Vec<String>> {
    let list = input
        .into_iter()
        .map(|s| Sources::validated_symbol(s.trim().replace('.', "-")))
        .collect::<Result<Vec<_>>>()?;
    if !(1..=6).contains(&list.len())
        || list.iter().collect::<std::collections::BTreeSet<_>>().len() != list.len()
    {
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

pub fn source() -> ConnectionSource {
    ConnectionSource {
        id:"sec".into(), kind:"edgar", name:"SEC EDGAR".into(), external:true,
        summary:"SEC EDGAR · 10-Q / 10-K · USD",
        probe:json!({"name":"reports","arguments":{"quarters":"4"}}),
        tools:vec![SourceTool::new("reports",
            "查询 1 到 6 家美股发行人的 SEC 季报，symbols 为指定代码数组，省略时仅示例 MU、NVDA。比较最近四季或八季，返回以大写代码为列名的单季毛利率（百分比）及代码_end 列。quarter 是财季结束日所在的自然季度，各公司财季截止日不同。缺报为 null。filings 保留营收、毛利额（美元）、财季起止、申报编号、申报日期和计算依据。财报披露截止日由宿主提供，默认最新。", SHARED,
            json!({"asOf":"披露日","rows":[{"quarter":"自然季度","MU":"number | null","NVDA":"number | null","MU_end":"date | null","NVDA_end":"date | null"}],"filings":"申报明细数组"}),
            |ctx, params: Reports| Box::pin(async move {
                let cutoff = if ctx.date.is_empty() {Utc::now().date_naive()} else {
                    date(ctx.date).filter(|d| *d <= Utc::now().date_naive()).ok_or("请选择有效的财报披露截止日")?
                };
                let tickers=symbols(params.symbols)?;
                let reports = fetch(ctx.sources,ctx.epoch,&tickers).await?;
                let mut result = compare(&reports.companies,&tickers,cutoff,params.quarters as usize)?;
                if let Some(cache) = reports.cache {
                    result["secCache"] = cache;
                }
                Ok(result)
            }))
        ]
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
            86400,
            8 * 1024 * 1024,
        )
        .await?;
    let index = json.as_ref().map(parse_index).transpose()?;
    s.access(epoch)?;
    w.with(|db| {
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
    let id = client_id(
        &sources.connection_dir,
        std::env::var("TRADAY_SEC_USER_AGENT").ok(),
    )?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(22))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(id)
        .build()
        .map_err(|_| "error.secClient")?;
    sync_index(&http, sources, epoch).await?;
    let mut companies = Vec::new();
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
        companies.push(get(&http, sources, epoch, cik, symbol).await?);
    }
    sources.access(epoch)?;
    Ok(companies)
}

fn read(db: &rusqlite::Connection, symbol: &str) -> rusqlite::Result<Company> {
    let mut q=db.prepare("SELECT accession,filed,period_end,fy,fp,period_start,revenue,gross_profit,revenue_tag,cumulative_start,cumulative_revenue,cumulative_gross_profit,cumulative_tag,observed_at FROM _filings WHERE symbol=?1 ORDER BY filed,period_end,accession")?;
    let rows = q.query_map([symbol], |r| {
        let amount = |i: usize| -> rusqlite::Result<Option<Amounts>> {
            let Some(start) = r.get(i)? else {
                return Ok(None);
            };
            Ok(Some(Amounts {
                start,
                revenue: r.get(i + 1)?,
                profit: r.get(i + 2)?,
                tag: r.get(i + 3)?,
            }))
        };
        Ok(Filing {
            accession: r.get(0)?,
            filed: r.get(1)?,
            end: r.get(2)?,
            fy: r.get(3)?,
            fp: r.get(4)?,
            direct: amount(5)?,
            cumulative: amount(9)?,
            observed: r.get(13)?,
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
        let mut stmt=tx.prepare("INSERT INTO _filings VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
            ON CONFLICT(symbol,accession) DO UPDATE SET
            (filed,period_end,fy,fp,period_start,revenue,gross_profit,revenue_tag,cumulative_start,cumulative_revenue,cumulative_gross_profit,cumulative_tag,observed_at)=(?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
            WHERE (filed,period_end,fy,fp,period_start,revenue,gross_profit,revenue_tag,cumulative_start,cumulative_revenue,cumulative_gross_profit,cumulative_tag)
            IS NOT (?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)")?;
        for f in &company.filings {
            let d = f.direct.as_ref();
            let t = f.cumulative.as_ref();
            stmt.execute(params![
                symbol,
                f.accession,
                f.filed,
                f.end,
                f.fy,
                f.fp,
                d.map(|a| a.start),
                d.map(|a| a.revenue),
                d.map(|a| a.profit),
                d.map(|a| &a.tag),
                t.map(|a| a.start),
                t.map(|a| a.revenue),
                t.map(|a| a.profit),
                t.map(|a| &a.tag),
                stamp.observed
            ])?;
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
        // The submissions index is much smaller than companyfacts. Avoid the
        // full snapshot when the latest report has already been imported.
        let req = http.get(format!("https://{HOST}/submissions/CIK{cik:010}.json"));
        let (manifest, _) = s
            .download(epoch, HOST, req, &Stamp::default(), 3600, 4_000_000)
            .await?;
        let manifest = manifest.ok_or("error.secCatalog")?;
        let recent = &manifest["filings"]["recent"];
        let newest = recent["form"]
            .as_array()
            .and_then(|forms| {
                forms
                    .iter()
                    .position(|x| matches!(x.as_str(), Some("10-K" | "10-Q" | "10-K/A" | "10-Q/A")))
            })
            .and_then(|i| recent["accessionNumber"][i].as_str());
        if newest.is_some_and(|id| existing.filings.iter().any(|f| f.accession == id)) {
            stamp.next_check = Utc::now().timestamp() + 3600;
            w.with(|db| stamp.save(db, &key))?;
            return Ok(existing);
        }
    }
    let req = http.get(format!(
        "https://{HOST}/api/xbrl/companyfacts/CIK{cik:010}.json"
    ));
    let (body, updated) = s
        .download(epoch, HOST, req, &stamp, 3600, 24 * 1024 * 1024)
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
    w.with(|db| {
        save(db, &key, symbol, &company, &updated)?;
        read(db, symbol)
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
}
