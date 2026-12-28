//! US Treasury Fiscal Data official public-domain REST JSON source.
use super::*;
use rusqlite::params;

const HOST: &str = "api.fiscaldata.treasury.gov";
const CACHE_TTL: i64 = 43_200; // 12 hours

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
    fn url(self) -> &'static str {
        match self {
            Self::AvgInterestRates => {
                "https://api.fiscaldata.treasury.gov/services/api/fiscal_service/v2/accounting/od/avg_interest_rates?sort=-record_date&page[size]=100"
            }
            Self::TgaCashBalance => {
                "https://api.fiscaldata.treasury.gov/services/api/fiscal_service/v1/accounting/dts/operating_cash_balance?sort=-record_date&page[size]=100"
            }
        }
    }
    fn incremental_url(self, last_local: Option<chrono::NaiveDate>) -> String {
        match last_local {
            Some(date) => format!("{}&filter=record_date:gt:{date}", self.url()),
            None => self.url().to_owned(),
        }
    }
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

async fn sync_dataset(sources: &Sources, dataset: TreasuryDataset, epoch: u64) -> Result<()> {
    let w = &sources.warehouse;
    let key = format!("treasury/{}", dataset.key());
    let _guard = w.lock(&key).await;
    let stamp = w.stamp(&key)?;
    if stamp.fresh() {
        return Ok(());
    }
    let now = Utc::now();
    let today = now.date_naive();
    let last_local: Option<chrono::NaiveDate> = w.with(|c| {
        c.query_row(
            "SELECT MAX(record_date) FROM treasury_data WHERE dataset=?1",
            [dataset.key()],
            |r| r.get(0),
        )
    })?;
    // Already have today's record locally: skip HTTP and advance next_check.
    if last_local.is_some_and(|d| d >= today) {
        let renewed = crate::warehouse::Stamp {
            observed: if stamp.observed.is_empty() {
                now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
            } else {
                stamp.observed
            },
            next_check: now.timestamp() + CACHE_TTL,
            ..stamp
        };
        w.with(|c| renewed.save(c, &key))?;
        return Ok(());
    }
    let incremental = last_local.is_some();
    let url = dataset.incremental_url(last_local);
    let cond_stamp = if incremental {
        crate::warehouse::Stamp::default()
    } else {
        stamp.clone()
    };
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
    if let Some(payload) = data {
        let parsed = parse_treasury_rows(dataset.key(), &payload, incremental)?;
        sources.access(epoch)?;
        let dataset_key = dataset.key().to_owned();
        let key_owned = key.clone();
        w.with_blocking(move |c| {
            let tx = c.transaction()?;
            if !parsed.is_empty() {
                let mut stmt = tx.prepare(
                    "INSERT INTO treasury_data(dataset,record_date,label,value,unit,observed_at)
                     VALUES(?1,?2,?3,?4,?5,?6)
                     ON CONFLICT(dataset,record_date,label) DO UPDATE SET
                       value=excluded.value, unit=excluded.unit, observed_at=excluded.observed_at
                     WHERE value!=excluded.value OR unit!=excluded.unit",
                )?;
                for (record_date, label, value, unit) in parsed {
                    stmt.execute(params![
                        &dataset_key,
                        record_date,
                        label,
                        value,
                        unit,
                        &updated.observed
                    ])?;
                }
            }
            updated.save(&tx, &key_owned)?;
            tx.commit()
        })
        .await?;
    } else {
        w.with(|c| updated.save(c, &key))?;
    }
    Ok(())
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

        // Incremental sync appends record_date:gt filter and treats empty data as up-to-date.
        let d = chrono::NaiveDate::from_ymd_opt(2026, 9, 30).unwrap();
        assert!(TreasuryDataset::TgaCashBalance
            .incremental_url(Some(d))
            .ends_with("&filter=record_date:gt:2026-09-30"));
        assert!(parse_treasury_rows("tga_cash_balance", &json!({"data": []}), false).is_err());
        assert!(
            parse_treasury_rows("tga_cash_balance", &json!({"data": []}), true)
                .unwrap()
                .is_empty()
        );
    }
}
