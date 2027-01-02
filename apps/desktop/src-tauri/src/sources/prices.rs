use super::*;
use crate::warehouse::Stamp;
use chrono::{Datelike, Days, Months, NaiveDate, Weekday};
use rusqlite::{params, OptionalExtension};

const HOST: &str = "query1.finance.yahoo.com";

pub(crate) const YAHOO_INDICES: [&str; 12] = [
    "^VIX", "^TNX", "^IRX", "^FVX", "^TYX", "^GSPC", "^NDX", "^DJI", "^IXIC", "^RUT", "^SOX",
    "DX-Y.NYB",
];

const STOOQ_INDICES: [&str; 10] = [
    "^HSI",
    "^NKX",
    "^DAX",
    "^UKX",
    "^CAC",
    "^KOSPI",
    "^TWSE",
    "^SHC",
    "^SMI",
    "^STOXX50E",
];

const STOOQ_SPOT: [&str; 11] = [
    "XAUUSD", "XAGUSD", "EURUSD", "USDJPY", "GBPUSD", "USDCNY", "USDCHF", "AUDUSD", "USDCAD",
    "EURGBP", "EURJPY",
];

const STOOQ_EXCHANGES: [&str; 17] = [
    "HK", "JP", "UK", "DE", "FR", "NL", "IT", "ES", "CH", "SE", "PL", "HU", "CA", "AU", "SG", "KR",
    "TW",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarketRoute {
    /// US equities, ETFs, or Yahoo-allowlisted indices (primary: Yahoo, optional fallback: Stooq).
    Yahoo,
    /// Global equities (.HK/.JP/.UK/.DE/etc.), global indices (^HSI/^NKX/^DAX), commodities & FX (XAUUSD/CL.F).
    Stooq,
}

pub(crate) fn is_yahoo_index(symbol: &str) -> bool {
    YAHOO_INDICES.contains(&symbol)
}

fn is_plain_us_ticker(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 15
        && s.as_bytes()[0].is_ascii_uppercase()
        && s.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
}

/// Validate and normalize any supported ticker, returning its canonical symbol and primary route.
/// Normalizes `.US` (e.g. `NVDA.US` -> `NVDA`), `^SPX` -> `^GSPC`, and US share classes (`BRK.B` -> `BRK-B`)
/// so `stock_daily` never splits one asset across duplicate symbol keys.
pub(crate) fn classify_market_symbol(raw: &str) -> Result<(String, MarketRoute)> {
    let s = raw.trim().to_ascii_uppercase();
    if s.is_empty() || s.len() > 20 || s.contains("..") {
        return Err("请提供有效的股票、指数或商品代码（示例：NVDA、^VIX、^GSPC、0700.HK、7203.JP、XAUUSD、CL.F）".into());
    }
    if s == "^SPX" {
        return Ok(("^GSPC".into(), MarketRoute::Yahoo));
    }
    if is_yahoo_index(&s) {
        return Ok((s, MarketRoute::Yahoo));
    }
    if STOOQ_INDICES.contains(&s.as_str()) || STOOQ_SPOT.contains(&s.as_str()) {
        return Ok((s, MarketRoute::Stooq));
    }
    if let Some((base, suffix)) = s.split_once('.') {
        if suffix.is_empty() || suffix.contains('.') {
            return Err("请提供有效的股票、指数或商品代码（示例：NVDA、BRK-B、0700.HK、7203.JP、XAUUSD、CL.F）".into());
        }
        if suffix == "US" && is_plain_us_ticker(base) {
            return Ok((base.to_owned(), MarketRoute::Yahoo));
        }
        if suffix == "F"
            && (1..=4).contains(&base.len())
            && base.bytes().all(|b| b.is_ascii_uppercase())
        {
            return Ok((s, MarketRoute::Stooq));
        }
        if matches!(suffix, "A" | "B" | "C" | "D")
            && (1..=5).contains(&base.len())
            && base.bytes().all(|b| b.is_ascii_uppercase())
        {
            return Ok((format!("{base}-{suffix}"), MarketRoute::Yahoo));
        }
        if STOOQ_EXCHANGES.contains(&suffix)
            && (1..=10).contains(&base.len())
            && base.as_bytes()[0].is_ascii_alphanumeric()
            && base.split('-').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            })
        {
            return Ok((s, MarketRoute::Stooq));
        }
        return Err(
            "请提供有效的股票、指数或商品代码（示例：NVDA、BRK-B、0700.HK、7203.JP、XAUUSD、CL.F）"
                .into(),
        );
    }
    if is_plain_us_ticker(&s) {
        return Ok((s, MarketRoute::Yahoo));
    }
    Err("请提供有效的股票、指数或商品代码（示例：NVDA、^VIX、^GSPC、0700.HK、7203.JP、XAUUSD、CL.F）".into())
}

