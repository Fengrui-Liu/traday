//! Deterministic market calendar and US Eastern (`America/New_York`) trading-date helpers.
//!
//! Design invariants:
//! - Never silently extrapolate trading days beyond the verified NYSE holiday table.
//! - Realization maturity checks use US Eastern date rather than UTC midnight.
use chrono::{
    DateTime, Datelike, Days, Duration, NaiveDate, NaiveDateTime, NaiveTime, Utc, Weekday,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const NYSE_CALENDAR_VERSION: &str = "NYSE-2026-2028";
pub const NYSE_CALENDAR_START: &str = "2026-01-01";
pub const NYSE_CALENDAR_END: &str = "2028-12-31";

/// Published NYSE full-day closures (early-close sessions still count as one trading day).
/// Source: https://www.nyse.com/trade/hours-calendars (2026–2028 table).
const NYSE_CLOSURES: &[&str] = &[
    "2026-01-01",
    "2026-01-19",
    "2026-02-16",
    "2026-04-03",
    "2026-05-25",
    "2026-06-19",
    "2026-07-03",
    "2026-09-07",
    "2026-11-26",
    "2026-12-25",
    "2027-01-01",
    "2027-01-18",
    "2027-02-15",
    "2027-03-26",
    "2027-05-31",
    "2027-06-18",
    "2027-07-05",
    "2027-09-06",
    "2027-11-25",
    "2027-12-24",
    "2028-01-17",
    "2028-02-21",
    "2028-04-14",
    "2028-05-29",
    "2028-06-19",
    "2028-07-04",
    "2028-09-04",
    "2028-11-23",
    "2028-12-25",
];

#[derive(
    Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq, ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum HorizonUnit {
    #[default]
    CalendarDays,
    UsTradingDays,
}

impl HorizonUnit {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CalendarDays => "calendar_days",
            Self::UsTradingDays => "us_trading_days",
        }
    }
}

fn is_nyse_closure(date: NaiveDate) -> bool {
    let iso = date.format("%Y-%m-%d").to_string();
    NYSE_CLOSURES.binary_search(&iso.as_str()).is_ok()
}

pub fn is_nyse_trading_day(date: NaiveDate) -> bool {
    !matches!(date.weekday(), Weekday::Sat | Weekday::Sun) && !is_nyse_closure(date)
}

/// Computes the `nth` (1-indexed) occurrence of `weekday` in `(year, month)`.
fn nth_weekday_of_month(year: i32, month: u32, weekday: Weekday, nth: u32) -> Option<NaiveDate> {
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    let offset = (weekday.num_days_from_monday() as i64
        - first.weekday().num_days_from_monday() as i64)
        .rem_euclid(7) as u64;
    first.checked_add_days(Days::new(offset + u64::from(nth.saturating_sub(1)) * 7))
}

/// Converts a UTC timestamp into its `America/New_York` civil date using US federal DST rules
/// (in effect since 2007: DST starts 2nd Sunday of March 02:00 EST = 07:00 UTC, ends 1st Sunday
/// of November 02:00 EDT = 06:00 UTC).
pub fn us_eastern_date_at(utc: DateTime<Utc>) -> NaiveDate {
    let year = utc.year();
    let dst_start = nth_weekday_of_month(year, 3, Weekday::Sun, 2)
        .and_then(|d| NaiveDateTime::new(d, NaiveTime::from_hms_opt(7, 0, 0)?).into());
    let dst_end = nth_weekday_of_month(year, 11, Weekday::Sun, 1)
        .and_then(|d| NaiveDateTime::new(d, NaiveTime::from_hms_opt(6, 0, 0)?).into());
    let is_dst = match (dst_start, dst_end) {
        (Some(start), Some(end)) => {
            let naive = utc.naive_utc();
            naive >= start && naive < end
        }
        _ => false,
    };
    let offset = Duration::hours(if is_dst { -4 } else { -5 });
    (utc + offset).date_naive()
}

pub fn us_eastern_today() -> String {
    us_eastern_date_at(Utc::now())
        .format("%Y-%m-%d")
        .to_string()
}

