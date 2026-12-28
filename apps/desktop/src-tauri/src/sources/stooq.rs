//! Stooq keyless global daily OHLCV CSV provider (writes into unified stock_daily with source='stooq').
//! Exposed as a toggleable provider in Settings without duplicating AI-facing price tools.
use super::*;
use chrono::{Datelike, Days, Months, NaiveDate, Weekday};
use rusqlite::params;

const HOST: &str = "stooq.com";
const CACHE_TTL: i64 = 43_200; // 12 hours (daily OHLCV bars update once per trading day)

pub fn source() -> ConnectionSource {
    ConnectionSource {
        id: "stooq".into(),
        name: "Stooq".into(),
        kind: "stooq",
        external: true,
        summary: "全球股票、指数与大宗商品日线 OHLCV（自动并入 stock_daily · Yahoo 备用源）",
        probe: json!({"name": "price_history", "arguments": {"symbol": "XAUUSD", "days": 5}}),
        tools: vec![],
    }
}

/// Map a Yahoo-canonical US equity or US index symbol to Stooq's query symbol for automatic fallback.
pub(crate) fn fallback_symbol(canonical: &str) -> Option<String> {
    match canonical {
        "^GSPC" => Some("^spx".into()),
        "^DJI" => Some("^dji".into()),
        "^NDX" => Some("^ndq".into()),
        "^IXIC" => Some("^ixic".into()),
        s if s.starts_with('^') || s == "DX-Y.NYB" => None,
        s => Some(format!("{}.us", s.to_ascii_lowercase())),
    }
}

pub(crate) fn parse_stooq_csv(symbol: &str, csv: &str) -> Result<History> {
    let mut lines = csv.lines().filter(|l| !l.trim().is_empty());
    let header = lines
        .next()
        .ok_or_else(|| format!("Stooq 未返回 {symbol} 的日线数据"))?
        .trim_start_matches('\u{feff}')
        .to_ascii_lowercase();
    if !header.starts_with("date,open,high,low,close") {
        return Err(format!(
            "Stooq 未找到 {symbol} 的有效行情（港股如 0700.HK、日股如 7203.JP、大宗商品如 XAUUSD 或 CL.F）"
        ));
    }
    let mut history = History::new();
    for line in lines {
        let cols: Vec<&str> = line.split(',').map(str::trim).collect();
        if cols.len() < 5 {
            continue;
        }
        let date = cols[0];
        if NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
            continue;
        }
        let Some(close) = cols[4]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
        else {
            continue;
        };
        let open = cols[1]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0);
        let mut high = cols[2]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0);
        let mut low = cols[3]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0);
        if let (Some(h), Some(l)) = (high, low) {
            if h < l {
                high = None;
                low = None;
            }
        }
        let volume = cols
            .get(5)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v.round() as i64);
        history.insert(
            date.to_owned(),
            Bar {
                open,
                high,
                low,
                close,
                volume,
            },
        );
    }
    if history.is_empty() {
        return Err(format!("Stooq 未找到 {symbol} 的有效日线"));
    }
    Ok(history)
}

fn next_weekday(mut d: NaiveDate) -> NaiveDate {
    while matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
        d = d + Days::new(1);
    }
    d
}

/// Computes the missing date window `[d1, d2]` to request from Stooq:
/// - First sync (`None`): last 24 months (matching local retention instead of multi-decade CSV).
/// - Incremental (`Some(last)`): `None` if no new weekday has elapsed since `last`; otherwise
///   `[last - 7d, today]` (small overlap guarantees valid CSV headers across holidays).
pub(crate) fn stooq_missing_window(
    last_local: Option<NaiveDate>,
    today: NaiveDate,
) -> Option<(NaiveDate, NaiveDate)> {
    match last_local {
        None => Some((today - Months::new(24), today)),
        Some(last) => {
            if next_weekday(last + Days::new(1)) > today {
                None
            } else {
                Some((last - Days::new(7), today))
            }
        }
    }
}

pub(crate) fn build_stooq_url(remote_symbol: &str, d1: NaiveDate, d2: NaiveDate) -> String {
    let query_sym = remote_symbol.to_ascii_lowercase().replace('^', "%5E");
    format!(
        "https://{HOST}/q/d/l/?s={query_sym}&d1={}&d2={}&i=d",
        d1.format("%Y%m%d"),
        d2.format("%Y%m%d")
    )
}