/// Infers `(market, currency)` for portfolio policy evaluation in a single pass.
/// Preserves `.SS`/`.SZ`/`.CN` inference (without adding them to the live price routing whitelist),
/// keeps indices currency-less, and handles `BRK.B`, `.US`, futures (`.F`), and FX/spot symbols.
pub(crate) fn infer_symbol_market_and_currency(
    symbol: &str,
) -> (Option<&'static str>, Option<&'static str>) {
    let s = symbol.trim().to_ascii_uppercase();
    if s.is_empty() || s.len() > 20 || s.contains("..") {
        return (None, None);
    }
    if s == "^SPX" || is_yahoo_index(&s) {
        return (Some("US"), None);
    }
    if STOOQ_INDICES.contains(&s.as_str()) {
        let market = match s.as_str() {
            "^HSI" => Some("HK"),
            "^NKX" => Some("JP"),
            "^SHC" => Some("CN"),
            "^DAX" | "^UKX" | "^CAC" | "^SMI" | "^STOXX50E" => Some("EU"),
            "^KOSPI" | "^TWSE" => Some("GLOBAL"),
            _ => None,
        };
        return (market, None);
    }
    if STOOQ_SPOT.contains(&s.as_str()) {
        return (Some("GLOBAL"), Some(symbol_currency(&s)));
    }
    if let Some((base, suffix)) = s.split_once('.') {
        if base.is_empty() || suffix.is_empty() || suffix.contains('.') {
            return (None, None);
        }
        if suffix == "US" && is_plain_us_ticker(base) {
            return (Some("US"), Some("USD"));
        }
        if matches!(suffix, "A" | "B" | "C" | "D")
            && (1..=5).contains(&base.len())
            && base.bytes().all(|b| b.is_ascii_uppercase())
        {
            return (Some("US"), Some("USD"));
        }
        if suffix == "F"
            && (1..=4).contains(&base.len())
            && base.bytes().all(|b| b.is_ascii_uppercase())
        {
            return (Some("GLOBAL"), Some("USD"));
        }
        let valid_ext_base = (1..=10).contains(&base.len())
            && base.as_bytes()[0].is_ascii_alphanumeric()
            && base.split('-').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            });
        if !valid_ext_base {
            return (None, None);
        }
        return match suffix {
            "HK" => (Some("HK"), Some("HKD")),
            "CN" | "SS" | "SZ" => (Some("CN"), Some("CNY")),
            "SG" => (Some("SG"), Some("SGD")),
            "JP" => (Some("JP"), Some("JPY")),
            "UK" => (Some("EU"), Some("GBP")),
            "DE" | "FR" | "NL" | "IT" | "ES" => (Some("EU"), Some("EUR")),
            "CH" => (Some("EU"), Some("CHF")),
            "SE" => (Some("EU"), Some("SEK")),
            "PL" => (Some("EU"), Some("PLN")),
            "HU" => (Some("EU"), Some("HUF")),
            "CA" => (Some("GLOBAL"), Some("CAD")),
            "AU" => (Some("GLOBAL"), Some("AUD")),
            "KR" => (Some("GLOBAL"), Some("KRW")),
            "TW" => (Some("GLOBAL"), Some("TWD")),
            _ => (None, None),
        };
    }
    if is_plain_us_ticker(&s) {
        (Some("US"), Some("USD"))
    } else {
        (None, None)
    }
}

pub(crate) fn symbol_currency(symbol: &str) -> &'static str {
    if symbol.starts_with('^') || symbol == "DX-Y.NYB" {
        return "";
    }
    if let Some((_, suffix)) = symbol.rsplit_once('.') {
        return match suffix {
            "HK" => "HKD",
            "JP" => "JPY",
            "UK" => "GBP",
            "DE" | "FR" | "NL" | "IT" | "ES" => "EUR",
            "CH" => "CHF",
            "SE" => "SEK",
            "PL" => "PLN",
            "HU" => "HUF",
            "CA" => "CAD",
            "AU" => "AUD",
            "SG" => "SGD",
            "KR" => "KRW",
            "TW" => "TWD",
            "F" => "USD",
            _ => "USD",
        };
    }
    match symbol {
        "USDJPY" | "EURJPY" => "JPY",
        "USDCNY" => "CNY",
        "USDCHF" => "CHF",
        "USDCAD" => "CAD",
        "EURGBP" => "GBP",
        _ => "USD",
    }
}

