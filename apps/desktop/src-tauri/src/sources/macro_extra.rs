//! Keyless public macro & market-sentiment sources persisted into `macro_series`:
//! - FRBSF Core PCE Supply/Demand Decomposition (CSV)
//! - U.S. Bureau of Labor Statistics Public API v1 (CPI, Core CPI, Unemployment, Payrolls, Wages, JOLTS)
//! - CNN Fear & Greed Index (daily historical & current 0-100 score)
use super::*;
use chrono::{Datelike, NaiveDate, TimeZone};
use rusqlite::params;

const FRBSF_HOST: &str = "www.frbsf.org";
const FRBSF_URL: &str =
    "https://www.frbsf.org/wp-content/uploads/supply-demand-pce-core-yoy-chart-4.csv";
const FRBSF_TTL: i64 = 72_000; // 20 hours

const BLS_HOST: &str = "api.bls.gov";
const BLS_URL: &str = "https://api.bls.gov/publicAPI/v1/timeseries/data/";
const BLS_TTL: i64 = 72_000; // 20 hours

const CNN_HOST: &str = "production.dataviz.cnn.io";
const CNN_URL: &str = "https://production.dataviz.cnn.io/index/fearandgreed/graphdata";
const CNN_TTL: i64 = 3_600; // 1 hour

pub(crate) const FRBSF_DEMAND_ID: &str = "FRBSF_CORE_PCE_DEMAND_YOY";
pub(crate) const FRBSF_AMBIGUOUS_ID: &str = "FRBSF_CORE_PCE_AMBIGUOUS_YOY";
pub(crate) const FRBSF_SUPPLY_ID: &str = "FRBSF_CORE_PCE_SUPPLY_YOY";
pub(crate) const CNN_FEAR_GREED_ID: &str = "CNN_FEAR_GREED";

#[derive(Clone, Copy)]
pub(crate) struct ExtraSeriesMeta {
    pub id: &'static str,
    pub bls_code: &'static str,
    pub provider: &'static str,
    pub name: &'static str,
    pub unit: &'static str,
}

pub(crate) const FRBSF_SERIES: &[ExtraSeriesMeta] = &[
    ExtraSeriesMeta {
        id: FRBSF_DEMAND_ID,
        bls_code: "",
        provider: "FRBSF",
        name: "Core PCE Demand-Driven Contribution (YoY)",
        unit: "pp",
    },
    ExtraSeriesMeta {
        id: FRBSF_SUPPLY_ID,
        bls_code: "",
        provider: "FRBSF",
        name: "Core PCE Supply-Driven Contribution (YoY)",
        unit: "pp",
    },
    ExtraSeriesMeta {
        id: FRBSF_AMBIGUOUS_ID,
        bls_code: "",
        provider: "FRBSF",
        name: "Core PCE Ambiguous Contribution (YoY)",
        unit: "pp",
    },
];

pub(crate) const BLS_SERIES: &[ExtraSeriesMeta] = &[
    ExtraSeriesMeta {
        id: "BLS_CUSR0000SA0",
        bls_code: "CUSR0000SA0",
        provider: "BLS",
        name: "CPI-U All Items (SA)",
        unit: "index",
    },
    ExtraSeriesMeta {
        id: "BLS_CUSR0000SA0L1E",
        bls_code: "CUSR0000SA0L1E",
        provider: "BLS",
        name: "Core CPI-U (SA)",
        unit: "index",
    },
    ExtraSeriesMeta {
        id: "BLS_LNS14000000",
        bls_code: "LNS14000000",
        provider: "BLS",
        name: "Unemployment Rate",
        unit: "%",
    },
    ExtraSeriesMeta {
        id: "BLS_CES0000000001",
        bls_code: "CES0000000001",
        provider: "BLS",
        name: "Total Nonfarm Payrolls",
        unit: "thousands",
    },
    ExtraSeriesMeta {
        id: "BLS_CES0500000003",
        bls_code: "CES0500000003",
        provider: "BLS",
        name: "Avg Hourly Earnings (Private)",
        unit: "USD/hr",
    },
    ExtraSeriesMeta {
        id: "BLS_JTS000000000000000JOL",
        bls_code: "JTS000000000000000JOL",
        provider: "BLS",
        name: "JOLTS Job Openings",
        unit: "thousands",
    },
];

