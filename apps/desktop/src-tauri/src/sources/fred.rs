//! FRED (Federal Reserve Economic Data) keyless public CSV time series.
use super::*;
use chrono::{Months, NaiveDate};
use rusqlite::params;

const HOST: &str = "fred.stlouisfed.org";
const CACHE_TTL: i64 = 43_200; // 12 hours (daily/monthly/quarterly macro releases)

#[derive(Clone, Copy)]
struct SeriesMeta {
    id: &'static str,
    name: &'static str,
    unit: &'static str,
}

const CATALOG: &[SeriesMeta] = &[
    SeriesMeta {
        id: "DGS10",
        name: "10Y US Treasury Yield",
        unit: "%",
    },
    SeriesMeta {
        id: "DGS2",
        name: "2Y US Treasury Yield",
        unit: "%",
    },
    SeriesMeta {
        id: "T10Y2Y",
        name: "10Y-2Y Treasury Spread",
        unit: "%",
    },
    SeriesMeta {
        id: "FEDFUNDS",
        name: "Effective Fed Funds Rate",
        unit: "%",
    },
    SeriesMeta {
        id: "DFEDTARU",
        name: "Fed Funds Target Upper",
        unit: "%",
    },
    SeriesMeta {
        id: "T10YIE",
        name: "10Y Breakeven Inflation",
        unit: "%",
    },
    SeriesMeta {
        id: "CPIAUCSL",
        name: "US CPI (All Urban)",
        unit: "index",
    },
    SeriesMeta {
        id: "PCEPILFE",
        name: "Core PCE Price Index",
        unit: "index",
    },
    SeriesMeta {
        id: "PAYEMS",
        name: "Nonfarm Payrolls",
        unit: "thousands",
    },
    SeriesMeta {
        id: "UNRATE",
        name: "US Unemployment Rate",
        unit: "%",
    },
    SeriesMeta {
        id: "WALCL",
        name: "Fed Total Assets",
        unit: "millions USD",
    },
    SeriesMeta {
        id: "M2SL",
        name: "US M2 Money Supply",
        unit: "billions USD",
    },
    SeriesMeta {
        id: "BAMLH0A0HYM2",
        name: "US High Yield OAS",
        unit: "%",
    },
    SeriesMeta {
        id: "VIXCLS",
        name: "CBOE VIX Close",
        unit: "index",
    },
];

fn meta_for(id: &str) -> (&'static str, &'static str) {
    CATALOG
        .iter()
        .find(|m| m.id == id)
        .map(|m| (m.name, m.unit))
        .unwrap_or(("FRED Series", ""))
}

pub(crate) fn validate_series_id(raw: &str) -> Result<String> {
    let id = raw.trim().to_ascii_uppercase();
    let ok = (2..=32).contains(&id.len())
        && id.as_bytes()[0].is_ascii_uppercase()
        && id
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    if !ok {
        return Err(format!(
            "无效的 FRED 序列代码 {raw}（例如 DGS10、DGS2、T10Y2Y、CPIAUCSL、PAYEMS、FEDFUNDS）"
        ));
    }
    Ok(id)
}

fn default_series() -> Vec<String> {
    vec!["DGS10".into(), "DGS2".into(), "T10Y2Y".into()]
}

fn default_snapshot_series() -> Vec<String> {
    vec![
        "DGS10".into(),
        "DGS2".into(),
        "T10Y2Y".into(),
        "FEDFUNDS".into(),
        "BAMLH0A0HYM2".into(),
        "UNRATE".into(),
    ]
}

#[derive(Deserialize, JsonSchema, Default, Clone, Copy)]
enum MacroRange {
    #[serde(rename = "90d")]
    Days90,
    #[serde(rename = "1y")]
    #[default]
    Year1,
    #[serde(rename = "3y")]
    Years3,
    #[serde(rename = "5y")]
    Years5,
    #[serde(rename = "10y")]
    Years10,
    #[serde(rename = "max")]
    Max,
}

