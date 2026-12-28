//! Stooq keyless global daily OHLCV CSV provider (writes into unified stock_daily with source='stooq').
//! Exposed as a toggleable provider in Settings without duplicating AI-facing price tools.
use super::*;
use chrono::{Datelike, Days, Months, NaiveDate, Weekday};
use rusqlite::params;

const HOST: &str = "stooq.com";
const CACHE_TTL: i64 = 43_200; // 12 hours (daily OHLCV bars update once per trading day)

pub fn source(tools: Vec<SourceTool>) -> ConnectionSource {
    ConnectionSource {
        id: "stooq".into(),
        name: "Stooq".into(),
        kind: "stooq",
        external: true,
        summary: "全球股票、指数与大宗商品日线 OHLCV（自动并入 stock_daily · Yahoo 备用源）",
        probe: json!({"name": "price_history", "arguments": {"symbol": "XAUUSD", "days": 5}}),
        tools,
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

pub(crate) fn persist_stooq_bars(
    tx: &rusqlite::Transaction<'_>,
    symbol: &str,
    rows: &History,
    recent_cutoff: &str,
    observed: &str,
) -> rusqlite::Result<usize> {
    let mut written = 0usize;
    let to_write: Vec<(&String, &Bar)> = rows.range(recent_cutoff.to_owned()..).collect();
    if to_write.is_empty() {
        return Ok(0);
    }
    // Keep one consistent provider history per symbol: remove any remaining Yahoo rows
    // (such as a newer tail bar beyond Stooq's latest date) and invalidate Yahoo's sync
    // stamps so Yahoo performs a full 1y backfill once it recovers instead of resuming
    // incrementally from a lone tail bar.
    tx.execute(
        "DELETE FROM stock_daily WHERE symbol=?1 AND source!='stooq'",
        [symbol],
    )?;
    tx.execute(
        "DELETE FROM _sync WHERE resource IN (?1, ?2)",
        params![format!("yahoo/{symbol}"), format!("yahoo/{symbol}:ohlcv")],
    )?;
    let mut stmt = tx.prepare(
        "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,open,high,low,volume,source)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'stooq')
         ON CONFLICT(symbol,trade_date) DO UPDATE SET
           close=excluded.close, observed_at=excluded.observed_at,
           open=excluded.open, high=excluded.high, low=excluded.low,
           volume=excluded.volume, source='stooq'
         WHERE (close,open,high,low,volume,source) IS NOT (excluded.close,excluded.open,excluded.high,excluded.low,excluded.volume,'stooq')",
    )?;
    for (date, bar) in to_write {
        stmt.execute(params![
            symbol, date, bar.close, observed, bar.open, bar.high, bar.low, bar.volume,
        ])?;
        written += 1;
    }
    Ok(written)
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
    let today = Utc::now().date_naive();
    let since = today - Months::new(12);
    let (last_local, has_other_source): (Option<NaiveDate>, bool) = w.with(|c| {
        let last: Option<NaiveDate> = c.query_row(
            "SELECT MAX(trade_date) FROM stock_daily WHERE symbol=?1 AND source='stooq' AND trade_date>=?2",
            params![canonical_symbol, since],
            |r| r.get(0),
        )?;
        let other: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM stock_daily WHERE symbol=?1 AND source!='stooq')",
            [canonical_symbol],
            |r| r.get(0),
        )?;
        Ok((last, other))
    })?;
    if !stamp.fresh() || last_local.is_none() || has_other_source {
        let effective_last = if has_other_source { None } else { last_local };
        let Some((d1, d2)) = stooq_missing_window(effective_last, today) else {
            w.renew_stamp(&key, &stamp, CACHE_TTL)?;
            return sources.local_bars_for_source(canonical_symbol, since, Some("stooq"));
        };
        let url = build_stooq_url(remote_symbol, d1, d2);
        let cond_stamp = if effective_last.is_some() || has_other_source {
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
        let parsed = match text {
            Some(csv) => {
                let rows = parse_stooq_csv(canonical_symbol, &csv)?;
                sources.access(epoch)?;
                Some(rows)
            }
            None => None,
        };
        let recent_cutoff = (today - Months::new(24)).to_string();
        let sym_owned = canonical_symbol.to_owned();
        w.commit_sync(&key, &updated, parsed, move |tx, rows, observed| {
            persist_stooq_bars(tx, &sym_owned, &rows, &recent_cutoff, observed)?;
            Ok(())
        })
        .await?;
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

    #[test]
    fn stooq_fallback_invalidates_yahoo_tail_so_recovery_backfills_full_history() {
        let w = crate::warehouse::Warehouse::temporary();
        // Seed 4 cached Yahoo bars including a newest bar (2026-09-04) ahead of Stooq.
        w.with(|c| {
            for (d, close) in [
                ("2026-09-01", 100.0),
                ("2026-09-02", 102.0),
                ("2026-09-03", 104.0),
                ("2026-09-04", 106.0),
            ] {
                c.execute(
                    "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,open,high,low,volume,source)
                     VALUES('NVDA',?1,?2,'2026-09-04T21:00:00Z',?2,?2,?2,1000,'yahoo')",
                    params![d, close],
                )?;
            }
            crate::warehouse::Stamp {
                observed: "2026-09-04T21:00:00Z".into(),
                next_check: Utc::now().timestamp() + 3600,
                etag: None,
                modified: None,
            }
            .save(c, "yahoo/NVDA")
        })
        .unwrap();

        // Stooq fallback returns bars ending on 2026-09-03 (1 day behind Yahoo).
        let stooq_rows = parse_stooq_csv(
            "NVDA",
            "Date,Open,High,Low,Close,Volume\n2026-09-01,100,101,99,100.5,900\n2026-09-02,101,103,100,102.5,950\n2026-09-03,103,105,102,104.5,980\n",
        )
        .unwrap();
        w.with(|c| {
            let tx = c.transaction()?;
            let written = persist_stooq_bars(
                &tx,
                "NVDA",
                &stooq_rows,
                "2024-09-04",
                "2026-09-05T00:00:00Z",
            )?;
            assert_eq!(written, 3);
            tx.commit()
        })
        .unwrap();

        // No dangling Yahoo tail bar remains and Yahoo's sync stamp is cleared so recovery fetches range=1y.
        let (yahoo_last, total_rows): (Option<String>, i64) = w
            .with(|c| {
                let last = c.query_row(
                    "SELECT MAX(trade_date) FROM stock_daily WHERE symbol='NVDA' AND source='yahoo'",
                    [],
                    |r| r.get(0),
                )?;
                let count = c.query_row(
                    "SELECT COUNT(*) FROM stock_daily WHERE symbol='NVDA' AND source='stooq'",
                    [],
                    |r| r.get(0),
                )?;
                Ok((last, count))
            })
            .unwrap();
        assert_eq!(yahoo_last, None);
        assert_eq!(total_rows, 3);
        assert!(w.stamp("yahoo/NVDA").unwrap().observed.is_empty());
    }
}
