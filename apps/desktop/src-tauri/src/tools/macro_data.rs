//! Macro and market-fundamentals tools: FRED, US Treasury, and Finnhub.
use super::{ConnectionSource, SourceTool, SHARED};
use crate::{
    model::Result,
    sources::{
        finnhub::{finnhub_token, sync_calendar, sync_metrics, sync_ratings},
        fred::{build_aligned, dedup_ids, meta_for, parse_cutoff, sync_series},
        macro_extra::{
            fear_greed_rating, sync_bls, sync_cnn_fear_greed, sync_frbsf, BLS_SERIES,
            FRBSF_AMBIGUOUS_ID, FRBSF_DEMAND_ID, FRBSF_SERIES, FRBSF_SUPPLY_ID,
        },
        treasury::{read_rows, sync_dataset, TreasuryDataset},
        Sources,
    },
};
use chrono::{Days, Months, NaiveDate, Utc};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

// =========================================================================
// FRED Macro Tools
// =========================================================================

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
            Self::Days90 => Some(today - Days::new(90)),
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

pub(crate) fn fred_source() -> ConnectionSource {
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

// =========================================================================
// US Treasury Tool
// =========================================================================

fn default_treasury_limit() -> usize {
    60
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TreasuryArgs {
    #[serde(default)]
    dataset: TreasuryDataset,
    #[serde(default = "default_treasury_limit")]
    #[schemars(range(min = 1, max = 250))]
    limit: usize,
}

pub(crate) fn treasury_source() -> ConnectionSource {
    ConnectionSource {
        id: "treasury".into(),
        name: "US Treasury".into(),
        kind: "treasury",
        external: true,
        summary: "美国财政部公开数据 · 国债平均利率与 TGA 账户余额",
        probe: json!({"name": "treasury_data", "arguments": {"dataset": "avg_interest_rates", "limit": 10}}),
        tools: vec![SourceTool::new(
            "treasury_data",
            "查询美国财政部官方公开数据：avg_interest_rates（各期限国债平均利率，%）或 tga_cash_balance（财政部一般账户 TGA 现金余额，百万美元）。按记录日期倒序返回。",
            SHARED,
            json!({
                "asOf": "date",
                "rows": [{"dataset": "string", "record_date": "date", "label": "string", "value": "number", "unit": "string"}]
            }),
            |ctx, args: TreasuryArgs| {
                Box::pin(async move {
                    if !(1..=250).contains(&args.limit) {
                        return Err("limit 应为 1 至 250".into());
                    }
                    sync_dataset(ctx.sources, args.dataset, ctx.epoch).await?;
                    let cutoff = if ctx.date.is_empty() {
                        Utc::now().date_naive().to_string()
                    } else {
                        NaiveDate::parse_from_str(ctx.date, "%Y-%m-%d")
                            .map_err(|_| "请选择有效的截止日期")?
                            .to_string()
                    };
                    read_rows(&ctx.sources.warehouse, args.dataset.key(), &cutoff, args.limit)
                })
            },
        )],
    }
}

// =========================================================================
// Finnhub Fundamentals, Calendar & Ratings Tools
// =========================================================================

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

pub(crate) fn finnhub_source() -> ConnectionSource {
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
                        let futs = tickers
                            .iter()
                            .map(|sym| {
                                let sources = ctx.sources;
                                let token = token.as_str();
                                let epoch = ctx.epoch;
                                let sym = sym.as_str();
                                Box::pin(async move {
                                    sync_metrics(sources, token, sym, epoch).await
                                })
                                    as crate::warehouse::transport::BoxFuture<'_, Result<Value>>
                            })
                            .collect();
                        let rows = crate::warehouse::transport::try_join_all(futs).await?;
                        let mut as_of = String::new();
                        for row in &rows {
                            if let Some(t) = row["observed_at"].as_str() {
                                if t > as_of.as_str() {
                                    as_of = t.to_owned();
                                }
                            }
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

// =========================================================================
// Keyless Macro Pulse Tools (FRBSF Supply/Demand Core PCE, BLS, CNN Fear & Greed)
// =========================================================================

#[derive(Deserialize, JsonSchema, Default, Clone, Copy)]
enum SentimentRange {
    #[serde(rename = "30d")]
    Days30,
    #[serde(rename = "90d")]
    #[default]
    Days90,
    #[serde(rename = "1y")]
    Year1,
    #[serde(rename = "max")]
    Max,
}

impl SentimentRange {
    fn since(self, today: NaiveDate) -> Option<NaiveDate> {
        match self {
            Self::Days30 => Some(today - Days::new(30)),
            Self::Days90 => Some(today - Days::new(90)),
            Self::Year1 => Some(today - Months::new(12)),
            Self::Max => None,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SentimentArgs {
    #[serde(default)]
    range: SentimentRange,
}

#[derive(Deserialize, JsonSchema, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum InflationLaborDataset {
    #[default]
    All,
    Frbsf,
    Bls,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InflationLaborArgs {
    #[serde(default)]
    dataset: InflationLaborDataset,
    #[serde(default)]
    range: MacroRange,
}

pub(crate) fn macro_pulse_source() -> ConnectionSource {
    ConnectionSource {
        id: "macro_pulse".into(),
        name: "Macro Pulse (FRBSF / BLS / CNN)".into(),
        kind: "macro_pulse",
        external: true,
        summary: "免密钥宏观与情绪补充源 · 旧金山联储供需通胀拆解、美国劳工部 BLS 月度就业/CPI、CNN 恐慌贪婪指数",
        probe: json!({"name": "macro_sentiment", "arguments": {"range": "30d"}}),
        tools: vec![
            SourceTool::new(
                "macro_sentiment",
                "查询免密钥 CNN Fear & Greed 市场情绪指数（0–100，附 Extreme Fear/Fear/Neutral/Greed/Extreme Greed 区间与近 1 日/1 周/1 月变化），支持 30d、90d、1y、max 范围。",
                SHARED,
                json!({
                    "asOf": "date",
                    "latestScore": "number | null",
                    "latestRating": "string | null",
                    "change1d": "number | null",
                    "change1w": "number | null",
                    "change1m": "number | null",
                    "issues": ["string"],
                    "rows": [{"date": "date", "score": "number", "rating": "string"}]
                }),
                |ctx, args: SentimentArgs| {
                    Box::pin(async move {
                        let cutoff = parse_cutoff(ctx.date)?;
                        let cutoff_s = cutoff.to_string();
                        let since_s = args.range.since(cutoff).map(|d| d.to_string());
                        let (obs, issue) = sync_cnn_fear_greed(ctx.sources, ctx.epoch).await;
                        let mut issues = Vec::new();
                        if let Some(msg) = issue {
                            issues.push(msg);
                        }
                        let eligible: Vec<(&String, &f64)> = obs
                            .iter()
                            .filter(|(d, _)| d.as_str() <= cutoff_s.as_str())
                            .collect();
                        if eligible.is_empty() {
                            return Err(issues
                                .first()
                                .cloned()
                                .unwrap_or_else(|| "所选截止日前暂无 CNN Fear & Greed 数据".into()));
                        }
                        let round2 = |v: f64| (v * 100.0).round() / 100.0;
                        let &(latest_date, latest_score) = eligible.last().unwrap();
                        let delta_back = |steps: usize| -> Option<f64> {
                            let idx = eligible.len().checked_sub(1 + steps)?;
                            Some(round2(*latest_score - *eligible[idx].1))
                        };
                        let rows: Vec<Value> = eligible
                            .iter()
                            .filter(|(d, _)| since_s.as_ref().is_none_or(|s| d.as_str() >= s.as_str()))
                            .map(|(d, v)| {
                                json!({
                                    "date": d,
                                    "score": round2(**v),
                                    "rating": fear_greed_rating(**v),
                                })
                            })
                            .collect();
                        Ok(json!({
                            "asOf": latest_date,
                            "latestScore": round2(*latest_score),
                            "latestRating": fear_greed_rating(*latest_score),
                            "change1d": delta_back(1),
                            "change1w": delta_back(5),
                            "change1m": delta_back(21),
                            "issues": issues,
                            "rows": rows,
                        }))
                    })
                },
            ),
            SourceTool::new(
                "macro_inflation_labor",
                "查询免密钥通胀结构与官方就业指标：旧金山联储（FRBSF）核心 PCE 需求/供给/模糊驱动贡献（百分点 pp），以及美国劳工部（BLS Public API）CPI、核心 CPI、失业率、非农就业、时薪与 JOLTS 职位空缺。日期为月度观测期（YYYY-MM-01）而非实际公布日；支持单源降级并在 providerStatus / issues 标注各子源可用性。",
                SHARED,
                json!({
                    "asOf": "date",
                    "dateSemantics": "observation_period",
                    "releaseAvailabilityVerified": false,
                    "releaseLagNote": "string | null",
                    "providerStatus": {"frbsf": "string", "bls": "string"},
                    "issues": ["string"],
                    "rows": [{
                        "series_id": "string", "provider": "string", "name": "string",
                        "date": "date", "value": "number", "prev_date": "date | null",
                        "prev_value": "number | null", "change": "number | null", "unit": "string"
                    }],
                    "frbsfSeries": [{
                        "date": "date", "demand_yoy": "number | null",
                        "supply_yoy": "number | null", "ambiguous_yoy": "number | null"
                    }]
                }),
                |ctx, args: InflationLaborArgs| {
                    Box::pin(async move {
                        let cutoff = parse_cutoff(ctx.date)?;
                        let cutoff_s = cutoff.to_string();
                        let since_s = args.range.since(cutoff).map(|d| d.to_string());
                        let want_frbsf = matches!(
                            args.dataset,
                            InflationLaborDataset::All | InflationLaborDataset::Frbsf
                        );
                        let want_bls = matches!(
                            args.dataset,
                            InflationLaborDataset::All | InflationLaborDataset::Bls
                        );

                        let (frbsf_map, frbsf_issue) = if want_frbsf {
                            sync_frbsf(ctx.sources, ctx.epoch).await
                        } else {
                            (BTreeMap::new(), None)
                        };
                        let (bls_map, bls_issue) = if want_bls {
                            sync_bls(ctx.sources, ctx.epoch).await
                        } else {
                            (BTreeMap::new(), None)
                        };

                        let mut issues = Vec::new();
                        if let Some(ref msg) = frbsf_issue {
                            issues.push(msg.clone());
                        }
                        if let Some(ref msg) = bls_issue {
                            issues.push(msg.clone());
                        }

                        let round4 = |v: f64| (v * 10_000.0).round() / 10_000.0;
                        let mut rows = Vec::new();
                        let mut as_of = String::new();
                        let mut push_series =
                            |meta: &crate::sources::macro_extra::ExtraSeriesMeta,
                             source_map: &BTreeMap<String, BTreeMap<String, f64>>| {
                                let Some(obs) = source_map.get(meta.id) else {
                                    return;
                                };
                                let eligible: Vec<(&String, &f64)> = obs
                                    .iter()
                                    .filter(|(d, _)| d.as_str() <= cutoff_s.as_str())
                                    .collect();
                                let Some(&(date, val)) = eligible.last() else {
                                    return;
                                };
                                if date.as_str() > as_of.as_str() {
                                    as_of = date.clone();
                                }
                                let prev = eligible.len().checked_sub(2).map(|i| eligible[i]);
                                rows.push(json!({
                                    "series_id": meta.id,
                                    "provider": meta.provider,
                                    "name": meta.name,
                                    "date": date,
                                    "value": round4(*val),
                                    "prev_date": prev.map(|(pd, _)| pd),
                                    "prev_value": prev.map(|(_, pv)| round4(*pv)),
                                    "change": prev.map(|(_, pv)| round4(*val - *pv)),
                                    "unit": meta.unit,
                                }));
                            };

                        if want_frbsf {
                            for meta in FRBSF_SERIES {
                                push_series(meta, &frbsf_map);
                            }
                        }
                        if want_bls {
                            for meta in BLS_SERIES {
                                push_series(meta, &bls_map);
                            }
                        }

                        // Build aligned FRBSF supply/demand time series for charting.
                        let mut frbsf_dates = BTreeSet::new();
                        for id in [FRBSF_DEMAND_ID, FRBSF_SUPPLY_ID, FRBSF_AMBIGUOUS_ID] {
                            if let Some(obs) = frbsf_map.get(id) {
                                for d in obs.keys() {
                                    if d.as_str() <= cutoff_s.as_str()
                                        && since_s.as_ref().is_none_or(|s| d.as_str() >= s.as_str())
                                    {
                                        frbsf_dates.insert(d.clone());
                                    }
                                }
                            }
                        }
                        let frbsf_series: Vec<Value> = frbsf_dates
                            .into_iter()
                            .map(|d| {
                                json!({
                                    "date": d,
                                    "demand_yoy": frbsf_map.get(FRBSF_DEMAND_ID).and_then(|m| m.get(&d)).map(|v| round4(*v)),
                                    "supply_yoy": frbsf_map.get(FRBSF_SUPPLY_ID).and_then(|m| m.get(&d)).map(|v| round4(*v)),
                                    "ambiguous_yoy": frbsf_map.get(FRBSF_AMBIGUOUS_ID).and_then(|m| m.get(&d)).map(|v| round4(*v)),
                                })
                            })
                            .collect();

                        if rows.is_empty() {
                            return Err(issues.join("；").if_empty_then(
                                "所选截止日前暂无 FRBSF / BLS 宏观观测数据",
                            ));
                        }
                        let provider_status = json!({
                            "frbsf": if !want_frbsf {
                                "skipped"
                            } else if !frbsf_map.is_empty() && frbsf_issue.is_none() {
                                "ok"
                            } else if !frbsf_map.is_empty() {
                                "cached_with_error"
                            } else {
                                "error"
                            },
                            "bls": if !want_bls {
                                "skipped"
                            } else if !bls_map.is_empty() && bls_issue.is_none() {
                                "ok"
                            } else if !bls_map.is_empty() {
                                "cached_with_error"
                            } else {
                                "error"
                            },
                        });
                        let release_lag_note = if !ctx.date.trim().is_empty() {
                            Some("月度指标日期为观测期（YYYY-MM-01）而非实际统计发布日，历史截止日筛选无法证明该数据在历史当日已对外公布。")
                        } else {
                            None
                        };
                        Ok(json!({
                            "asOf": as_of,
                            "dateSemantics": "observation_period",
                            "releaseAvailabilityVerified": false,
                            "releaseLagNote": release_lag_note,
                            "providerStatus": provider_status,
                            "issues": issues,
                            "rows": rows,
                            "frbsfSeries": frbsf_series,
                        }))
                    })
                },
            ),
        ],
    }
}

trait EmptyFallback {
    fn if_empty_then(self, fallback: &str) -> String;
}

impl EmptyFallback for String {
    fn if_empty_then(self, fallback: &str) -> String {
        if self.trim().is_empty() {
            fallback.to_owned()
        } else {
            self
        }
    }
}
