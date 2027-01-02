//! Deterministic parameterized technical, liquidity, earnings-surprise, and benchmark-relative
//! indicator calculator backed directly by `stock_daily` and cached `earnings_calendar`.
//!
//! Design invariants:
//! - Wilder RSI is labeled explicitly (`rsi_method: "wilder"`), never confused with simple averages.
//! - Missing history, missing OHLCV volume, or non-overlapping benchmark dates return `null` +
//!   explicit `issues` — never fabricated zeros or extrapolated windows.
use super::{SourceTool, SHARED};
use crate::sources::{classify_market_symbol, Bar, History};
use chrono::{Months, NaiveDate};
use rusqlite::OptionalExtension;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StockIndicatorsArgs {
    #[schemars(length(min = 1, max = 20))]
    symbol: String,
    #[serde(default)]
    #[schemars(length(min = 1, max = 20))]
    benchmark: Option<String>,
    #[serde(default = "default_rsi_period")]
    #[schemars(range(min = 2, max = 60))]
    rsi_period: usize,
    #[serde(default = "default_liquidity_window")]
    #[schemars(range(min = 5, max = 120))]
    liquidity_window: usize,
}

fn default_rsi_period() -> usize {
    14
}
fn default_liquidity_window() -> usize {
    20
}

fn round(v: f64, digits: i32) -> f64 {
    let scale = 10_f64.powi(digits);
    (v * scale).round() / scale
}

fn sma(closes: &[f64], period: usize) -> Option<f64> {
    if closes.len() < period || period == 0 {
        return None;
    }
    let slice = &closes[closes.len() - period..];
    Some(slice.iter().sum::<f64>() / period as f64)
}

/// Wilder's smoothed RSI (`period >= 2`). Requires at least `period + 1` closes.
pub(crate) fn wilder_rsi(closes: &[f64], period: usize) -> Option<f64> {
    if period < 2 || closes.len() <= period {
        return None;
    }
    let mut avg_gain = 0.0;
    let mut avg_loss = 0.0;
    for i in 1..=period {
        let delta = closes[i] - closes[i - 1];
        if delta >= 0.0 {
            avg_gain += delta;
        } else {
            avg_loss -= delta;
        }
    }
    avg_gain /= period as f64;
    avg_loss /= period as f64;
    let p = period as f64;
    for i in (period + 1)..closes.len() {
        let delta = closes[i] - closes[i - 1];
        let gain = delta.max(0.0);
        let loss = (-delta).max(0.0);
        avg_gain = (avg_gain * (p - 1.0) + gain) / p;
        avg_loss = (avg_loss * (p - 1.0) + loss) / p;
    }
    if avg_loss == 0.0 {
        return Some(if avg_gain == 0.0 { 50.0 } else { 100.0 });
    }
    let rs = avg_gain / avg_loss;
    Some(100.0 - 100.0 / (1.0 + rs))
}

fn realized_volatility_ann_pct(closes: &[f64], window: usize) -> Option<f64> {
    if window < 2 || closes.len() <= window {
        return None;
    }
    let tail = &closes[closes.len() - (window + 1)..];
    let rets: Vec<f64> = tail
        .windows(2)
        .filter_map(|w| {
            let r = (w[1] / w[0]).ln();
            r.is_finite().then_some(r)
        })
        .collect();
    if rets.len() < window {
        return None;
    }
    let mean = rets.iter().sum::<f64>() / rets.len() as f64;
    let var = rets.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (rets.len() - 1) as f64;
    let ann = var.max(0.0).sqrt() * 252_f64.sqrt() * 100.0;
    ann.is_finite().then_some(ann)
}

