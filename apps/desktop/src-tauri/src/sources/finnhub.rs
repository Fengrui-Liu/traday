//! Finnhub fundamentals, earnings calendar, and analyst recommendations (reuses FINNHUB_API_KEY).
use super::*;
use chrono::{Days, NaiveDate};
use rusqlite::{named_params, params};

const HOST: &str = "finnhub.io";
const METRICS_TTL: i64 = 21_600; // 6 hours
const RATINGS_TTL: i64 = 43_200; // 12 hours

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MetricsArgs {
    #[schemars(length(min = 1, max = 6))]
    symbols: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CalendarArgs {
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RatingsArgs {
    symbol: String,
}

fn finnhub_token(sources: &Sources) -> Result<String> {
    sources
        .news
        .resolve_finnhub_key(&sources.connection_dir)
        .map(|(key, _, _)| key)
        .ok_or_else(|| "finnhub.missingKey".into())
}

fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("traday-desktop/0.1")
        .build()
        .map_err(|_| "无法创建 Finnhub 连接".into())
}

pub fn source() -> ConnectionSource {
    ConnectionSource {
        id: "finnhub".into(),
        name: "Finnhub".into(),
        kind: "finnhub",
        external: true,
        summary: "基础估值比率、财报日历与分析师评级（复用 FINNHUB_API_KEY）",
        probe: json!({"name": "finnhub_metrics", "arguments": {"symbols": ["AAPL"]}}),
        tools: vec![
            SourceTool::new(
                "finnhub_metrics",
                "通过 Finnhub 查询 1 到 6 只美股的基础估值与盈利能力比率（市值、PE TTM、PS TTM、PB、Beta、52周高低点、股息率、营收/EPS 同比增速、毛利率、营业利润率、净利率、ROE/ROA）。需配置 FINNHUB_API_KEY。",
                SHARED,
                json!({
                    "asOf": "timestamp",
                    "rows": [{
                        "symbol": "string", "observed_at": "timestamp", "market_cap_m": "number | null",
                        "pe_ttm": "number | null", "ps_ttm": "number | null", "pb_quarterly": "number | null",
                        "beta": "number | null", "week52_high": "number | null", "week52_low": "number | null",
                        "dividend_yield_pct": "number | null", "revenue_growth_ttm_yoy": "number | null",
                        "eps_growth_ttm_yoy": "number | null", "gross_margin_ttm": "number | null",
                        "operating_margin_ttm": "number | null", "net_margin_ttm": "number | null",
                        "roe_ttm": "number | null", "roa_ttm": "number | null"
                    }]
                }),
                |ctx, args: MetricsArgs| {
                    Box::pin(async move {
                        let mut tickers = Vec::new();
                        let mut seen = BTreeSet::new();
                        for raw in args.symbols {
                            let sym = Sources::validated_equity_symbol(raw)?;
                            if seen.insert(sym.clone()) {
                                tickers.push(sym);
                            }
                        }
                        if tickers.is_empty() || tickers.len() > 6 {
                            return Err("请提供 1 至 6 个不重复的美股代码".into());
                        }
                        let token = finnhub_token(ctx.sources)?;
                        let mut rows = Vec::with_capacity(tickers.len());
                        let mut as_of = String::new();
                        for sym in &tickers {
                            let row = sync_metrics(ctx.sources, &token, sym, ctx.epoch).await?;
                            if let Some(t) = row["observed_at"].as_str() {
                                if t > as_of.as_str() {
                                    as_of = t.to_owned();
                                }
                            }
                            rows.push(row);
                        }
                        Ok(json!({"asOf": as_of, "rows": rows}))
                    })
                },
            ),
            SourceTool::new(
                "earnings_calendar",
                "查询 Finnhub 财报日历（支持按单个 symbol 筛选，或指定 from/to 日期范围，默认过去 14 天至未来 45 天），返回披露日、盘前/盘后时段及 EPS/营收预期与实际值。需配置 FINNHUB_API_KEY。",
                SHARED,
                json!({
                    "asOf": "timestamp",
                    "rows": [{
                        "symbol": "string", "report_date": "date", "hour": "string",
                        "quarter": "integer | null", "year": "integer | null",
                        "eps_estimate": "number | null", "eps_actual": "number | null",
                        "revenue_estimate": "number | null", "revenue_actual": "number | null"
                    }]
                }),
                |ctx, args: CalendarArgs| {
                    Box::pin(async move {
                        let token = finnhub_token(ctx.sources)?;
                        let today = Utc::now().date_naive();
                        let from = match args.from {
                            Some(s) if !s.trim().is_empty() => {
                                NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
                                    .map_err(|_| "无效的开始日期 from（格式 YYYY-MM-DD）")?
                            }
                            _ => today - Days::new(14),
                        };
                        let to = match args.to {
                            Some(s) if !s.trim().is_empty() => {
                                NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
                                    .map_err(|_| "无效的结束日期 to（格式 YYYY-MM-DD）")?
                            }
                            _ => today + Days::new(45),
                        };
                        if to < from || (to - from).num_days() > 366 {
                            return Err("日期范围无效（最多查询 366 天）".into());
                        }
                        let sym = match args.symbol.filter(|s| !s.trim().is_empty()) {
                            Some(s) => Some(Sources::validated_equity_symbol(s)?),
                            None => None,
                        };
                        sync_calendar(ctx.sources, &token, sym.as_deref(), from, to, ctx.epoch)
                            .await
                    })
                },
            ),
            SourceTool::new(
                "analyst_ratings",
                "查询单只美股近几个月的华尔街分析师评级分布趋势（强买/买入/持有/卖出/强卖人数及看多占比）。需配置 FINNHUB_API_KEY。",
                SHARED,
                json!({
                    "asOf": "date",
                    "rows": [{
                        "symbol": "string", "period": "date", "strong_buy": "integer",
                        "buy": "integer", "hold": "integer", "sell": "integer",
                        "strong_sell": "integer", "total": "integer", "buy_pct": "number | null"
                    }]
                }),
                |ctx, args: RatingsArgs| {
                    Box::pin(async move {
                        let sym = Sources::validated_equity_symbol(args.symbol)?;
                        let token = finnhub_token(ctx.sources)?;
                        sync_ratings(ctx.sources, &token, &sym, ctx.epoch).await
                    })
                },
            ),
        ],
    }
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

pub(crate) fn parse_metrics(symbol: &str, data: &Value, observed: &str) -> Result<Value> {
    let m = data
        .get("metric")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("Finnhub 未返回 {symbol} 的基础指标"))?;
    if m.is_empty() {
        return Err(format!("Finnhub 暂无 {symbol} 的财务指标"));
    }
    let get = |k: &str| m.get(k).and_then(num);
    Ok(json!({
        "symbol": symbol,
        "observed_at": observed,
        "market_cap_m": get("marketCapitalization"),
        "pe_ttm": get("peTTM"),
        "ps_ttm": get("psTTM"),
        "pb_quarterly": get("pbQuarterly"),
        "beta": get("beta"),
        "week52_high": get("52WeekHigh"),
        "week52_low": get("52WeekLow"),
        "dividend_yield_pct": get("dividendYieldIndicatedAnnual"),
        "revenue_growth_ttm_yoy": get("revenueGrowthTTMYoy"),
        "eps_growth_ttm_yoy": get("epsGrowthTTMYoy"),
        "gross_margin_ttm": get("grossMarginTTM"),
        "operating_margin_ttm": get("operatingMarginTTM"),
        "net_margin_ttm": get("netProfitMarginTTM"),
        "roe_ttm": get("roeTTM"),
        "roa_ttm": get("roaTTM"),
    }))
}

async fn sync_metrics(sources: &Sources, token: &str, symbol: &str, epoch: u64) -> Result<Value> {
    let w = &sources.warehouse;
    let key = format!("finnhub/metrics/{symbol}");
    let _guard = w.lock(&key).await;
    let stamp = w.stamp(&key)?;
    if !stamp.fresh() {
        let url = format!("https://{HOST}/api/v1/stock/metric?symbol={symbol}&metric=all");
        let req = client()?.get(url).header("X-Finnhub-Token", token);
        let (body, updated) = sources
            .download(epoch, HOST, req, &stamp, METRICS_TTL, 2_000_000)
            .await
            .map_err(|e| format!("Finnhub · {symbol} · {e}"))?;
        if let Some(data) = body {
            let row = parse_metrics(symbol, &data, &updated.observed)?;
            sources.access(epoch)?;
            w.with(|c| {
                let tx = c.transaction()?;
                tx.execute(
                    "INSERT INTO finnhub_metrics(
                       symbol,market_cap_m,pe_ttm,ps_ttm,pb_quarterly,beta,
                       week52_high,week52_low,dividend_yield_pct,revenue_growth_ttm_yoy,
                       eps_growth_ttm_yoy,gross_margin_ttm,operating_margin_ttm,net_margin_ttm,
                       roe_ttm,roa_ttm,observed_at
                     ) VALUES(
                       :symbol,:market_cap_m,:pe_ttm,:ps_ttm,:pb_quarterly,:beta,
                       :week52_high,:week52_low,:dividend_yield_pct,:revenue_growth_ttm_yoy,
                       :eps_growth_ttm_yoy,:gross_margin_ttm,:operating_margin_ttm,:net_margin_ttm,
                       :roe_ttm,:roa_ttm,:observed_at
                     )
                     ON CONFLICT(symbol) DO UPDATE SET
                       market_cap_m=excluded.market_cap_m,
                       pe_ttm=excluded.pe_ttm, ps_ttm=excluded.ps_ttm,
                       pb_quarterly=excluded.pb_quarterly, beta=excluded.beta,
                       week52_high=excluded.week52_high, week52_low=excluded.week52_low,
                       dividend_yield_pct=excluded.dividend_yield_pct,
                       revenue_growth_ttm_yoy=excluded.revenue_growth_ttm_yoy,
                       eps_growth_ttm_yoy=excluded.eps_growth_ttm_yoy,
                       gross_margin_ttm=excluded.gross_margin_ttm,
                       operating_margin_ttm=excluded.operating_margin_ttm,
                       net_margin_ttm=excluded.net_margin_ttm,
                       roe_ttm=excluded.roe_ttm, roa_ttm=excluded.roa_ttm,
                       observed_at=excluded.observed_at",
                    named_params! {
                        ":symbol": symbol,
                        ":market_cap_m": row["market_cap_m"].as_f64(),
                        ":pe_ttm": row["pe_ttm"].as_f64(),
                        ":ps_ttm": row["ps_ttm"].as_f64(),
                        ":pb_quarterly": row["pb_quarterly"].as_f64(),
                        ":beta": row["beta"].as_f64(),
                        ":week52_high": row["week52_high"].as_f64(),
                        ":week52_low": row["week52_low"].as_f64(),
                        ":dividend_yield_pct": row["dividend_yield_pct"].as_f64(),
                        ":revenue_growth_ttm_yoy": row["revenue_growth_ttm_yoy"].as_f64(),
                        ":eps_growth_ttm_yoy": row["eps_growth_ttm_yoy"].as_f64(),
                        ":gross_margin_ttm": row["gross_margin_ttm"].as_f64(),
                        ":operating_margin_ttm": row["operating_margin_ttm"].as_f64(),
                        ":net_margin_ttm": row["net_margin_ttm"].as_f64(),
                        ":roe_ttm": row["roe_ttm"].as_f64(),
                        ":roa_ttm": row["roa_ttm"].as_f64(),
                        ":observed_at": updated.observed,
                    },
                )?;
                updated.save(&tx, &key)?;
                tx.commit()
            })?;
        } else {
            w.with(|c| updated.save(c, &key))?;
        }
    }
    w.with(|c| {
        c.query_row(
            "SELECT symbol,observed_at,market_cap_m,pe_ttm,ps_ttm,pb_quarterly,beta,
                    week52_high,week52_low,dividend_yield_pct,revenue_growth_ttm_yoy,
                    eps_growth_ttm_yoy,gross_margin_ttm,operating_margin_ttm,net_margin_ttm,
                    roe_ttm,roa_ttm
             FROM finnhub_metrics WHERE symbol=?1",
            [symbol],
            |r| {
                Ok(json!({
                    "symbol": r.get::<_, String>("symbol")?,
                    "observed_at": r.get::<_, String>("observed_at")?,
                    "market_cap_m": r.get::<_, Option<f64>>("market_cap_m")?,
                    "pe_ttm": r.get::<_, Option<f64>>("pe_ttm")?,
                    "ps_ttm": r.get::<_, Option<f64>>("ps_ttm")?,
                    "pb_quarterly": r.get::<_, Option<f64>>("pb_quarterly")?,
                    "beta": r.get::<_, Option<f64>>("beta")?,
                    "week52_high": r.get::<_, Option<f64>>("week52_high")?,
                    "week52_low": r.get::<_, Option<f64>>("week52_low")?,
                    "dividend_yield_pct": r.get::<_, Option<f64>>("dividend_yield_pct")?,
                    "revenue_growth_ttm_yoy": r.get::<_, Option<f64>>("revenue_growth_ttm_yoy")?,
                    "eps_growth_ttm_yoy": r.get::<_, Option<f64>>("eps_growth_ttm_yoy")?,
                    "gross_margin_ttm": r.get::<_, Option<f64>>("gross_margin_ttm")?,
                    "operating_margin_ttm": r.get::<_, Option<f64>>("operating_margin_ttm")?,
                    "net_margin_ttm": r.get::<_, Option<f64>>("net_margin_ttm")?,
                    "roe_ttm": r.get::<_, Option<f64>>("roe_ttm")?,
                    "roa_ttm": r.get::<_, Option<f64>>("roa_ttm")?,
                }))
            },
        )
    })
}