/// Advances `anchor_date` (day 0) by `days` according to `unit`, returning
/// `(target_date_iso, calendar_version)`.
///
/// Fails explicitly when `UsTradingDays` steps outside the verified `NYSE-2026-2028` calendar
/// instead of silently extrapolating weekdays.
pub fn resolve_horizon_date(
    anchor_date: &str,
    days: u16,
    unit: HorizonUnit,
) -> std::result::Result<(String, String), String> {
    if !(1..=1095).contains(&days) {
        return Err("error.journalHorizonRange".into());
    }
    let anchor = NaiveDate::parse_from_str(anchor_date.trim(), "%Y-%m-%d")
        .map_err(|_| "error.calendarInvalidAnchorDate".to_owned())?;
    match unit {
        HorizonUnit::CalendarDays => {
            let target = anchor
                .checked_add_days(Days::new(u64::from(days)))
                .ok_or_else(|| "error.journalHorizonRange".to_owned())?;
            Ok((target.format("%Y-%m-%d").to_string(), String::new()))
        }
        HorizonUnit::UsTradingDays => {
            let cal_start = NaiveDate::parse_from_str(NYSE_CALENDAR_START, "%Y-%m-%d").unwrap();
            let cal_end = NaiveDate::parse_from_str(NYSE_CALENDAR_END, "%Y-%m-%d").unwrap();
            if anchor < cal_start || anchor > cal_end {
                return Err("error.calendarRangeUnsupported".into());
            }
            let mut cursor = anchor;
            let mut remaining = days;
            while remaining > 0 {
                cursor = cursor
                    .checked_add_days(Days::new(1))
                    .ok_or_else(|| "error.calendarRangeUnsupported".to_owned())?;
                if cursor > cal_end {
                    return Err("error.calendarRangeUnsupported".into());
                }
                if is_nyse_trading_day(cursor) {
                    remaining -= 1;
                }
            }
            Ok((
                cursor.format("%Y-%m-%d").to_string(),
                NYSE_CALENDAR_VERSION.to_owned(),
            ))
        }
    }
}

/// Deterministic 128-bit FNV-1a hex fingerprint for staleness guards (zero external crypto crates).
pub fn fingerprint_hex(parts: &[&str]) -> String {
    const OFFSET: u128 = 0x6c62272e07bb014262b821756295c58d;
    const PRIME: u128 = 0x0000000001000000000000000000013b;
    let mut hash = OFFSET;
    for part in parts {
        for &b in part.as_bytes() {
            hash ^= u128::from(b);
            hash = hash.wrapping_mul(PRIME);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(PRIME);
    }
    format!("{hash:032x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn nyse_trading_days_skip_weekends_and_holidays() {
        // 2026-07-02 (Thu) + 1 trading day skips 2026-07-03 (Independence Day observed), Sat, Sun -> 2026-07-06 (Mon)
        let (target, version) =
            resolve_horizon_date("2026-07-02", 1, HorizonUnit::UsTradingDays).unwrap();
        assert_eq!(target, "2026-07-06");
        assert_eq!(version, NYSE_CALENDAR_VERSION);

        // 2026-04-02 (Thu) + 2 trading days skips 2026-04-03 (Good Friday), Sat, Sun -> Mon 04-06 (1), Tue 04-07 (2)
        let (target2, _) =
            resolve_horizon_date("2026-04-02", 2, HorizonUnit::UsTradingDays).unwrap();
        assert_eq!(target2, "2026-04-07");
    }

    #[test]
    fn nyse_trading_days_reject_out_of_calendar_range() {
        assert!(resolve_horizon_date("2025-12-15", 5, HorizonUnit::UsTradingDays).is_err());
        assert!(resolve_horizon_date("2028-12-26", 10, HorizonUnit::UsTradingDays).is_err());
        // Calendar days work across any valid date range.
        let (cal, ver) = resolve_horizon_date("2025-12-15", 30, HorizonUnit::CalendarDays).unwrap();
        assert_eq!(cal, "2026-01-14");
        assert!(ver.is_empty());
    }

    #[test]
    fn us_eastern_date_handles_dst_and_midnight_boundary() {
        // 2026-07-15 02:30 UTC is 2026-07-14 22:30 EDT (UTC-4)
        let summer = Utc.with_ymd_and_hms(2026, 7, 15, 2, 30, 0).unwrap();
        assert_eq!(
            us_eastern_date_at(summer),
            NaiveDate::from_ymd_opt(2026, 7, 14).unwrap()
        );
        // 2026-01-15 04:30 UTC is 2026-01-14 23:30 EST (UTC-5)
        let winter = Utc.with_ymd_and_hms(2026, 1, 15, 4, 30, 0).unwrap();
        assert_eq!(
            us_eastern_date_at(winter),
            NaiveDate::from_ymd_opt(2026, 1, 14).unwrap()
        );
        // 2026-01-15 05:30 UTC is 2026-01-15 00:30 EST
        let winter_after = Utc.with_ymd_and_hms(2026, 1, 15, 5, 30, 0).unwrap();
        assert_eq!(
            us_eastern_date_at(winter_after),
            NaiveDate::from_ymd_opt(2026, 1, 15).unwrap()
        );
    }

    #[test]
    fn fingerprint_is_deterministic_and_sensitive() {
        let a = fingerprint_hex(&["NVDA", "25.0", "strict"]);
        let b = fingerprint_hex(&["NVDA", "25.0", "strict"]);
        let c = fingerprint_hex(&["NVDA", "25.1", "strict"]);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 32);
    }
}