pub(crate) fn compute_indicators_from_history(
    symbol: &str,
    history: &History,
    benchmark: Option<(&str, &History)>,
    rsi_period: usize,
    liquidity_window: usize,
    latest_earnings: Option<(String, Option<f64>, Option<f64>)>,
) -> Value {
    let mut issues: Vec<String> = Vec::new();
    let ordered: Vec<(&String, &Bar)> = history.iter().collect();
    if ordered.is_empty() {
        issues.push(format!("{symbol}: missing price history in stock_daily."));
        return json!({
            "asOf": "",
            "symbol": symbol,
            "observationCount": 0,
            "issues": issues,
            "rows": [],
            "truncated": false
        });
    }

    let (as_of, latest_bar) = *ordered.last().unwrap();
    let closes: Vec<f64> = ordered.iter().map(|(_, b)| b.close).collect();
    // Detect split-like single-session discontinuities across the trailing 252 sessions.
    let trailing_check = &ordered[ordered.len().saturating_sub(253)..];
    for pair in trailing_check.windows(2) {
        let prev = pair[0].1.close;
        let curr = pair[1].1.close;
        if prev > 0.0 && curr > 0.0 {
            let lr = (curr / prev).ln();
            if lr.is_finite() && lr.abs() > 0.60 {
                let pct = ((curr / prev) - 1.0) * 100.0;
                issues.push(format!(
                    "{symbol}: possible unadjusted split or corporate action on {} ({pct:+.1}% 1-day move); verify split adjustment.",
                    pair[1].0
                ));
                break;
            }
        }
    }
    let close = latest_bar.close;
    let prev_close = closes.len().checked_sub(2).map(|i| closes[i]);
    let daily_change_pct =
        prev_close.and_then(|p| (p > 0.0).then(|| round(((close / p) - 1.0) * 100.0, 2)));

    let ma20 = sma(&closes, 20).map(|v| round(v, 4));
    let ma50 = sma(&closes, 50).map(|v| round(v, 4));
    let ma200 = sma(&closes, 200).map(|v| round(v, 4));
    if ma200.is_none() {
        issues.push(format!(
            "{symbol}: {} trading days available (< 200 required for MA200).",
            ordered.len()
        ));
    }
    let bias_ma50_pct = ma50.map(|m| round(((close - m) / m) * 100.0, 2));
    let bias_ma200_pct = ma200.map(|m| round(((close - m) / m) * 100.0, 2));
    let rsi = wilder_rsi(&closes, rsi_period).map(|v| round(v, 2));
    let realized_vol_20d_pct = realized_volatility_ann_pct(&closes, 20).map(|v| round(v, 2));

    // 52-week (trailing 252 sessions) high/low
    let trailing_year = &ordered[ordered.len().saturating_sub(252)..];
    let high_52w = trailing_year
        .iter()
        .map(|(_, b)| b.high.unwrap_or(b.close))
        .fold(f64::NEG_INFINITY, f64::max);
    let low_52w = trailing_year
        .iter()
        .map(|(_, b)| b.low.unwrap_or(b.close))
        .fold(f64::INFINITY, f64::min);
    let dist_from_52w_high_pct =
        (high_52w > 0.0).then(|| round(((close - high_52w) / high_52w) * 100.0, 2));
    let dist_from_52w_low_pct =
        (low_52w > 0.0).then(|| round(((close - low_52w) / low_52w) * 100.0, 2));

    // 3-month rolling calendar price range with explicit price basis
    let three_month = NaiveDate::parse_from_str(as_of, "%Y-%m-%d")
        .ok()
        .and_then(|end| end.checked_sub_months(Months::new(3)))
        .and_then(|start| {
            let start_iso = start.format("%Y-%m-%d").to_string();
            let window_bars: Vec<(&String, &Bar)> = ordered
                .iter()
                .copied()
                .filter(|(d, _)| d.as_str() >= start_iso.as_str())
                .collect();
            if window_bars.is_empty() {
                return None;
            }
            let use_hl = window_bars.iter().all(|(_, b)| {
                matches!((b.high, b.low), (Some(h), Some(l)) if h >= l && l > 0.0)
            });
            let high_entry = window_bars
                .iter()
                .max_by(|a, b| {
                    let av = if use_hl { a.1.high.unwrap() } else { a.1.close };
                    let bv = if use_hl { b.1.high.unwrap() } else { b.1.close };
                    av.total_cmp(&bv).then_with(|| a.0.cmp(b.0))
                })
                .unwrap();
            let low_entry = window_bars
                .iter()
                .min_by(|a, b| {
                    let av = if use_hl { a.1.low.unwrap() } else { a.1.close };
                    let bv = if use_hl { b.1.low.unwrap() } else { b.1.close };
                    av.total_cmp(&bv).then_with(|| b.0.cmp(a.0))
                })
                .unwrap();
            Some(json!({
                "windowStart": start_iso,
                "windowEnd": as_of,
                "priceBasis": if use_hl { "daily_high_low" } else { "daily_close" },
                "high": round(if use_hl { high_entry.1.high.unwrap() } else { high_entry.1.close }, 4),
                "highDate": high_entry.0,
                "low": round(if use_hl { low_entry.1.low.unwrap() } else { low_entry.1.close }, 4),
                "lowDate": low_entry.0,
            }))
        });

    // Liquidity metrics over `liquidity_window` completed sessions with volume
    let with_vol: Vec<(&String, &Bar)> = ordered
        .iter()
        .copied()
        .filter(|(_, b)| b.volume.is_some_and(|v| v >= 0))
        .collect();
    let adv_dollar = if with_vol.len() >= liquidity_window {
        let slice = &with_vol[with_vol.len() - liquidity_window..];
        let sum: f64 = slice
            .iter()
            .map(|(_, b)| b.close * b.volume.unwrap() as f64)
            .sum();
        Some(round(sum / liquidity_window as f64, 2))
    } else {
        issues.push(format!(
            "{symbol}: insufficient volume history ({} < {liquidity_window}) for ADV.",
            with_vol.len()
        ));
        None
    };
    let volume_ratio = if with_vol.len() > liquidity_window {
        let prior = &with_vol[with_vol.len() - liquidity_window - 1..with_vol.len() - 1];
        let avg_prior: f64 = prior
            .iter()
            .map(|(_, b)| b.volume.unwrap() as f64)
            .sum::<f64>()
            / liquidity_window as f64;
        let latest_vol = with_vol.last().unwrap().1.volume.unwrap() as f64;
        (avg_prior > 0.0).then(|| round(latest_vol / avg_prior, 2))
    } else {
        None
    };

    // Optional latest Finnhub earnings surprise + first-day price confirmation
    let earnings_surprise = latest_earnings.and_then(|(report_date, est, act)| {
        let (est_v, act_v) = (est?, act?);
        let surprise_pct =
            (est_v.abs() > 1e-6).then(|| round(((act_v - est_v) / est_v.abs()) * 100.0, 2));
        Some(json!({
            "reportDate": report_date,
            "epsEstimate": est_v,
            "epsActual": act_v,
            "epsSurprisePct": surprise_pct,
        }))
    });

    // Optional synchronized benchmark relative performance (60 trading-day common window or max overlap)
    let benchmark_relative = benchmark.and_then(|(bench_sym, bench_hist)| {
        let common: Vec<(&String, f64, f64)> = ordered
            .iter()
            .filter_map(|(d, b)| bench_hist.get(*d).map(|bb| (*d, b.close, bb.close)))
            .collect();
        if common.len() < 2 {
            issues.push(format!(
                "{symbol} vs {bench_sym}: fewer than 2 common trading dates; benchmark return omitted."
            ));
            return None;
        }
        let window_slice = if common.len() > 60 {
            &common[common.len() - 60..]
        } else {
            &common[..]
        };
        let first = window_slice.first().unwrap();
        let last = window_slice.last().unwrap();
        let sym_ret = round(((last.1 / first.1) - 1.0) * 100.0, 2);
        let bench_ret = round(((last.2 / first.2) - 1.0) * 100.0, 2);
        Some(json!({
            "benchmark": bench_sym,
            "windowStart": first.0,
            "windowEnd": last.0,
            "observations": window_slice.len(),
            "symbolReturnPct": sym_ret,
            "benchmarkReturnPct": bench_ret,
            "relativeReturnPp": round(sym_ret - bench_ret, 2),
        }))
    });

    let row = json!({
        "symbol": symbol,
        "as_of": as_of,
        "close": round(close, 4),
        "daily_change_pct": daily_change_pct,
        "ma20": ma20,
        "ma50": ma50,
        "ma200": ma200,
        "bias_ma50_pct": bias_ma50_pct,
        "bias_ma200_pct": bias_ma200_pct,
        "rsi": rsi,
        "rsi_period": rsi_period,
        "rsi_method": "wilder",
        "high_52w": round(high_52w, 4),
        "low_52w": round(low_52w, 4),
        "dist_from_52w_high_pct": dist_from_52w_high_pct,
        "dist_from_52w_low_pct": dist_from_52w_low_pct,
        "realized_vol_20d_pct": realized_vol_20d_pct,
        "adv_dollar": adv_dollar,
        "volume_ratio": volume_ratio,
        "liquidity_window": liquidity_window,
        "observations": ordered.len(),
    });

    json!({
        "asOf": as_of,
        "symbol": symbol,
        "observationCount": ordered.len(),
        "threeMonthRange": three_month,
        "earningsSurprise": earnings_surprise,
        "benchmarkRelative": benchmark_relative,
        "issues": issues,
        "rows": [row],
        "truncated": false
    })
}

