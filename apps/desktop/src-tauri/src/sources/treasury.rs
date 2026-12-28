//! US Treasury Fiscal Data official public-domain REST JSON source.
use super::*;
use rusqlite::params;

const HOST: &str = "api.fiscaldata.treasury.gov";
const CACHE_TTL: i64 = 43_200; // 12 hours
const PAGE_SIZE: usize = 500;
const MAX_INCREMENTAL_PAGES: usize = 20;

#[derive(Deserialize, JsonSchema, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum TreasuryDataset {
    #[default]
    AvgInterestRates,
    TgaCashBalance,
}

impl TreasuryDataset {
    fn key(self) -> &'static str {
        match self {
            Self::AvgInterestRates => "avg_interest_rates",
            Self::TgaCashBalance => "tga_cash_balance",
        }
    }
    fn base_url(self) -> &'static str {
        match self {
            Self::AvgInterestRates => {
                "https://api.fiscaldata.treasury.gov/services/api/fiscal_service/v2/accounting/od/avg_interest_rates"
            }
            Self::TgaCashBalance => {
                "https://api.fiscaldata.treasury.gov/services/api/fiscal_service/v1/accounting/dts/operating_cash_balance"
            }
        }
    }
    fn page_url(self, last_local: Option<chrono::NaiveDate>, page: usize) -> String {
        let base = self.base_url();
        let page = page.max(1);
        match last_local {
            // Page incremental updates ascending from the boundary date (inclusive) so
            // multi-page gaps and partial boundary dates are filled contiguously before
            // the local MAX(record_date) watermark can advance.
            Some(date) => format!(
                "{base}?sort=record_date&filter=record_date:gte:{date}&page[size]={PAGE_SIZE}&page[number]={page}"
            ),
            None => format!("{base}?sort=-record_date&page[size]={PAGE_SIZE}&page[number]={page}"),
        }
    }
}

pub(crate) fn has_more_pages(payload: &Value, current_page: usize) -> bool {
    if payload["data"].as_array().is_some_and(Vec::is_empty) {
        return false;
    }
    if let Some(total_pages) = payload["meta"]["total-pages"].as_u64() {
        return (current_page as u64) < total_pages;
    }
    payload["links"]["next"]
        .as_str()
        .is_some_and(|next| !next.trim().is_empty())
}

fn default_limit() -> usize {
    60
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TreasuryArgs {
    #[serde(default)]
    dataset: TreasuryDataset,
    #[serde(default = "default_limit")]
    #[schemars(range(min = 1, max = 250))]
    limit: usize,
}

pub fn source() -> ConnectionSource {
    ConnectionSource {
        id: "treasury".into(),
        name: "US Treasury".into(),
        kind: "treasury",
        external: true,
        summary: "美国财政部公开数据 · 国债平均利率与 TGA 账户余额",
        probe: json!({"name": "treasury_data", "arguments": {"dataset": "avg_interest_rates", "limit": 10}}),
        tools: vec![SourceTool::new(
            "treasury_data",
            "查询美国财政部官方公开数据：avg_interest_rates（各期限国债平均利率，%）或 tga_cash_balance（财政部一般账户 TGA 现金余额，百万美元）。按记录日期倒序返回。",
            SHARED,
            json!({
                "asOf": "date",
                "rows": [{"dataset": "string", "record_date": "date", "label": "string", "value": "number", "unit": "string"}]
            }),
            |ctx, args: TreasuryArgs| {
                Box::pin(async move {
                    if !(1..=250).contains(&args.limit) {
                        return Err("limit 应为 1 至 250".into());
                    }
                    sync_dataset(ctx.sources, args.dataset, ctx.epoch).await?;
                    let cutoff = if ctx.date.is_empty() {
                        Utc::now().date_naive().to_string()
                    } else {
                        chrono::NaiveDate::parse_from_str(ctx.date, "%Y-%m-%d")
                            .map_err(|_| "请选择有效的截止日期")?
                            .to_string()
                    };
                    read_rows(&ctx.sources.warehouse, args.dataset.key(), &cutoff, args.limit)
                })
            },
        )],
    }
}

pub(crate) fn parse_treasury_rows(
    dataset: &str,
    payload: &Value,
    allow_empty: bool,
) -> Result<Vec<(String, String, f64, String)>> {
    let arr = payload["data"]
        .as_array()
        .ok_or("US Treasury 接口缺少 data 数组")?;
    let mut rows = Vec::new();
    for item in arr {
        let Some(date) = item["record_date"].as_str() else {
            continue;
        };
        if chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
            continue;
        }
        match dataset {
            "avg_interest_rates" => {
                let Some(label) = item["security_desc"].as_str() else {
                    continue;
                };
                let Some(val) = item["avg_interest_rate_amt"]
                    .as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                else {
                    continue;
                };
                rows.push((date.to_owned(), label.trim().to_owned(), val, "%".into()));
            }
            "tga_cash_balance" => {
                let Some(label) = item["account_type"].as_str() else {
                    continue;
                };
                let raw = item["close_today_bal"]
                    .as_str()
                    .filter(|s| !s.is_empty() && *s != "null")
                    .or_else(|| {
                        item["open_today_bal"]
                            .as_str()
                            .filter(|s| !s.is_empty() && *s != "null")
                    });
                let Some(val) = raw
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                else {
                    continue;
                };
                rows.push((
                    date.to_owned(),
                    label.trim().to_owned(),
                    val,
                    "millions USD".into(),
                ));
            }
            _ => {}
        }
    }
    if rows.is_empty() && !allow_empty {
        return Err(format!("US Treasury ({dataset}) 未返回有效记录"));
    }
    Ok(rows)
}