pub(super) fn next_weekday(mut d: NaiveDate) -> NaiveDate {
    while matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
        d = d + Days::new(1)
    }
    d
}
// Normal US close plus publication time. Prefer the actual session end supplied
// by Yahoo for the current session (including early closes).
fn close_at(day: NaiveDate) -> i64 {
    let start = NaiveDate::from_weekday_of_month_opt(day.year(), 3, Weekday::Sun, 2).unwrap();
    let end = NaiveDate::from_weekday_of_month_opt(day.year(), 11, Weekday::Sun, 1).unwrap();
    day.and_hms_opt(if (start..end).contains(&day) { 20 } else { 21 }, 10, 0)
        .unwrap()
        .and_utc()
        .timestamp()
}
fn next_poll(data: &Value, last: NaiveDate, now: chrono::DateTime<Utc>) -> i64 {
    let next = next_weekday(last + Days::new(1));
    let session = data["chart"]["result"][0]["meta"]["currentTradingPeriod"]["regular"]["end"]
        .as_i64()
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0));
    if let Some(end) =
        session.filter(|end| end.date_naive() == next && end.timestamp() + 600 > now.timestamp())
    {
        return end.timestamp() + 600;
    }
    let due = close_at(next);
    if due > now.timestamp() {
        return due;
    }
    let today = next_weekday(now.date_naive());
    if today != now.date_naive() {
        return close_at(today);
    }
    // No new bars on a holiday, delayed release or trading halt.
    now.timestamp() + 7200
}

fn url_encode_symbol(symbol: &str) -> String {
    symbol.replace('^', "%5E")
}

fn yahoo_sync_state(
    w: &crate::warehouse::Warehouse,
    symbol: &str,
    since: NaiveDate,
) -> Result<(Option<NaiveDate>, bool, bool)> {
    w.with(|c| {
        let last: Option<NaiveDate> = c.query_row(
            "SELECT MAX(trade_date) FROM stock_daily WHERE symbol=?1 AND source='yahoo'",
            [symbol],
            |r| r.get(0),
        )?;
        let missing_ohlcv: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM stock_daily WHERE symbol=?1 AND source='yahoo' AND trade_date>=?2 AND open IS NULL)",
            params![symbol, since],
            |r| r.get(0),
        )?;
        let has_other_source: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM stock_daily WHERE symbol=?1 AND source!='yahoo')",
            [symbol],
            |r| r.get(0),
        )?;
        Ok((last, missing_ohlcv, has_other_source))
    })
}

fn yahoo_start_date(
    last: Option<NaiveDate>,
    needs_backfill: bool,
    has_other_source: bool,
) -> Option<NaiveDate> {
    if needs_backfill || has_other_source {
        None
    } else {
        last.map(|d| next_weekday(d + Days::new(1)))
    }
}

impl Sources {
    pub(crate) fn validated_symbol(symbol: String) -> Result<String> {
        classify_market_symbol(&symbol).map(|(sym, _)| sym)
    }
    pub(crate) fn canonical_symbol(raw: &str) -> String {
        Self::validated_symbol(raw.to_owned()).unwrap_or_else(|_| raw.trim().to_ascii_uppercase())
    }
    pub(crate) fn validated_equity_symbol(symbol: String) -> Result<String> {
        let (sym, route) = classify_market_symbol(&symbol)?;
        if route != MarketRoute::Yahoo || is_yahoo_index(&sym) {
            return Err("请提供美股股票或 ETF 代码（不支持市场指数或非美代码）".into());
        }
        Ok(sym)
    }
    async fn bars(
        &self,
        symbol: &str,
        start: Option<NaiveDate>,
        epoch: u64,
    ) -> Result<(Value, Stamp)> {
        let range = match start {
            None => "range=1y".to_string(),
            Some(day) => format!(
                "period1={}&period2={}",
                day.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp(),
                Utc::now().timestamp()
            ),
        };
        let encoded = url_encode_symbol(symbol);
        let url =
            format!("https://{HOST}/v8/finance/chart/{encoded}?{range}&interval=1d&events=splits");
        let (data, stamp) = self
            .download(
                epoch,
                HOST,
                self.http_yahoo.get(url),
                &Stamp::default(),
                3600,
                2_000_000,
            )
            .await
            .map_err(|e| {
                if e.contains("HTTP 404") {
                    format!("未找到 {symbol} 的日线，请检查美股或指数代码")
                } else {
                    format!("Yahoo Finance · {e}")
                }
            })?;
        Ok((data.ok_or("缺少行情")?, stamp))
    }