pub(crate) fn fear_greed_rating(score: f64) -> &'static str {
    if score < 25.0 {
        "Extreme Fear"
    } else if score < 45.0 {
        "Fear"
    } else if score <= 55.0 {
        "Neutral"
    } else if score <= 75.0 {
        "Greed"
    } else {
        "Extreme Greed"
    }
}

pub(crate) fn parse_frbsf_core_pce_csv(csv: &str) -> Result<Vec<(String, f64, f64, f64)>> {
    let mut lines = csv
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|l| !l.trim().is_empty());
    let _header = lines.next().ok_or("FRBSF 供需通胀 CSV 为空")?;
    let mut out = Vec::new();
    for line in lines {
        let cols: Vec<&str> = line.split(',').map(str::trim).collect();
        if cols.len() < 4 {
            continue;
        }
        let Some((year_s, month_s)) = cols[0].split_once('m') else {
            continue;
        };
        let (Ok(year), Ok(month)) = (year_s.parse::<i32>(), month_s.parse::<u32>()) else {
            continue;
        };
        if !(1950..=2100).contains(&year) || !(1..=12).contains(&month) {
            continue;
        }
        let (Ok(demand), Ok(ambiguous), Ok(supply)) = (
            cols[1].parse::<f64>(),
            cols[2].parse::<f64>(),
            cols[3].parse::<f64>(),
        ) else {
            continue;
        };
        if !demand.is_finite() || !ambiguous.is_finite() || !supply.is_finite() {
            continue;
        }
        out.push((
            format!("{year:04}-{month:02}-01"),
            demand,
            ambiguous,
            supply,
        ));
    }
    if out.is_empty() {
        return Err("FRBSF 供需通胀 CSV 缺少有效月度观测值".into());
    }
    Ok(out)
}

pub(crate) fn parse_bls_response(raw: &str) -> Result<BTreeMap<String, BTreeMap<String, f64>>> {
    let payload: Value =
        serde_json::from_str(raw).map_err(|_| "BLS 响应不是有效的 JSON".to_owned())?;
    let status = payload["status"].as_str().unwrap_or("");
    if status != "REQUEST_SUCCEEDED" {
        let msg = payload["message"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_default();
        return Err(format!(
            "BLS 请求失败：{}",
            if msg.is_empty() { status } else { &msg }
        ));
    }
    let mut out: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    for series in payload["Results"]["series"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let Some(code) = series["seriesID"].as_str().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let series_id = format!("BLS_{}", code.trim());
        for item in series["data"].as_array().into_iter().flatten() {
            let Some(year_s) = item["year"].as_str() else {
                continue;
            };
            let Some(period) = item["period"].as_str() else {
                continue;
            };
            let Some(month_s) = period.strip_prefix('M') else {
                continue;
            };
            let (Ok(year), Ok(month)) = (year_s.parse::<i32>(), month_s.parse::<u32>()) else {
                continue;
            };
            if !(1950..=2100).contains(&year) || !(1..=12).contains(&month) {
                continue;
            }
            let raw_val = item["value"]
                .as_str()
                .map(|s| s.replace(',', ""))
                .unwrap_or_default();
            let Ok(val) = raw_val.trim().parse::<f64>() else {
                continue;
            };
            if !val.is_finite() {
                continue;
            }
            out.entry(series_id.clone())
                .or_default()
                .insert(format!("{year:04}-{month:02}-01"), val);
        }
    }
    if out.is_empty() {
        return Err("BLS 未返回有效的月度观测值".into());
    }
    Ok(out)
}

pub(crate) fn parse_cnn_fear_greed(raw: &str) -> Result<BTreeMap<String, f64>> {
    let payload: Value =
        serde_json::from_str(raw).map_err(|_| "CNN Fear & Greed 响应不是有效的 JSON".to_owned())?;
    let mut out = BTreeMap::new();
    if let Some(items) = payload["fear_and_greed_historical"]["data"].as_array() {
        for item in items {
            let (Some(ts_ms), Some(val)) = (item["x"].as_f64(), item["y"].as_f64()) else {
                continue;
            };
            if !ts_ms.is_finite() || !val.is_finite() || !(0.0..=100.0).contains(&val) {
                continue;
            }
            if let Some(dt) = Utc.timestamp_millis_opt(ts_ms as i64).single() {
                out.insert(dt.date_naive().to_string(), (val * 100.0).round() / 100.0);
            }
        }
    }
    let current_score = payload["fear_and_greed"]["score"].as_f64();
    let current_ts = payload["fear_and_greed"]["timestamp"].as_str();
    if let (Some(score), Some(ts)) = (current_score, current_ts) {
        if score.is_finite() && (0.0..=100.0).contains(&score) {
            if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts) {
                out.insert(
                    dt.with_timezone(&Utc).date_naive().to_string(),
                    (score * 100.0).round() / 100.0,
                );
            } else if ts.len() >= 10 && NaiveDate::parse_from_str(&ts[..10], "%Y-%m-%d").is_ok() {
                out.insert(ts[..10].to_owned(), (score * 100.0).round() / 100.0);
            }
        }
    }
    if out.is_empty() {
        return Err("CNN Fear & Greed 缺少有效分值记录".into());
    }
    Ok(out)
}