impl MacroRange {
    fn since(self, today: NaiveDate) -> Option<NaiveDate> {
        match self {
            Self::Days90 => Some(today - chrono::Days::new(90)),
            Self::Year1 => Some(today - Months::new(12)),
            Self::Years3 => Some(today - Months::new(36)),
            Self::Years5 => Some(today - Months::new(60)),
            Self::Years10 => Some(today - Months::new(120)),
            Self::Max => None,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SeriesArgs {
    #[serde(default = "default_series")]
    #[schemars(length(min = 1, max = 6))]
    series: Vec<String>,
    #[serde(default)]
    range: MacroRange,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SnapshotArgs {
    #[serde(default = "default_snapshot_series")]
    #[schemars(length(min = 1, max = 10))]
    series: Vec<String>,
}

pub fn source() -> ConnectionSource {
    ConnectionSource {
        id: "fred".into(),
        name: "FRED".into(),
        kind: "fred",
        external: true,
        summary: "圣路易斯联储宏观序列 · 利率 / 利差 / 通胀 / 非农 / 流动性",
        probe: json!({"name": "macro_snapshot", "arguments": {"series": ["DGS10", "T10Y2Y"]}}),
        tools: vec![
            SourceTool::new(
                "macro_series",
                "查询 1 到 6 条 FRED 官方宏观时间序列（如 DGS10、DGS2、T10Y2Y、FEDFUNDS、CPIAUCSL、PCEPILFE、PAYEMS、UNRATE、WALCL、M2SL、BAMLH0A0HYM2、VIXCLS），按日期对齐返回，缺测为 null。支持 90d、1y、3y、5y、10y、max 范围。",
                SHARED,
                json!({
                    "asOf": "date",
                    "rows": [{"date": "date", "DGS10": "number | null", "DGS2": "number | null", "T10Y2Y": "number | null"}],
                    "series": [{"series_id": "string", "name": "string", "unit": "string", "latestDate": "date", "latestValue": "number"}]
                }),
                |ctx, args: SeriesArgs| {
                    Box::pin(async move {
                        let ids = dedup_ids(args.series, 6)?;
                        let futs = ids
                            .iter()
                            .map(|id| {
                                let sources = ctx.sources;
                                let epoch = ctx.epoch;
                                let id = id.clone();
                                Box::pin(async move {
                                    let obs = sync_series(sources, &id, epoch).await?;
                                    Ok((id, obs))
                                })
                                    as crate::warehouse::transport::BoxFuture<
                                        '_,
                                        Result<(String, BTreeMap<String, f64>)>,
                                    >
                            })
                            .collect();
                        let data = crate::warehouse::transport::try_join_all(futs).await?;
                        let cutoff = parse_cutoff(ctx.date)?;
                        let since = args.range.since(cutoff);
                        Ok(build_aligned(&data, since, cutoff))
                    })
                },
            ),
            SourceTool::new(
                "macro_snapshot",
                "获取一组 FRED 核心宏观指标的最新读数及较上一期变化（默认 DGS10、DGS2、T10Y2Y、FEDFUNDS、BAMLH0A0HYM2、UNRATE），适合宏观温度计或每日宏观判断。",
                SHARED,
                json!({
                    "asOf": "date",
                    "rows": [{"series_id": "string", "name": "string", "date": "date", "value": "number", "prev_date": "date | null", "prev_value": "number | null", "change": "number | null", "unit": "string"}]
                }),
                |ctx, args: SnapshotArgs| {
                    Box::pin(async move {
                        let ids = dedup_ids(args.series, 10)?;
                        let cutoff = parse_cutoff(ctx.date)?;
                        let futs = ids
                            .iter()
                            .map(|id| {
                                let sources = ctx.sources;
                                let epoch = ctx.epoch;
                                let id = id.clone();
                                Box::pin(async move {
                                    let obs = sync_series(sources, &id, epoch).await?;
                                    Ok((id, obs))
                                })
                                    as crate::warehouse::transport::BoxFuture<
                                        '_,
                                        Result<(String, BTreeMap<String, f64>)>,
                                    >
                            })
                            .collect();
                        let fetched = crate::warehouse::transport::try_join_all(futs).await?;
                        let cutoff_s = cutoff.to_string();
                        let mut rows = Vec::with_capacity(fetched.len());
                        let mut as_of = String::new();
                        for (id, obs) in &fetched {
                            let filtered: Vec<(&String, &f64)> = obs
                                .iter()
                                .filter(|(d, _)| d.as_str() <= cutoff_s.as_str())
                                .collect();
                            let Some(&(date, value)) = filtered.last() else {
                                continue;
                            };
                            if date.as_str() > as_of.as_str() {
                                as_of = date.clone();
                            }
                            let prev = filtered.len().checked_sub(2).map(|i| filtered[i]);
                            let (name, unit) = meta_for(id);
                            let round = |v: f64| (v * 10_000.0).round() / 10_000.0;
                            let change = prev.map(|(_, pv)| round(*value - *pv));
                            rows.push(json!({
                                "series_id": id,
                                "name": name,
                                "date": date,
                                "value": round(*value),
                                "prev_date": prev.map(|(pd, _)| pd),
                                "prev_value": prev.map(|(_, pv)| round(*pv)),
                                "change": change,
                                "unit": unit,
                            }));
                        }
                        if rows.is_empty() {
                            return Err("所选截止日前没有可用的 FRED 宏观数据".into());
                        }
                        Ok(json!({"asOf": as_of, "rows": rows}))
                    })
                },
            ),
        ],
    }
}

fn dedup_ids(raw: Vec<String>, max: usize) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    let mut seen = BTreeSet::new();
    for item in raw {
        let id = validate_series_id(&item)?;
        if seen.insert(id.clone()) {
            ids.push(id);
        }
    }
    if ids.is_empty() || ids.len() > max {
        return Err(format!("请提供 1 至 {max} 个不重复的 FRED 序列代码"));
    }
    Ok(ids)
}

fn parse_cutoff(raw: &str) -> Result<NaiveDate> {
    if raw.is_empty() {
        return Ok(Utc::now().date_naive());
    }
    NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .ok()
        .filter(|d| *d <= Utc::now().date_naive())
        .ok_or_else(|| "请选择有效的截止日期".into())
}

pub(crate) fn parse_fred_csv(series_id: &str, csv: &str) -> Result<BTreeMap<String, f64>> {
    let mut lines = csv.lines().filter(|l| !l.trim().is_empty());
    let header = lines
        .next()
        .ok_or_else(|| format!("FRED 未返回 {series_id} 的数据"))?
        .trim_start_matches('\u{feff}');
    let lower = header.to_ascii_lowercase();
    if !lower.starts_with("observation_date,") && !lower.starts_with("date,") {
        return Err(format!(
            "FRED 返回了无效的 CSV 表头，请确认序列代码 {series_id} 是否存在"
        ));
    }
    let mut out = BTreeMap::new();
    for line in lines {
        let Some((date_raw, val_raw)) = line.split_once(',') else {
            continue;
        };
        let date = date_raw.trim();
        let val_s = val_raw.trim();
        if val_s.is_empty() || val_s == "." {
            continue;
        }
        if NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
            continue;
        }
        if let Ok(v) = val_s.parse::<f64>() {
            if v.is_finite() {
                out.insert(date.to_owned(), v);
            }
        }
    }
    if out.is_empty() {
        return Err(format!("FRED 序列 {series_id} 缺少有效观测值"));
    }
    Ok(out)
}

pub(crate) async fn sync_series(
    sources: &Sources,
    series_id: &str,
    epoch: u64,
) -> Result<BTreeMap<String, f64>> {
    let w = &sources.warehouse;
    let key = format!("fred/{series_id}");
    let _guard = w.lock(&key).await;
    let stamp = w.stamp(&key)?;
    if !stamp.fresh() {
        let now = Utc::now();
        let today = now.date_naive();
        let last_local: Option<NaiveDate> = w.with(|c| {
            c.query_row(
                "SELECT MAX(obs_date) FROM macro_series WHERE series_id=?1",
                [series_id],
                |r| r.get(0),
            )
        })?;
        // Already have today's observation locally: skip HTTP and renew next_check.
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
            return read_local(w, series_id);
        }
        // Once full history is stored locally, fetch only the trailing 180-day overlap
        // (capturing macro revisions) instead of re-downloading decades of daily CSV rows.
        let (url, cond_stamp) = match last_local {
            Some(latest) => {
                let cosd = latest - chrono::Days::new(180);
                (
                    format!("https://{HOST}/graph/fredgraph.csv?id={series_id}&cosd={cosd}"),
                    crate::warehouse::Stamp::default(),
                )
            }
            None => (
                format!("https://{HOST}/graph/fredgraph.csv?id={series_id}"),
                stamp.clone(),
            ),
        };
        let (text, updated) = sources
            .download_text(
                epoch,
                HOST,
                sources.http_app.get(url),
                &cond_stamp,
                CACHE_TTL,
                8_000_000,
            )
            .await
            .map_err(|e| format!("FRED · {series_id} · {e}"))?;
        if let Some(csv) = text {
            let parsed = parse_fred_csv(series_id, &csv)?;
            sources.access(epoch)?;
            let id_owned = series_id.to_owned();
            let key_owned = key.clone();
            w.with_blocking(move |c| {
                let tx = c.transaction()?;
                {
                    let mut stmt = tx.prepare(
                        "INSERT INTO macro_series(series_id,obs_date,value,observed_at)
                         VALUES(?1,?2,?3,?4)
                         ON CONFLICT(series_id,obs_date) DO UPDATE SET
                           value=excluded.value, observed_at=excluded.observed_at
                         WHERE value!=excluded.value",
                    )?;
                    for (obs_date, val) in &parsed {
                        stmt.execute(params![&id_owned, obs_date, val, &updated.observed])?;
                    }
                }
                updated.save(&tx, &key_owned)?;
                tx.commit()
            })
            .await?;
        } else {
            w.with(|c| updated.save(c, &key))?;
        }
    }
    read_local(w, series_id)
}

fn read_local(w: &crate::warehouse::Warehouse, series_id: &str) -> Result<BTreeMap<String, f64>> {
    w.with(|c| {
        let mut stmt = c.prepare(
            "SELECT obs_date, value FROM macro_series WHERE series_id=?1 ORDER BY obs_date",
        )?;
        let rows = stmt.query_map([series_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })
}

fn build_aligned(
    data: &[(String, BTreeMap<String, f64>)],
    since: Option<NaiveDate>,
    cutoff: NaiveDate,
) -> Value {
    let since_s = since.map(|d| d.to_string());
    let cutoff_s = cutoff.to_string();
    let mut dates = BTreeSet::new();
    for (_, map) in data {
        for d in map.keys() {
            if d.as_str() <= cutoff_s.as_str()
                && since_s.as_ref().is_none_or(|s| d.as_str() >= s.as_str())
            {
                dates.insert(d.clone());
            }
        }
    }
    let round = |v: f64| (v * 10_000.0).round() / 10_000.0;
    let mut rows = Vec::with_capacity(dates.len());
    for date in &dates {
        let mut row = json!({"date": date});
        for (id, map) in data {
            row[id] = map
                .get(date)
                .map(|v| json!(round(*v)))
                .unwrap_or(Value::Null);
        }
        rows.push(row);
    }
    let series_meta: Vec<Value> = data
        .iter()
        .map(|(id, map)| {
            let (name, unit) = meta_for(id);
            let latest = map
                .iter()
                .rev()
                .find(|(d, _)| d.as_str() <= cutoff_s.as_str());
            json!({
                "series_id": id,
                "name": name,
                "unit": unit,
                "latestDate": latest.map(|(d, _)| d),
                "latestValue": latest.map(|(_, v)| round(*v)),
            })
        })
        .collect();
    let as_of = dates.iter().next_back().cloned().unwrap_or_default();
    json!({"asOf": as_of, "rows": rows, "series": series_meta})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fred_csv_and_skips_missing_dots() {
        let csv = "observation_date,DGS10\n2026-01-02,4.25\n2026-01-03,.\n2026-01-04,4.31\n";
        let map = parse_fred_csv("DGS10", csv).unwrap();
        assert_eq!(map.len(), 2);
        assert_eq!(map["2026-01-02"], 4.25);
        assert_eq!(map["2026-01-04"], 4.31);
        assert!(!map.contains_key("2026-01-03"));
        assert!(parse_fred_csv("DGS10", "<html>not found</html>").is_err());
    }

    #[test]
    fn validates_fred_series_ids() {
        assert_eq!(validate_series_id("dgs10").unwrap(), "DGS10");
        assert_eq!(validate_series_id("BAMLH0A0HYM2").unwrap(), "BAMLH0A0HYM2");
        assert!(validate_series_id("DGS10&foo=1").is_err());
        assert!(validate_series_id("../etc").is_err());
    }

    #[tokio::test]
    async fn fred_skips_http_when_today_is_already_stored() {
        let sources = Sources::default();
        let today = Utc::now().date_naive().to_string();
        sources
            .warehouse
            .with(|c| {
                c.execute(
                    "INSERT INTO macro_series(series_id,obs_date,value,observed_at)
                     VALUES('DGS10',?1,4.25,'2026-12-28T00:00:00Z')",
                    [&today],
                )?;
                c.execute(
                    "INSERT INTO _sync(resource,observed,next_check) VALUES('fred/DGS10','2026-12-27T00:00:00Z',0)",
                    [],
                )
            })
            .unwrap();
        let map = sync_series(&sources, "DGS10", 0).await.unwrap();
        assert_eq!(map[&today], 4.25);
        assert!(sources.warehouse.stamp("fred/DGS10").unwrap().fresh());
        assert_eq!(
            sources
                .warehouse
                .requests
                .load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }
}