fn upsert_treasury_rows(
    tx: &rusqlite::Transaction<'_>,
    dataset_key: &str,
    rows: &[(String, String, f64, String)],
    observed: &str,
) -> rusqlite::Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut stmt = tx.prepare(
        "INSERT INTO treasury_data(dataset,record_date,label,value,unit,observed_at)
         VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(dataset,record_date,label) DO UPDATE SET
           value=excluded.value, unit=excluded.unit, observed_at=excluded.observed_at
         WHERE value!=excluded.value OR unit!=excluded.unit",
    )?;
    for (record_date, label, value, unit) in rows {
        stmt.execute(params![
            dataset_key,
            record_date,
            label,
            value,
            unit,
            observed
        ])?;
    }
    Ok(())
}

async fn sync_dataset_with<F, Fut>(
    w: &Arc<crate::warehouse::Warehouse>,
    dataset: TreasuryDataset,
    max_incremental_pages: usize,
    mut fetch_page: F,
) -> Result<()>
where
    F: FnMut(String, crate::warehouse::Stamp) -> Fut,
    Fut: std::future::Future<Output = Result<(Option<Value>, crate::warehouse::Stamp)>>,
{
    let key = format!("treasury/{}", dataset.key());
    let _guard = w.lock(&key).await;
    let stamp = w.stamp(&key)?;
    if stamp.fresh() {
        return Ok(());
    }
    let today = Utc::now().date_naive();
    let last_local: Option<chrono::NaiveDate> = w.with(|c| {
        c.query_row(
            "SELECT MAX(record_date) FROM treasury_data WHERE dataset=?1",
            [dataset.key()],
            |r| r.get(0),
        )
    })?;
    // Already have today's record locally: skip HTTP and advance next_check.
    if last_local.is_some_and(|d| d >= today) {
        return w.renew_stamp(&key, &stamp, CACHE_TTL);
    }

    let dataset_key = dataset.key().to_owned();
    if last_local.is_none() {
        let url = dataset.page_url(None, 1);
        let (data, updated) = fetch_page(url, stamp.clone()).await?;
        let parsed = match data {
            Some(payload) => Some(parse_treasury_rows(dataset.key(), &payload, false)?),
            None => None,
        };
        return w
            .commit_sync(&key, &updated, parsed, move |tx, rows, observed| {
                upsert_treasury_rows(tx, &dataset_key, &rows, observed)
            })
            .await;
    }

    let page_cap = max_incremental_pages.max(1);
    let mut all_rows = Vec::new();
    let mut last_updated: Option<crate::warehouse::Stamp> = None;
    let mut complete = false;
    for page in 1..=page_cap {
        let url = dataset.page_url(last_local, page);
        let (data, updated) = fetch_page(url, crate::warehouse::Stamp::default()).await?;
        last_updated = Some(updated);
        match data {
            Some(payload) => {
                let mut rows = parse_treasury_rows(dataset.key(), &payload, true)?;
                all_rows.append(&mut rows);
                if !has_more_pages(&payload, page) {
                    complete = true;
                    break;
                }
            }
            None => {
                complete = true;
                break;
            }
        }
    }

    let mut commit_stamp = last_updated.expect("page_cap >= 1");
    if !complete {
        // Persist the contiguous ascending prefix without marking the sync stamp fresh
        // so the next query immediately resumes from the updated MAX(record_date).
        commit_stamp.next_check = 0;
        commit_stamp.etag = None;
        commit_stamp.modified = None;
    }
    w.commit_sync(
        &key,
        &commit_stamp,
        Some(all_rows),
        move |tx, rows, observed| upsert_treasury_rows(tx, &dataset_key, &rows, observed),
    )
    .await
}