fn read_local_series(
    w: &crate::warehouse::Warehouse,
    series_id: &str,
) -> Result<BTreeMap<String, f64>> {
    w.with(|c| {
        let mut stmt = c.prepare(
            "SELECT obs_date, value FROM macro_series WHERE series_id=?1 AND source='macro_pulse' ORDER BY obs_date",
        )?;
        let rows = stmt.query_map([series_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })
}

fn upsert_series_rows(
    tx: &rusqlite::Transaction<'_>,
    rows: &[(String, String, f64)],
    observed: &str,
) -> rusqlite::Result<()> {
    let mut stmt = tx.prepare(
        "INSERT INTO macro_series(series_id,obs_date,value,observed_at,source)
         VALUES(?1,?2,?3,?4,'macro_pulse')
         ON CONFLICT(source,series_id,obs_date) DO UPDATE SET
           value=excluded.value, observed_at=excluded.observed_at
         WHERE value!=excluded.value",
    )?;
    for (series_id, obs_date, val) in rows {
        stmt.execute(params![series_id, obs_date, val, observed])?;
    }
    Ok(())
}

pub(crate) async fn sync_frbsf(
    sources: &Sources,
    epoch: u64,
) -> (BTreeMap<String, BTreeMap<String, f64>>, Option<String>) {
    let w = &sources.warehouse;
    let key = "macro_pulse/frbsf";
    let _guard = w.lock(key).await;
    let mut issue = None;
    let stamp = w.stamp(key).unwrap_or_default();
    if !stamp.fresh() {
        match sources
            .download_text(
                epoch,
                FRBSF_HOST,
                sources.http_app.get(FRBSF_URL),
                &stamp,
                FRBSF_TTL,
                2_000_000,
            )
            .await
        {
            Ok((text, updated)) => {
                let parsed = match text {
                    Some(csv) => match parse_frbsf_core_pce_csv(&csv) {
                        Ok(rows) => {
                            let mut flat = Vec::with_capacity(rows.len() * 3);
                            for (date, demand, ambiguous, supply) in rows {
                                flat.push((FRBSF_DEMAND_ID.to_owned(), date.clone(), demand));
                                flat.push((FRBSF_AMBIGUOUS_ID.to_owned(), date.clone(), ambiguous));
                                flat.push((FRBSF_SUPPLY_ID.to_owned(), date, supply));
                            }
                            Some(flat)
                        }
                        Err(e) => {
                            issue = Some(format!("FRBSF · {e}"));
                            None
                        }
                    },
                    None => None,
                };
                if issue.is_none() {
                    if let Err(e) = w
                        .commit_sync(key, &updated, parsed, |tx, rows, observed| {
                            upsert_series_rows(tx, &rows, observed)
                        })
                        .await
                    {
                        issue = Some(format!("FRBSF · {e}"));
                    }
                }
            }
            Err(e) => {
                issue = Some(format!("FRBSF · {e}"));
            }
        }
    }
    let mut out = BTreeMap::new();
    for meta in FRBSF_SERIES {
        if let Ok(map) = read_local_series(w, meta.id) {
            if !map.is_empty() {
                out.insert(meta.id.to_owned(), map);
            }
        }
    }
    (out, issue)
}

pub(crate) async fn sync_bls(
    sources: &Sources,
    epoch: u64,
) -> (BTreeMap<String, BTreeMap<String, f64>>, Option<String>) {
    let w = &sources.warehouse;
    let key = "macro_pulse/bls";
    let _guard = w.lock(key).await;
    let mut issue = None;
    let stamp = w.stamp(key).unwrap_or_default();
    if !stamp.fresh() {
        let current_year = Utc::now().date_naive().year();
        let body = json!({
            "seriesid": BLS_SERIES.iter().map(|s| s.bls_code).collect::<Vec<_>>(),
            "startyear": (current_year - 2).to_string(),
            "endyear": current_year.to_string(),
        });
        let req = sources.http_app.post(BLS_URL).json(&body);
        match sources
            .download_text(
                epoch,
                BLS_HOST,
                req,
                &crate::warehouse::Stamp::default(),
                BLS_TTL,
                4_000_000,
            )
            .await
        {
            Ok((text, updated)) => {
                let parsed = match text {
                    Some(raw) => match parse_bls_response(&raw) {
                        Ok(series_map) => {
                            let mut flat = Vec::new();
                            for (sid, obs) in series_map {
                                for (date, val) in obs {
                                    flat.push((sid.clone(), date, val));
                                }
                            }
                            Some(flat)
                        }
                        Err(e) => {
                            issue = Some(format!("BLS · {e}"));
                            None
                        }
                    },
                    None => None,
                };
                if issue.is_none() {
                    if let Err(e) = w
                        .commit_sync(key, &updated, parsed, |tx, rows, observed| {
                            upsert_series_rows(tx, &rows, observed)
                        })
                        .await
                    {
                        issue = Some(format!("BLS · {e}"));
                    }
                }
            }
            Err(e) => {
                issue = Some(format!("BLS · {e}"));
            }
        }
    }
    let mut out = BTreeMap::new();
    for meta in BLS_SERIES {
        if let Ok(map) = read_local_series(w, meta.id) {
            if !map.is_empty() {
                out.insert(meta.id.to_owned(), map);
            }
        }
    }
    (out, issue)
}

pub(crate) async fn sync_cnn_fear_greed(
    sources: &Sources,
    epoch: u64,
) -> (BTreeMap<String, f64>, Option<String>) {
    let w = &sources.warehouse;
    let key = "macro_pulse/cnn_fear_greed";
    let _guard = w.lock(key).await;
    let mut issue = None;
    let stamp = w.stamp(key).unwrap_or_default();
    if !stamp.fresh() {
        let req = sources
            .http_app
            .get(CNN_URL)
            .header("accept", "application/json, text/plain, */*")
            .header("origin", "https://edition.cnn.com")
            .header("referer", "https://edition.cnn.com/markets/fear-and-greed");
        match sources
            .download_text(epoch, CNN_HOST, req, &stamp, CNN_TTL, 2_000_000)
            .await
        {
            Ok((text, updated)) => {
                let parsed = match text {
                    Some(raw) => match parse_cnn_fear_greed(&raw) {
                        Ok(map) => Some(
                            map.into_iter()
                                .map(|(d, v)| (CNN_FEAR_GREED_ID.to_owned(), d, v))
                                .collect::<Vec<_>>(),
                        ),
                        Err(e) => {
                            issue = Some(format!("CNN Fear & Greed · {e}"));
                            None
                        }
                    },
                    None => None,
                };
                if issue.is_none() {
                    if let Err(e) = w
                        .commit_sync(key, &updated, parsed, |tx, rows, observed| {
                            upsert_series_rows(tx, &rows, observed)
                        })
                        .await
                    {
                        issue = Some(format!("CNN Fear & Greed · {e}"));
                    }
                }
            }
            Err(e) => {
                issue = Some(format!("CNN Fear & Greed · {e}"));
            }
        }
    }
    let map = read_local_series(w, CNN_FEAR_GREED_ID).unwrap_or_default();
    (map, issue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frbsf_core_pce_supply_demand_csv() {
        let csv = "\u{feff}date,Demand-driven,Ambiguous,Supply-driven\n2025m1,1.42,0.38,0.85\n2025m11,1.65,0.41,0.72\nbad,row\n";
        let rows = parse_frbsf_core_pce_csv(csv).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], ("2025-01-01".into(), 1.42, 0.38, 0.85));
        assert_eq!(rows[1], ("2025-11-01".into(), 1.65, 0.41, 0.72));
        assert!(parse_frbsf_core_pce_csv("header\n").is_err());
    }

    #[test]
    fn parses_bls_public_api_response_and_rejects_errors() {
        let ok = json!({
            "status": "REQUEST_SUCCEEDED",
            "Results": {
                "series": [
                    {
                        "seriesID": "LNS14000000",
                        "data": [
                            {"year": "2026", "period": "M02", "value": "4.1"},
                            {"year": "2026", "period": "M01", "value": "4.0"},
                            {"year": "2026", "period": "M13", "value": "4.05"}
                        ]
                    },
                    {
                        "seriesID": "CES0000000001",
                        "data": [
                            {"year": "2026", "period": "M02", "value": "159,240"}
                        ]
                    }
                ]
            }
        });
        let parsed = parse_bls_response(&ok.to_string()).unwrap();
        assert_eq!(parsed["BLS_LNS14000000"]["2026-02-01"], 4.1);
        assert_eq!(parsed["BLS_LNS14000000"].len(), 2); // M13 annual avg excluded
        assert_eq!(parsed["BLS_CES0000000001"]["2026-02-01"], 159240.0);

        let err =
            json!({"status": "REQUEST_NOT_PROCESSED", "message": ["Daily threshold reached"]});
        assert!(parse_bls_response(&err.to_string()).is_err());
    }

    #[test]
    fn parses_cnn_fear_greed_and_classifies_ratings() {
        let payload = json!({
            "fear_and_greed": {
                "score": 68.42,
                "timestamp": "2026-03-15T14:30:00+00:00"
            },
            "fear_and_greed_historical": {
                "data": [
                    {"x": 1773360000000.0, "y": 41.2},
                    {"x": 1773446400000.0, "y": 53.0},
                    {"x": 1773446400000.0, "y": 150.0}
                ]
            }
        });
        let map = parse_cnn_fear_greed(&payload.to_string()).unwrap();
        assert_eq!(map["2026-03-15"], 68.42);
        assert!(map.len() >= 2);
        assert_eq!(fear_greed_rating(12.0), "Extreme Fear");
        assert_eq!(fear_greed_rating(35.0), "Fear");
        assert_eq!(fear_greed_rating(50.0), "Neutral");
        assert_eq!(fear_greed_rating(68.42), "Greed");
        assert_eq!(fear_greed_rating(88.0), "Extreme Greed");
    }

    #[tokio::test]
    async fn fresh_sync_stamps_read_cached_macro_series_without_http() {
        let sources = Sources::default();
        let future = Utc::now().timestamp() + 3600;
        sources
            .warehouse
            .with(|c| {
                c.execute(
                    "INSERT INTO macro_series(series_id,obs_date,value,observed_at,source)
                     VALUES(?1,'2026-03-01',62.5,'2026-03-01T00:00:00Z','macro_pulse')",
                    [CNN_FEAR_GREED_ID],
                )?;
                c.execute(
                    "INSERT INTO _sync(resource,observed,next_check)
                     VALUES('macro_pulse/cnn_fear_greed','2026-03-01T00:00:00Z',?1)",
                    [future],
                )
            })
            .unwrap();
        let (map, issue) = sync_cnn_fear_greed(&sources, 0).await;
        assert!(issue.is_none());
        assert_eq!(map["2026-03-01"], 62.5);
        assert_eq!(
            sources
                .warehouse
                .requests
                .load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }
}