    pub(super) async fn sync_history(&self, symbol: &str, epoch: u64) -> Result<History> {
        let (canonical, route) = classify_market_symbol(symbol)?;
        match route {
            MarketRoute::Stooq => {
                if !self.source_enabled("stooq", epoch)? {
                    return Err("Stooq 数据源未启用，无法查询非美股票或大宗商品（请在连接管理中启用 Stooq）".into());
                }
                stooq::sync_into_stock_daily(self, &canonical, &canonical, epoch).await
            }
            MarketRoute::Yahoo => {
                let yahoo_enabled = self.source_enabled("yahoo", epoch)?;
                let stooq_enabled = self.source_enabled("stooq", epoch)?;
                if yahoo_enabled {
                    // If Yahoo is cooling down after a failure/429 and Stooq already has a fresh
                    // fallback copy, serve Stooq directly instead of waiting on Yahoo again.
                    if stooq_enabled && self.warehouse.in_backoff(HOST) {
                        if let Some(fallback_sym) = stooq::fallback_symbol(&canonical) {
                            let stooq_fresh = self
                                .warehouse
                                .stamp(&format!("stooq/{canonical}"))
                                .is_ok_and(|s| s.fresh());
                            if stooq_fresh {
                                if let Ok(hist) = stooq::sync_into_stock_daily(
                                    self,
                                    &canonical,
                                    &fallback_sym,
                                    epoch,
                                )
                                .await
                                {
                                    return Ok(hist);
                                }
                            }
                        }
                    }
                    match self.sync_yahoo_history(&canonical, epoch).await {
                        Ok(hist) => Ok(hist),
                        Err(yahoo_err) => {
                            if self.source_enabled("stooq", epoch).unwrap_or(false) {
                                if let Some(fallback_sym) = stooq::fallback_symbol(&canonical) {
                                    if let Ok(hist) = stooq::sync_into_stock_daily(
                                        self,
                                        &canonical,
                                        &fallback_sym,
                                        epoch,
                                    )
                                    .await
                                    {
                                        return Ok(hist);
                                    }
                                }
                            }
                            Err(yahoo_err)
                        }
                    }
                } else if stooq_enabled {
                    let Some(fallback_sym) = stooq::fallback_symbol(&canonical) else {
                        return Err(format!(
                            "Yahoo Finance 数据源未启用，且 Stooq 不支持 {canonical} 的日线行情"
                        ));
                    };
                    stooq::sync_into_stock_daily(self, &canonical, &fallback_sym, epoch).await
                } else {
                    Err("Yahoo Finance 与 Stooq 行情数据源均未启用".into())
                }
            }
        }
    }

