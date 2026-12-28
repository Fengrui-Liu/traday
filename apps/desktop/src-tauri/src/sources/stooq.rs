//! Stooq keyless global daily OHLCV CSV provider (writes into unified stock_daily with source='stooq').
//! Exposed as a toggleable provider in Settings without duplicating AI-facing price tools.
use super::*;
use chrono::{Months, NaiveDate};
use rusqlite::params;

const HOST: &str = "stooq.com";
const CACHE_TTL: i64 = 21_600; // 6 hours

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
    let since = Utc::now().date_naive() - Months::new(12);
    let has_stooq_rows: bool = w.with(|c| {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM stock_daily WHERE symbol=?1 AND source='stooq' AND trade_date>=?2)",
            params![canonical_symbol, since],
            |r| r.get(0),
        )
    })?;
    if !stamp.fresh() || !has_stooq_rows {
        let query_sym = remote_symbol.to_ascii_lowercase().replace('^', "%5E");
        let url = format!("https://{HOST}/q/d/l/?s={query_sym}&i=d");
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("traday-desktop/0.1")
            .build()
            .map_err(|_| "无法创建 Stooq 连接")?;
        let (text, updated) = sources
            .download_text(epoch, HOST, client.get(url), &stamp, CACHE_TTL, 8_000_000)
            .await
            .map_err(|e| format!("Stooq · {canonical_symbol} · {e}"))?;
        if let Some(csv) = text {
            let parsed = parse_stooq_csv(canonical_symbol, &csv)?;
            let recent_cutoff = (Utc::now().date_naive() - Months::new(24)).to_string();
            sources.access(epoch)?;
            w.with(|c| {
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
                            canonical_symbol,
                            date,
                            bar.close,
                            updated.observed,
                            bar.open,
                            bar.high,
                            bar.low,
                            bar.volume,
                        ])?;
                    }
                }
                updated.save(&tx, &key)?;
                tx.commit()
            })?;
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
}
