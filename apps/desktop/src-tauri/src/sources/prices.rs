use super::*;
use crate::warehouse::Stamp;
use chrono::{Datelike, Days, Months, NaiveDate, Weekday};
use rusqlite::params;

const HOST: &str = "query1.finance.yahoo.com";
fn next_weekday(mut d: NaiveDate) -> NaiveDate {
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
    now.timestamp() + 3600
}

impl Sources {
    pub(crate) fn validated_symbol(symbol: String) -> Result<String> {
        SingleStock {
            symbol,
            days: Period::default(),
        }
        .parameters()
        .map(|p| p.0)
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
        let url =
            format!("https://{HOST}/v8/finance/chart/{symbol}?{range}&interval=1d&events=splits");
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("Mozilla/5.0 traday")
            .build()
            .map_err(|_| "无法创建行情连接")?;
        let (data, stamp) = self
            .download(
                epoch,
                HOST,
                client.get(url),
                &Stamp::default(),
                3600,
                2_000_000,
            )
            .await
            .map_err(|e| {
                if e.contains("HTTP 404") {
                    format!("未找到 {symbol} 的日线，请检查美股代码")
                } else {
                    format!("Yahoo Finance · {e}")
                }
            })?;
        Ok((data.ok_or("缺少行情")?, stamp))
    }
    pub(super) async fn sync_history(&self, symbol: &str, epoch: u64) -> Result<History> {
        let w = &self.warehouse;
        let key = format!("yahoo/{symbol}");
        let _lock = w.lock(&key).await;
        let now = Utc::now();
        let since = now.date_naive() - Months::new(12);
        let last: Option<NaiveDate> = w.with(|c| {
            c.query_row(
                "SELECT MAX(trade_date) FROM stock_daily WHERE symbol=?1",
                [symbol],
                |r| r.get(0),
            )
        })?;
        if last.is_none() || !w.stamp(&key)?.fresh() {
            let start = last.map(|d| next_weekday(d + Days::new(1)));
            // A manual clock change or an expired cursor cannot produce an
            // inverted date range during a weekend or before a session closes.
            if start.is_some_and(|day| day > now.date_naive()) {
                return self.local_bars(symbol, since);
            }
            let (mut data, mut stamp) = self.bars(symbol, start, epoch).await?;
            let splits = &data["chart"]["result"][0]["events"]["splits"];
            // A split can reprice earlier bars. Revalidate the full supported window.
            if start.is_some() && splits.as_object().is_some_and(|s| !s.is_empty()) {
                (data, stamp) = self.bars(symbol, None, epoch).await?;
            }
            let bars = if last.is_some()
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
            w.with(|c| {
                let tx = c.transaction()?;
                {
                    let mut insert = tx.prepare(
                        "INSERT INTO stock_daily VALUES(?1,?2,?3,?4)
                         ON CONFLICT(symbol,trade_date) DO UPDATE SET
                           close=excluded.close, observed_at=excluded.observed_at
                         WHERE close!=excluded.close",
                    )?;
                    for (date, price) in bars {
                        insert.execute(params![symbol, date, price, stamp.observed])?;
                    }
                }
                stamp.save(&tx, &key)?;
                tx.commit()
            })?;
        }
        self.local_bars(symbol, since)
    }
    pub(super) fn local_bars(&self, symbol: &str, since: NaiveDate) -> Result<History> {
        self.warehouse.with(|c| {
            let mut stmt = c.prepare(
                "SELECT trade_date,close FROM stock_daily
                 WHERE symbol=?1 AND trade_date>=?2 ORDER BY trade_date",
            )?;
            let rows =
                stmt.query_map(params![symbol, since], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect()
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
}