pub(crate) fn indicator_tool() -> SourceTool {
    SourceTool::new(
        "stock_indicators",
        "基于 stock_daily（及已缓存财报日历）确定性计算单只标的的标准技术、流动性与基准相对收益指标：MA20/MA50/MA200、MA50/200 乖离率、Wilder RSI（默认14）、52周高低距、3个月高低区间（注明价格口径）、20日年化实现波动率、均成交额 ADV 与量比、Finnhub 盈余惊喜，以及可选基准（如 SPY/QQQ）同期对齐相对收益。数据不足时明确留空并在 issues 标注缺口，绝不编造。",
        SHARED,
        json!({
            "asOf": "date",
            "symbol": "string",
            "observationCount": "integer",
            "issues": ["string"],
            "rows": [{
                "symbol": "string", "as_of": "date", "close": "number",
                "daily_change_pct": "number | null", "ma20": "number | null",
                "ma50": "number | null", "ma200": "number | null",
                "bias_ma50_pct": "number | null", "bias_ma200_pct": "number | null",
                "rsi": "number | null", "rsi_period": "integer", "rsi_method": "string",
                "high_52w": "number", "low_52w": "number",
                "dist_from_52w_high_pct": "number | null", "dist_from_52w_low_pct": "number | null",
                "realized_vol_20d_pct": "number | null", "adv_dollar": "number | null",
                "volume_ratio": "number | null", "liquidity_window": "integer",
                "observations": "integer"
            }],
            "truncated": false
        }),
        |ctx, args: StockIndicatorsArgs| {
            Box::pin(async move {
                let (symbol, _) = classify_market_symbol(&args.symbol)?;
                let history = ctx.sources.history(&symbol, ctx.epoch).await?;
                let bench_data = match args.benchmark.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(raw_bench) => {
                        let (bench_sym, _) = classify_market_symbol(raw_bench)?;
                        let bench_hist = ctx.sources.history(&bench_sym, ctx.epoch).await?;
                        Some((bench_sym, bench_hist))
                    }
                    None => None,
                };
                let finnhub_enabled = ctx.sources.source_enabled("finnhub", ctx.epoch)?;
                let latest_earnings = if finnhub_enabled {
                    ctx.sources
                        .warehouse
                        .with(|db| {
                            db.query_row(
                                "SELECT report_date, eps_estimate, eps_actual
                                 FROM earnings_calendar
                                 WHERE symbol=?1 AND eps_actual IS NOT NULL
                                 ORDER BY report_date DESC LIMIT 1",
                                [&symbol],
                                |r| {
                                    Ok((
                                        r.get::<_, String>(0)?,
                                        r.get::<_, Option<f64>>(1)?,
                                        r.get::<_, Option<f64>>(2)?,
                                    ))
                                },
                            )
                            .optional()
                        })
                        .ok()
                        .flatten()
                } else {
                    None
                };
                let bench_ref = bench_data.as_ref().map(|(s, h)| (s.as_str(), h));
                let mut out = compute_indicators_from_history(
                    &symbol,
                    &history,
                    bench_ref,
                    args.rsi_period,
                    args.liquidity_window,
                    latest_earnings,
                );
                let mut providers = BTreeSet::from([ctx.sources.provider_for_symbol(&symbol)]);
                if let Some((ref bench_sym, _)) = bench_data {
                    providers.insert(ctx.sources.provider_for_symbol(bench_sym));
                }
                out["providers"] = json!(providers.into_iter().collect::<Vec<_>>());
                Ok(out)
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wilder_rsi_and_indicators_compute_deterministically_with_explicit_gaps() {
        let mut hist = History::new();
        let mut day = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
        for i in 0..60 {
            let close = 100.0 + i as f64 * 0.5 + if i % 3 == 0 { -0.3 } else { 0.4 };
            hist.insert(
                day.format("%Y-%m-%d").to_string(),
                Bar {
                    open: Some(close - 0.2),
                    high: Some(close + 1.0),
                    low: Some(close - 1.0),
                    close,
                    volume: Some(1_000_000 + i * 10_000),
                },
            );
            day = day.checked_add_days(chrono::Days::new(1)).unwrap();
        }
        let out = compute_indicators_from_history(
            "NVDA",
            &hist,
            None,
            14,
            20,
            Some(("2026-02-20".into(), Some(1.0), Some(1.15))),
        );
        let row = &out["rows"][0];
        assert!(row["ma20"].as_f64().is_some());
        assert!(row["ma50"].as_f64().is_some());
        // < 200 days => ma200 must stay null and report gap in issues
        assert!(row["ma200"].is_null());
        assert!(out["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s.as_str().unwrap_or("").contains("MA200")));
        assert_eq!(row["rsi_method"], "wilder");
        assert!(row["rsi"].as_f64().unwrap() > 50.0);
        assert!(row["adv_dollar"].as_f64().unwrap() > 100_000_000.0);
        assert_eq!(out["earningsSurprise"]["epsSurprisePct"], 15.0);
        assert_eq!(out["threeMonthRange"]["priceBasis"], "daily_high_low");
    }
}