async fn sync_calendar(
    sources: &Sources,
    token: &str,
    symbol: Option<&str>,
    from: NaiveDate,
    to: NaiveDate,
    epoch: u64,
) -> Result<Value> {
    let w = &sources.warehouse;
    let key = format!("finnhub/calendar/{}:{}:{}", symbol.unwrap_or("*"), from, to);
    let _guard = w.lock(&key).await;
    let stamp = w.stamp(&key)?;
    let mut as_of = stamp.observed.clone();
    if !stamp.fresh() {
        let mut url = format!("https://{HOST}/api/v1/calendar/earnings?from={from}&to={to}");
        if let Some(sym) = symbol {
            url.push_str("&symbol=");
            url.push_str(sym);
        }
        let req = client()?.get(url).header("X-Finnhub-Token", token);
        let (body, updated) = sources
            .download(epoch, HOST, req, &stamp, METRICS_TTL, 4_000_000)
            .await
            .map_err(|e| format!("Finnhub 财报日历 · {e}"))?;
        as_of = updated.observed.clone();
        if let Some(data) = body {
            let items = data["earningsCalendar"]
                .as_array()
                .ok_or("Finnhub 财报日历响应缺少 earningsCalendar")?;
            sources.access(epoch)?;
            w.with(|c| {
                let tx = c.transaction()?;
                {
                    let mut stmt = tx.prepare(
                        "INSERT INTO earnings_calendar(
                           symbol,report_date,hour,quarter,year,
                           eps_estimate,eps_actual,revenue_estimate,revenue_actual,observed_at
                         ) VALUES(
                           :symbol,:report_date,:hour,:quarter,:year,
                           :eps_estimate,:eps_actual,:revenue_estimate,:revenue_actual,:observed_at
                         )
                         ON CONFLICT(symbol,report_date) DO UPDATE SET
                           hour=excluded.hour, quarter=excluded.quarter, year=excluded.year,
                           eps_estimate=excluded.eps_estimate, eps_actual=excluded.eps_actual,
                           revenue_estimate=excluded.revenue_estimate, revenue_actual=excluded.revenue_actual,
                           observed_at=excluded.observed_at",
                    )?;
                    for item in items.iter().take(500) {
                        let Some(sym) = item["symbol"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                            continue;
                        };
                        let Some(date) = item["date"].as_str().filter(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok()) else {
                            continue;
                        };
                        let hour = item["hour"].as_str().unwrap_or("").trim();
                        stmt.execute(named_params! {
                            ":symbol": sym.to_ascii_uppercase(),
                            ":report_date": date,
                            ":hour": hour,
                            ":quarter": item["quarter"].as_i64(),
                            ":year": item["year"].as_i64(),
                            ":eps_estimate": num(&item["epsEstimate"]),
                            ":eps_actual": num(&item["epsActual"]),
                            ":revenue_estimate": num(&item["revenueEstimate"]),
                            ":revenue_actual": num(&item["revenueActual"]),
                            ":observed_at": updated.observed,
                        })?;
                    }
                }
                updated.save(&tx, &key)?;
                tx.commit()
            })?;
        } else {
            w.with(|c| updated.save(c, &key))?;
        }
    }
    w.with(|c| {
        let from_s = from.to_string();
        let to_s = to.to_string();
        let rows: Vec<Value> = if let Some(sym) = symbol {
            let mut stmt = c.prepare(
                "SELECT symbol,report_date,hour,quarter,year,eps_estimate,eps_actual,revenue_estimate,revenue_actual
                 FROM earnings_calendar
                 WHERE symbol=?1 AND report_date>=?2 AND report_date<=?3
                 ORDER BY report_date ASC LIMIT 200",
            )?;
            let mapped = stmt.query_map(params![sym, from_s, to_s], map_calendar_row)?;
            mapped.collect::<rusqlite::Result<_>>()?
        } else {
            let mut stmt = c.prepare(
                "SELECT symbol,report_date,hour,quarter,year,eps_estimate,eps_actual,revenue_estimate,revenue_actual
                 FROM earnings_calendar
                 WHERE report_date>=?1 AND report_date<=?2
                 ORDER BY report_date ASC, symbol ASC LIMIT 200",
            )?;
            let mapped = stmt.query_map(params![from_s, to_s], map_calendar_row)?;
            mapped.collect::<rusqlite::Result<_>>()?
        };
        Ok(json!({"asOf": as_of, "rows": rows}))
    })
}