pub(crate) async fn sync_into_stock_daily(
    sources: &Sources,
    canonical_symbol: &str,
    remote_symbol: &str,
    epoch: u64,
) -> Result<History> {
    let w = &sources.warehouse;
    let key = format!("stooq/{canonical_symbol}");
    let _guard = w.lock(&key).await;
    let stamp = w.stamp(&key)?;
    let now = Utc::now();
    let today = now.date_naive();
    let since = today - Months::new(12);
    let last_local: Option<NaiveDate> = w.with(|c| {
        c.query_row(
            "SELECT MAX(trade_date) FROM stock_daily WHERE symbol=?1 AND source='stooq' AND trade_date>=?2",
            params![canonical_symbol, since],
            |r| r.get(0),
        )
    })?;
    if !stamp.fresh() || last_local.is_none() {
        let Some((d1, d2)) = stooq_missing_window(last_local, today) else {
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
            return sources.local_bars_for_source(canonical_symbol, since, Some("stooq"));
        };
        let url = build_stooq_url(remote_symbol, d1, d2);
        let cond_stamp = if last_local.is_some() {
            crate::warehouse::Stamp::default()
        } else {
            stamp.clone()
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
            .map_err(|e| format!("Stooq · {canonical_symbol} · {e}"))?;
        if let Some(csv) = text {
            let parsed = parse_stooq_csv(canonical_symbol, &csv)?;
            let recent_cutoff = (today - Months::new(24)).to_string();
            sources.access(epoch)?;
            let sym_owned = canonical_symbol.to_owned();
            let key_owned = key.clone();
            w.with_blocking(move |c| {
                let tx = c.transaction()?;
                {
                    let mut stmt = tx.prepare(
                        "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,open,high,low,volume,source)
                         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'stooq')
                         ON CONFLICT(symbol,trade_date) DO UPDATE SET
                           close=excluded.close, observed_at=excluded.observed_at,
                           open=excluded.open, high=excluded.high, low=excluded.low,
                           volume=excluded.volume, source='stooq'
                         WHERE (close,open,high,low,volume,source) IS NOT (excluded.close,excluded.open,excluded.high,excluded.low,excluded.volume,'stooq')",
                    )?;
                    for (date, bar) in parsed.range(recent_cutoff..) {
                        stmt.execute(params![
                            &sym_owned,
                            date,
                            bar.close,
                            &updated.observed,
                            bar.open,
                            bar.high,
                            bar.low,
                            bar.volume,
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
    }
    sources.local_bars_for_source(canonical_symbol, since, Some("stooq"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stooq_csv_and_maps_fallback_symbols() {
        assert_eq!(fallback_symbol("NVDA").as_deref(), Some("nvda.us"));
        assert_eq!(fallback_symbol("BRK-B").as_deref(), Some("brk-b.us"));
        assert_eq!(fallback_symbol("^GSPC").as_deref(), Some("^spx"));
        assert_eq!(fallback_symbol("^VIX"), None);

        let csv = "Date,Open,High,Low,Close,Volume\n2026-09-01,100,105,99,104,1200000\n2026-09-02,104,108,103,107,1500000\n";
        let hist = parse_stooq_csv("0700.HK", csv).unwrap();
        assert_eq!(hist.len(), 2);
        assert_eq!(hist["2026-09-02"].high, Some(108.0));
        assert_eq!(hist["2026-09-02"].volume, Some(1_500_000));
        assert!(parse_stooq_csv("BAD", "No data").is_err());
    }

    #[test]
    fn stooq_missing_window_fetches_only_missing_dates_and_skips_weekends() {
        let monday = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let sunday = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let friday = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();

        // First sync requests only 24 months, not multi-decade full history.
        let (first_d1, first_d2) = stooq_missing_window(None, monday).unwrap();
        assert_eq!(first_d1, NaiveDate::from_ymd_opt(2024, 12, 28).unwrap());
        assert_eq!(first_d2, monday);

        // On Sunday with Friday already stored locally, no new trading day has elapsed.
        assert_eq!(stooq_missing_window(Some(friday), sunday), None);
        // On Monday with Friday stored, request only a short trailing window.
        let (inc_d1, inc_d2) = stooq_missing_window(Some(friday), monday).unwrap();
        assert_eq!(inc_d1, NaiveDate::from_ymd_opt(2026, 12, 18).unwrap());
        assert_eq!(inc_d2, monday);

        let url = build_stooq_url("^HSI", inc_d1, inc_d2);
        assert_eq!(
            url,
            "https://stooq.com/q/d/l/?s=%5Ehsi&d1=20261218&d2=20261228&i=d"
        );
    }
}