    async fn sync_yahoo_history(&self, symbol: &str, epoch: u64) -> Result<History> {
        let w = &self.warehouse;
        let key = format!("yahoo/{symbol}");
        let backfill_key = format!("yahoo/{symbol}:ohlcv");
        let _lock = w.lock(&key).await;
        let now = Utc::now();
        let since = now.date_naive() - Months::new(12);
        let (last, missing_ohlcv, has_other_source) = yahoo_sync_state(w, symbol, since)?;
        let needs_backfill = last.is_some()
            && (has_other_source || (missing_ohlcv && w.stamp(&backfill_key)?.observed.is_empty()));
        if last.is_none() || needs_backfill || has_other_source || !w.stamp(&key)?.fresh() {
            let start = yahoo_start_date(last, needs_backfill, has_other_source);
            // A manual clock change or an expired cursor cannot produce an inverted
            // range during a weekend or before the current US session could close
            // (even an early close is at 1pm ET = ~3h before normal close_at).
            if let Some(day) = start.filter(|&day| {
                day > now.date_naive()
                    || (day == now.date_naive() && now.timestamp() < close_at(day) - 4 * 3600)
            }) {
                let next_due = if day > now.date_naive() {
                    close_at(day)
                } else {
                    (close_at(day) - 3 * 3600).max(now.timestamp() + 600)
                };
                let mut current_stamp = w.stamp(&key)?;
                if current_stamp.observed.is_empty() {
                    current_stamp.observed = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
                }
                current_stamp.next_check = next_due;
                w.with(|c| current_stamp.save(c, &key))?;
                return self.local_bars_for_source(symbol, since, Some("yahoo"));
            }
            let (mut data, mut stamp) = self.bars(symbol, start, epoch).await?;
            let splits = &data["chart"]["result"][0]["events"]["splits"];
            // A split can reprice earlier bars. Revalidate the full supported window.
            if start.is_some() && splits.as_object().is_some_and(|s| !s.is_empty()) {
                (data, stamp) = self.bars(symbol, None, epoch).await?;
            }
            let bars = if last.is_some()
                && !needs_backfill
                && !has_other_source
                && data["chart"]["result"][0]["meta"]["symbol"] == symbol
                && data["chart"]["result"][0]["timestamp"].is_null()
            {
                History::new()
            } else {
                parse_yahoo(symbol, &data, now)?
            };
            let newest = bars
                .last_key_value()
                .and_then(|(d, _)| d.parse().ok())
                .or(last)
                .ok_or("缺少已收盘日线")?;
            stamp.next_check = next_poll(&data, newest, now);
            self.access(epoch)?;
            let sym_owned = symbol.to_owned();
            let key_owned = key.clone();
            let backfill_owned = backfill_key.clone();
            let mark_backfill = needs_backfill || start.is_none();
            let replace_other_source = start.is_none() && !bars.is_empty();
            w.with_blocking(move |c| {
                let tx = c.transaction()?;
                if replace_other_source {
                    tx.execute(
                        "DELETE FROM stock_daily WHERE symbol=?1 AND source!='yahoo'",
                        [&sym_owned],
                    )?;
                    tx.execute(
                        "DELETE FROM _sync WHERE resource=?1",
                        [format!("stooq/{sym_owned}")],
                    )?;
                }
                {
                    let mut insert = tx.prepare(
                        "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,open,high,low,volume,source)
                         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'yahoo')
                         ON CONFLICT(symbol,trade_date) DO UPDATE SET
                           close=excluded.close,
                           observed_at=excluded.observed_at,
                           open=excluded.open,
                           high=excluded.high,
                           low=excluded.low,
                           volume=excluded.volume,
                           source='yahoo'
                         WHERE (close,open,high,low,volume,source) IS NOT (excluded.close,excluded.open,excluded.high,excluded.low,excluded.volume,'yahoo')",
                    )?;
                    for (date, bar) in bars {
                        insert.execute(params![
                            &sym_owned,
                            date,
                            bar.close,
                            &stamp.observed,
                            bar.open,
                            bar.high,
                            bar.low,
                            bar.volume
                        ])?;
                    }
                }
                stamp.save(&tx, &key_owned)?;
                if mark_backfill {
                    let marker = Stamp {
                        observed: stamp.observed.clone(),
                        next_check: i64::MAX / 2,
                        ..Default::default()
                    };
                    marker.save(&tx, &backfill_owned)?;
                }
                tx.commit()
            })
            .await?;
        }
        self.local_bars_for_source(symbol, since, Some("yahoo"))
    }

    pub(crate) fn provider_for_symbol(&self, symbol: &str) -> &'static str {
        let stored: Option<String> = self
            .warehouse
            .with(|c| {
                c.query_row(
                    "SELECT source FROM stock_daily WHERE symbol=?1 ORDER BY trade_date DESC LIMIT 1",
                    [symbol],
                    |r| r.get(0),
                )
                .optional()
            })
            .ok()
            .flatten();
        match stored.as_deref() {
            Some("stooq") => "Stooq",
            Some("yahoo") => "Yahoo Finance",
            _ => match classify_market_symbol(symbol) {
                Ok((_, MarketRoute::Stooq)) => "Stooq",
                _ => "Yahoo Finance",
            },
        }
    }

    pub(super) fn local_bars(&self, symbol: &str, since: NaiveDate) -> Result<History> {
        self.local_bars_for_source(symbol, since, None)
    }

    pub(super) fn local_bars_for_sources(
        &self,
        symbol: &str,
        since: NaiveDate,
        allowed: &[&str],
    ) -> Result<History> {
        let allow_yahoo = i64::from(allowed.contains(&"yahoo"));
        let allow_stooq = i64::from(allowed.contains(&"stooq"));
        if allow_yahoo == 0 && allow_stooq == 0 {
            return Ok(History::new());
        }
        self.warehouse.with(|c| {
            let mut stmt = c.prepare(
                "SELECT trade_date,open,high,low,close,volume FROM stock_daily
                 WHERE symbol=?1 AND trade_date>=?2
                   AND ((?3 = 1 AND source = 'yahoo') OR (?4 = 1 AND source = 'stooq'))
                 ORDER BY trade_date",
            )?;
            let rows = stmt.query_map(params![symbol, since, allow_yahoo, allow_stooq], |row| {
                Ok((
                    row.get(0)?,
                    Bar {
                        open: row.get(1)?,
                        high: row.get(2)?,
                        low: row.get(3)?,
                        close: row.get(4)?,
                        volume: row.get(5)?,
                    },
                ))
            })?;
            rows.collect()
        })
    }

    pub(super) fn local_bars_for_source(
        &self,
        symbol: &str,
        since: NaiveDate,
        source: Option<&str>,
    ) -> Result<History> {
        self.warehouse.with(|c| {
            let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(String, Bar)> {
                Ok((
                    row.get(0)?,
                    Bar {
                        open: row.get(1)?,
                        high: row.get(2)?,
                        low: row.get(3)?,
                        close: row.get(4)?,
                        volume: row.get(5)?,
                    },
                ))
            };
            if let Some(src) = source {
                let mut stmt = c.prepare(
                    "SELECT trade_date,open,high,low,close,volume FROM stock_daily
                     WHERE symbol=?1 AND trade_date>=?2 AND source=?3 ORDER BY trade_date",
                )?;
                let rows = stmt.query_map(params![symbol, since, src], map_row)?;
                rows.collect()
            } else {
                let mut stmt = c.prepare(
                    "SELECT trade_date,open,high,low,close,volume FROM stock_daily
                     WHERE symbol=?1 AND trade_date>=?2 ORDER BY trade_date",
                )?;
                let rows = stmt.query_map(params![symbol, since], map_row)?;
                rows.collect()
            }
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skip_weekend() {
        let friday = "2026-05-15".parse().unwrap();
        let monday = "2026-05-18T20:10:00Z"
            .parse::<chrono::DateTime<Utc>>()
            .unwrap();
        assert_eq!(
            next_poll(&Value::Null, friday, monday - chrono::TimeDelta::days(1)),
            monday.timestamp()
        );
    }

    #[test]
    fn classifies_and_normalizes_us_global_indices_and_commodities() {
        assert_eq!(
            classify_market_symbol("nvda").unwrap(),
            ("NVDA".into(), MarketRoute::Yahoo)
        );
        // Normalizes .US and ^SPX so stock_daily never creates duplicate keys
        assert_eq!(
            classify_market_symbol("nvda.us").unwrap(),
            ("NVDA".into(), MarketRoute::Yahoo)
        );
        assert_eq!(
            classify_market_symbol("^spx").unwrap(),
            ("^GSPC".into(), MarketRoute::Yahoo)
        );
        assert_eq!(
            classify_market_symbol("brk.b").unwrap(),
            ("BRK-B".into(), MarketRoute::Yahoo)
        );
        assert_eq!(
            classify_market_symbol("^vix").unwrap(),
            ("^VIX".into(), MarketRoute::Yahoo)
        );
        // Global equities, global indices, commodities & FX route to Stooq
        assert_eq!(
            classify_market_symbol("0700.hk").unwrap(),
            ("0700.HK".into(), MarketRoute::Stooq)
        );
        assert_eq!(
            classify_market_symbol("7203.jp").unwrap(),
            ("7203.JP".into(), MarketRoute::Stooq)
        );
        assert_eq!(
            classify_market_symbol("xauusd").unwrap(),
            ("XAUUSD".into(), MarketRoute::Stooq)
        );
        assert_eq!(
            classify_market_symbol("cl.f").unwrap(),
            ("CL.F".into(), MarketRoute::Stooq)
        );
        assert_eq!(
            classify_market_symbol("^hsi").unwrap(),
            ("^HSI".into(), MarketRoute::Stooq)
        );
        assert_eq!(symbol_currency("0700.HK"), "HKD");
        assert_eq!(symbol_currency("7203.JP"), "JPY");
        assert_eq!(symbol_currency("^GSPC"), "");
        assert_eq!(symbol_currency("NVDA"), "USD");

        for bad in ["foo?x=1", "./NFLX", "../etc", "a/b", "0700.ZZ", "123"] {
            assert!(classify_market_symbol(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn infers_market_and_currency_consistently_across_asset_classes() {
        // .SS / .SZ / .CN are inferred for portfolio policy evaluation without entering the routing whitelist.
        for cn in ["600519.ss", "000858.SZ", "601318.cn"] {
            assert_eq!(
                infer_symbol_market_and_currency(cn),
                (Some("CN"), Some("CNY")),
                "{cn}"
            );
            assert!(classify_market_symbol(cn).is_err(), "{cn}");
        }
        // Indices infer market only (never currency).
        for (sym, market) in [
            ("^GSPC", "US"),
            ("^spx", "US"),
            ("DX-Y.NYB", "US"),
            ("^HSI", "HK"),
            ("^NKX", "JP"),
            ("^SHC", "CN"),
            ("^DAX", "EU"),
            ("^TWSE", "GLOBAL"),
        ] {
            assert_eq!(
                infer_symbol_market_and_currency(sym),
                (Some(market), None),
                "{sym}"
            );
        }
        // US equities, share classes, .US alias, futures, FX/spot, and global exchanges.
        for (sym, expected) in [
            ("NVDA", (Some("US"), Some("USD"))),
            ("nvda.us", (Some("US"), Some("USD"))),
            ("brk.b", (Some("US"), Some("USD"))),
            ("CL.F", (Some("GLOBAL"), Some("USD"))),
            ("USDJPY", (Some("GLOBAL"), Some("JPY"))),
            ("EURGBP", (Some("GLOBAL"), Some("GBP"))),
            ("XAUUSD", (Some("GLOBAL"), Some("USD"))),
            ("0700.HK", (Some("HK"), Some("HKD"))),
            ("7203.JP", (Some("JP"), Some("JPY"))),
            ("AZN.UK", (Some("EU"), Some("GBP"))),
            ("SAP.DE", (Some("EU"), Some("EUR"))),
            ("D05.SG", (Some("SG"), Some("SGD"))),
            ("RY.CA", (Some("GLOBAL"), Some("CAD"))),
        ] {
            assert_eq!(infer_symbol_market_and_currency(sym), expected, "{sym}");
        }
        for bad in [
            "", "../etc", "0700.ZZ", "123", "^UNKNOWN", "^FOO.HK", "A..B",
        ] {
            assert_eq!(infer_symbol_market_and_currency(bad), (None, None), "{bad}");
        }
    }

    #[test]
    fn mixed_stooq_and_yahoo_rows_force_full_yahoo_backfill() {
        let w = crate::warehouse::Warehouse::temporary();
        w.with(|c| {
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,open,high,low,volume,source)
                 VALUES('NVDA','2026-09-01',100.0,'2026-09-01T00:00:00Z',100.0,101.0,99.0,1000,'stooq'),
                       ('NVDA','2026-09-04',106.0,'2026-09-04T00:00:00Z',105.0,107.0,104.0,1200,'yahoo')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        let since = NaiveDate::from_ymd_opt(2025, 9, 4).unwrap();
        let (last, missing_ohlcv, has_other_source) = yahoo_sync_state(&w, "NVDA", since).unwrap();
        assert_eq!(last, Some(NaiveDate::from_ymd_opt(2026, 9, 4).unwrap()));
        assert!(!missing_ohlcv);
        assert!(has_other_source);
        // Even with a cached Yahoo tail bar, mixed provider rows force start=None (full 1y backfill).
        assert_eq!(yahoo_start_date(last, true, has_other_source), None);
        assert_eq!(yahoo_start_date(last, false, has_other_source), None);
        // Pure Yahoo history resumes incrementally from the next trading day.
        assert_eq!(
            yahoo_start_date(last, false, false),
            Some(NaiveDate::from_ymd_opt(2026, 9, 7).unwrap())
        );
    }
}