fn map_calendar_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "symbol": r.get::<_, String>("symbol")?,
        "report_date": r.get::<_, String>("report_date")?,
        "hour": r.get::<_, String>("hour")?,
        "quarter": r.get::<_, Option<i64>>("quarter")?,
        "year": r.get::<_, Option<i64>>("year")?,
        "eps_estimate": r.get::<_, Option<f64>>("eps_estimate")?,
        "eps_actual": r.get::<_, Option<f64>>("eps_actual")?,
        "revenue_estimate": r.get::<_, Option<f64>>("revenue_estimate")?,
        "revenue_actual": r.get::<_, Option<f64>>("revenue_actual")?,
    }))
}

async fn sync_ratings(sources: &Sources, token: &str, symbol: &str, epoch: u64) -> Result<Value> {
    let w = &sources.warehouse;
    let key = format!("finnhub/ratings/{symbol}");
    let _guard = w.lock(&key).await;
    let stamp = w.stamp(&key)?;
    if !stamp.fresh() {
        let url = format!("https://{HOST}/api/v1/stock/recommendation?symbol={symbol}");
        let req = client()?.get(url).header("X-Finnhub-Token", token);
        let (body, updated) = sources
            .download(epoch, HOST, req, &stamp, RATINGS_TTL, 1_000_000)
            .await
            .map_err(|e| format!("Finnhub 评级 · {symbol} · {e}"))?;
        if let Some(data) = body {
            let items = data
                .as_array()
                .ok_or_else(|| format!("Finnhub 评级响应无效 · {symbol}"))?;
            sources.access(epoch)?;
            w.with(|c| {
                let tx = c.transaction()?;
                {
                    let mut stmt = tx.prepare(
                        "INSERT INTO analyst_recommendations(
                           symbol,period,strong_buy,buy,hold,sell,strong_sell,observed_at
                         ) VALUES(:symbol,:period,:strong_buy,:buy,:hold,:sell,:strong_sell,:observed_at)
                         ON CONFLICT(symbol,period) DO UPDATE SET
                           strong_buy=excluded.strong_buy, buy=excluded.buy, hold=excluded.hold,
                           sell=excluded.sell, strong_sell=excluded.strong_sell, observed_at=excluded.observed_at",
                    )?;
                    for item in items.iter().take(24) {
                        let Some(period) = item["period"].as_str().filter(|p| NaiveDate::parse_from_str(p, "%Y-%m-%d").is_ok()) else {
                            continue;
                        };
                        stmt.execute(named_params! {
                            ":symbol": symbol,
                            ":period": period,
                            ":strong_buy": item["strongBuy"].as_i64().unwrap_or(0),
                            ":buy": item["buy"].as_i64().unwrap_or(0),
                            ":hold": item["hold"].as_i64().unwrap_or(0),
                            ":sell": item["sell"].as_i64().unwrap_or(0),
                            ":strong_sell": item["strongSell"].as_i64().unwrap_or(0),
                            ":observed_at": updated.observed,
                        })?;
                    }
                }
                updated.save(&tx, &key)?;
                tx.commit()
            })?;
        } else {
            w.with(|c| updated.save(c, &key))?;
        }
    }
    w.with(|c| {
        let mut stmt = c.prepare(
            "SELECT symbol,period,strong_buy,buy,hold,sell,strong_sell
             FROM analyst_recommendations
             WHERE symbol=?1
             ORDER BY period DESC LIMIT 12",
        )?;
        let rows: Vec<Value> = stmt
            .query_map([symbol], |r| {
                let sb: i64 = r.get("strong_buy")?;
                let b: i64 = r.get("buy")?;
                let h: i64 = r.get("hold")?;
                let s: i64 = r.get("sell")?;
                let ss: i64 = r.get("strong_sell")?;
                let total = sb + b + h + s + ss;
                let buy_pct = (total > 0)
                    .then(|| (((sb + b) as f64 / total as f64) * 10_000.0).round() / 100.0);
                Ok(json!({
                    "symbol": r.get::<_, String>("symbol")?,
                    "period": r.get::<_, String>("period")?,
                    "strong_buy": sb,
                    "buy": b,
                    "hold": h,
                    "sell": s,
                    "strong_sell": ss,
                    "total": total,
                    "buy_pct": buy_pct,
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let as_of = rows
            .first()
            .and_then(|r| r["period"].as_str())
            .unwrap_or("")
            .to_owned();
        Ok(json!({"asOf": as_of, "rows": rows}))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_finnhub_metrics_and_handles_missing_fields() {
        let payload = json!({
            "metric": {
                "marketCapitalization": 3200000.0,
                "peTTM": 42.5,
                "grossMarginTTM": 74.9,
                "beta": 1.65
            }
        });
        let row = parse_metrics("NVDA", &payload, "2026-10-10T00:00:00Z").unwrap();
        assert_eq!(row["market_cap_m"], 3_200_000.0);
        assert_eq!(row["pe_ttm"], 42.5);
        assert!(row["ps_ttm"].is_null());
        assert!(parse_metrics("NVDA", &json!({"metric": {}}), "2026-10-10T00:00:00Z").is_err());
    }

    #[tokio::test]
    async fn resolves_session_key_and_rejects_when_missing() {
        let sources = Sources::default();
        if std::env::var("FINNHUB_API_KEY").is_err() {
            let err = sources
                .run(
                    crate::tools::Caller::Agent,
                    "finnhub_metrics",
                    json!({"connection": "finnhub", "symbols": ["NVDA"]}),
                    "",
                    0,
                )
                .await
                .unwrap_err();
            assert_eq!(err, "finnhub.missingKey");
        }
        sources
            .news
            .set_session_key(Some("test_token_123456".into()))
            .unwrap();
        assert_eq!(finnhub_token(&sources).unwrap(), "test_token_123456");
    }
}