async fn sync_dataset(sources: &Sources, dataset: TreasuryDataset, epoch: u64) -> Result<()> {
    sync_dataset_with(
        &sources.warehouse,
        dataset,
        MAX_INCREMENTAL_PAGES,
        |url, cond_stamp| async move {
            let (data, updated) = sources
                .download(
                    epoch,
                    HOST,
                    sources.http_app.get(url),
                    &cond_stamp,
                    CACHE_TTL,
                    4_000_000,
                )
                .await
                .map_err(|e| format!("US Treasury · {e}"))?;
            if data.is_some() {
                sources.access(epoch)?;
            }
            Ok((data, updated))
        },
    )
    .await
}

fn read_rows(
    w: &crate::warehouse::Warehouse,
    dataset: &str,
    cutoff: &str,
    limit: usize,
) -> Result<Value> {
    w.with(|c| {
        let mut stmt = c.prepare(
            "SELECT dataset, record_date, label, value, unit
             FROM treasury_data
             WHERE dataset=?1 AND record_date<=?2
             ORDER BY record_date DESC, label ASC
             LIMIT ?3",
        )?;
        let rows: Vec<Value> = stmt
            .query_map(params![dataset, cutoff, limit as i64], |r| {
                Ok(json!({
                    "dataset": r.get::<_, String>(0)?,
                    "record_date": r.get::<_, String>(1)?,
                    "label": r.get::<_, String>(2)?,
                    "value": r.get::<_, f64>(3)?,
                    "unit": r.get::<_, String>(4)?,
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let as_of = rows
            .first()
            .and_then(|r| r["record_date"].as_str())
            .unwrap_or("")
            .to_owned();
        Ok(json!({"asOf": as_of, "rows": rows}))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_interest_rates_and_tga_cash_balance() {
        let rates = json!({
            "data": [
                {"record_date": "2026-09-30", "security_desc": "Treasury Notes", "avg_interest_rate_amt": "3.421"},
                {"record_date": "2026-09-30", "security_desc": "Treasury Bills", "avg_interest_rate_amt": "4.812"}
            ]
        });
        let parsed = parse_treasury_rows("avg_interest_rates", &rates, false).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].2, 3.421);

        let tga = json!({
            "data": [
                {"record_date": "2026-09-30", "account_type": "Treasury General Account (TGA) Closing Balance", "close_today_bal": "785120", "open_today_bal": "null"}
            ]
        });
        let parsed_tga = parse_treasury_rows("tga_cash_balance", &tga, false).unwrap();
        assert_eq!(parsed_tga.len(), 1);
        assert_eq!(parsed_tga[0].2, 785_120.0);
        assert_eq!(parsed_tga[0].3, "millions USD");

        // Initial sync pages descending; incremental sync pages ascending with inclusive gte boundary.
        let d = chrono::NaiveDate::from_ymd_opt(2025, 9, 30).unwrap();
        assert!(TreasuryDataset::TgaCashBalance
            .page_url(None, 1)
            .ends_with("?sort=-record_date&page[size]=500&page[number]=1"));
        assert!(TreasuryDataset::TgaCashBalance
            .page_url(Some(d), 2)
            .ends_with(
                "?sort=record_date&filter=record_date:gte:2025-09-30&page[size]=500&page[number]=2"
            ));
        assert!(parse_treasury_rows("tga_cash_balance", &json!({"data": []}), false).is_err());
        assert!(
            parse_treasury_rows("tga_cash_balance", &json!({"data": []}), true)
                .unwrap()
                .is_empty()
        );
        assert!(has_more_pages(
            &json!({"data": [{"record_date": "2025-09-30"}], "meta": {"total-pages": 3}}),
            2
        ));
        assert!(!has_more_pages(
            &json!({"data": [{"record_date": "2025-09-30"}], "meta": {"total-pages": 3}}),
            3
        ));
        assert!(!has_more_pages(
            &json!({"data": [], "meta": {"total-pages": 3}}),
            1
        ));
    }

    #[tokio::test]
    async fn incremental_sync_pages_ascending_and_preserves_boundary_and_gap_rows() {
        let w = Arc::new(crate::warehouse::Warehouse::temporary());
        // Seed one partial label on the boundary date 2025-01-01.
        w.with(|c| {
            c.execute(
                "INSERT INTO treasury_data(dataset,record_date,label,value,unit,observed_at)
                 VALUES('tga_cash_balance','2025-01-01','TGA Opening',500000.0,'millions USD','2025-01-01T00:00:00Z')",
                [],
            )?;
            Ok(())
        })
        .unwrap();

        let requested = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let req_log = requested.clone();
        let make_stamp = || crate::warehouse::Stamp {
            observed: "2025-01-10T00:00:00Z".into(),
            next_check: Utc::now().timestamp() + CACHE_TTL,
            etag: None,
            modified: None,
        };

        // First sync hits a 2-page safety cap on a 3-page delta: persists pages 1-2 without
        // marking _sync fresh so the next sync resumes from the new watermark with zero gaps.
        sync_dataset_with(&w, TreasuryDataset::TgaCashBalance, 2, |url, _| {
            let req_log = req_log.clone();
            let stamp = make_stamp();
            async move {
                req_log.lock().unwrap().push(url.clone());
                let payload = if url.ends_with("page[number]=1") {
                    json!({
                        "data": [
                            {"record_date": "2025-01-01", "account_type": "TGA Closing", "close_today_bal": "505000"},
                            {"record_date": "2025-01-02", "account_type": "TGA Closing", "close_today_bal": "510000"}
                        ],
                        "meta": {"total-pages": 3}
                    })
                } else {
                    json!({
                        "data": [
                            {"record_date": "2025-01-03", "account_type": "TGA Closing", "close_today_bal": "520000"}
                        ],
                        "meta": {"total-pages": 3}
                    })
                };
                Ok((Some(payload), stamp))
            }
        })
        .await
        .unwrap();

        assert_eq!(requested.lock().unwrap().len(), 2);
        assert!(requested.lock().unwrap()[0]
            .contains("sort=record_date&filter=record_date:gte:2025-01-01"));
        assert!(!w.stamp("treasury/tga_cash_balance").unwrap().fresh());

        // Second sync resumes from the advanced watermark 2025-01-03 (inclusive) and finishes cleanly.
        sync_dataset_with(&w, TreasuryDataset::TgaCashBalance, 2, |url, _| {
            let req_log = req_log.clone();
            let stamp = make_stamp();
            async move {
                req_log.lock().unwrap().push(url.clone());
                let payload = json!({
                    "data": [
                        {"record_date": "2025-01-03", "account_type": "TGA Closing", "close_today_bal": "520000"},
                        {"record_date": "2025-01-04", "account_type": "TGA Closing", "close_today_bal": "530000"}
                    ],
                    "meta": {"total-pages": 1}
                });
                Ok((Some(payload), stamp))
            }
        })
        .await
        .unwrap();

        assert!(requested.lock().unwrap()[2].contains("filter=record_date:gte:2025-01-03"));
        assert!(w.stamp("treasury/tga_cash_balance").unwrap().fresh());

        let rows = read_rows(&w, "tga_cash_balance", "2025-12-31", 20).unwrap();
        let arr = rows["rows"].as_array().unwrap();
        // Original Opening + boundary Closing on 01-01 + 01-02 + 01-03 + 01-04 = 5 rows, zero gaps.
        assert_eq!(arr.len(), 5);
        let dates: Vec<&str> = arr
            .iter()
            .map(|r| r["record_date"].as_str().unwrap())
            .collect();
        assert_eq!(
            dates,
            vec![
                "2025-01-04",
                "2025-01-03",
                "2025-01-02",
                "2025-01-01",
                "2025-01-01"
            ]
        );
    }
}
