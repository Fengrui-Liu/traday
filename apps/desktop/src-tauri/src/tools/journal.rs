//! Investment journal & provenance-graph tools:
//! `journal_entries`, `entity_links`, `read_journal`, `propose_journal_entry`, `propose_journal_day`.
use super::{ConnectionSource, SourceTool, ToolSpec, SHARED};
use crate::{
    calendar::{us_eastern_today, HorizonUnit},
    journal::{
        enrich_bundle_for_journal_tool, primary_comparability_key, ConditionEvalStatus, Conviction,
        JournalDayProposal, JournalEnrichScope, JournalEntry, JournalHolding, JournalProposal,
        JournalTicker, RealizationStatus, RealizationTier, ResearchDirection, ReviewVerdict,
        StalenessReason, Stance,
    },
    links::{EntityKind, EntityLinkQuery, LinkRelation},
};
use rusqlite::OptionalExtension;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ReadJournalArgs {
    #[serde(default)]
    pub(crate) symbol: Option<String>,
    #[serde(default)]
    pub(crate) session_date: Option<String>,
    #[serde(default)]
    #[schemars(range(min = 1, max = 60))]
    pub(crate) limit: Option<usize>,
}

pub(crate) fn agent_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::agent::<ReadJournalArgs>(
            "read_journal",
            "读取用户在 Traday 投资日记中的标的判断记录、独立研究方向、三档目标价与可组合预测断言（claims）、失效条件、复核日期、标的 PE/Fwd PE 与交易日分层分析。可按 symbol 或 sessionDate 筛选，支持复盘、对比历史判断或红队反驳。",
        ),
        ToolSpec::agent::<JournalProposal>(
            "propose_journal_entry",
            "当用户要求记录或更新某只标的的投资日记时调用。除立场（stance）、三档目标价、目标期限（支持 calendar_days 或 us_trading_days 美股交易日历）外，支持提交独立研究方向 direction（bullish/bearish/neutral/no_consensus；no_consensus 必须省略 conviction）、可组合 claims（distribution 情景分布含概率合计100%、condition 条件限价/失效、argument 多空论证含 pricedIn）及 methodLinks（记录引用的研究方法 id/revision）。仅供用户确认，不会直接写入数据库。",
        ),
        ToolSpec::agent::<JournalDayProposal>(
            "propose_journal_day",
            "当用户要求记录或更新某交易日的宏观研判（macroJudgments）与跨公司共享事件（sharedEvents，支持区分公开日 publishedDate 与发生日 date）时调用。仅供用户确认，不会直接写入数据库。",
        ),
    ]
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct JournalEntriesQuery {
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    stance: Option<Stance>,
    #[serde(default = "default_true")]
    only_latest: bool,
    #[serde(default)]
    only_due: bool,
    #[serde(default = "default_entries_limit")]
    #[schemars(range(min = 1, max = 200))]
    limit: usize,
}

fn default_true() -> bool {
    true
}
fn default_entries_limit() -> usize {
    60
}

#[derive(Serialize)]
struct JournalEntryRow<'a> {
    id: &'a str,
    revision: i64,
    symbol: &'a str,
    company_name: &'a str,
    session_date: &'a str,
    stance: Stance,
    previous_stance: Option<Stance>,
    direction: Option<ResearchDirection>,
    conviction: Option<Conviction>,
    anchor_price: Option<f64>,
    live_price: Option<f64>,
    live_price_date: Option<String>,
    price_source: &'static str,
    target_bear: Option<f64>,
    target_base: Option<f64>,
    target_bull: Option<f64>,
    target_horizon_days: Option<u16>,
    target_horizon_unit: HorizonUnit,
    target_date: &'a str,
    comparability_key: String,
    base_upside_pct: Option<f64>,
    holding_weight_pct: Option<f64>,
    holding_pnl_pct: Option<f64>,
    realization_status: Option<RealizationStatus>,
    realized_price: Option<f64>,
    realized_return_pct: Option<f64>,
    nearest_tier: Option<RealizationTier>,
    claims_count: usize,
    triggered_conditions: usize,
    expired_conditions: usize,
    review_date: &'a str,
    review_verdict: Option<ReviewVerdict>,
    stale_reasons: Vec<StalenessReason>,
    summary: &'a str,
    invalidation: &'a str,
    updated_at: &'a str,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EntityLinksToolArgs {
    #[serde(default)]
    kind: Option<EntityKind>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    relation: Option<LinkRelation>,
    #[serde(default = "default_links_limit")]
    #[schemars(range(min = 1, max = 200))]
    limit: usize,
}

fn default_links_limit() -> usize {
    100
}

pub(crate) fn source() -> ConnectionSource {
    ConnectionSource {
        id: "journal".into(),
        name: "投资日记".into(),
        kind: "journal",
        external: true,
        summary: "本地投资日记 · 立场、研究方向、可组合预测、目标到期兑现、持仓与溯源关系图",
        probe: Value::Null,
        tools: vec![
            SourceTool::new(
                "journal_entries",
                "读取本地投资日记记录，自动关联 stock_daily 最新收盘价（缺失时返回 null 且 price_source=missing，绝不静默拿旧锚定价冒充现价）、已同步券商持仓权重/浮盈、目标口径 comparability_key 以及按美东交易日评估的目标价到期兑现状态（pending/matured/missing_price）。支持按 symbol、stance、onlyLatest 与 onlyDue 筛选。",
                SHARED,
                json!({
                    "asOf": "date",
                    "columns": [
                        "id", "revision", "symbol", "company_name", "session_date", "stance", "previous_stance",
                        "direction", "conviction", "anchor_price", "live_price", "live_price_date",
                        "price_source", "target_bear", "target_base", "target_bull",
                        "target_horizon_days", "target_horizon_unit", "target_date",
                        "comparability_key", "base_upside_pct", "holding_weight_pct",
                        "holding_pnl_pct", "realization_status", "realized_price",
                        "realized_return_pct", "nearest_tier", "claims_count",
                        "triggered_conditions", "expired_conditions", "review_date",
                        "review_verdict", "stale_reasons", "summary", "invalidation", "updated_at"
                    ],
                    "rows": [{
                        "id": "string", "revision": "integer", "symbol": "string", "company_name": "string",
                        "session_date": "date", "stance": "string", "previous_stance": "string | null",
                        "direction": "string | null", "conviction": "string | null",
                        "anchor_price": "number | null", "live_price": "number | null",
                        "live_price_date": "date | null", "price_source": "string",
                        "target_bear": "number | null", "target_base": "number | null",
                        "target_bull": "number | null", "target_horizon_days": "integer | null",
                        "target_horizon_unit": "string", "target_date": "string",
                        "comparability_key": "string", "base_upside_pct": "number | null",
                        "holding_weight_pct": "number | null", "holding_pnl_pct": "number | null",
                        "realization_status": "string | null", "realized_price": "number | null",
                        "realized_return_pct": "number | null", "nearest_tier": "string | null",
                        "claims_count": "integer", "triggered_conditions": "integer",
                        "expired_conditions": "integer", "review_date": "string",
                        "review_verdict": "string | null", "stale_reasons": ["string"], "summary": "string",
                        "invalidation": "string", "updated_at": "string"
                    }],
                    "truncated": false
                }),
                |ctx, args: JournalEntriesQuery| {
                    Box::pin(async move {
                        let today = us_eastern_today();
                        let Some(store) = ctx.sources.store.as_ref() else {
                            return Ok(json!({
                                "asOf": today,
                                "rows": [],
                                "truncated": false
                            }));
                        };
                        let methods = store.methods(None).unwrap_or_default();
                        let protocol_updated_at = store
                            .research_protocol_stored()
                            .ok()
                            .filter(|p| p.enabled && !p.updated_at.trim().is_empty())
                            .map(|p| p.updated_at);
                        let portfolio_enabled = ctx
                            .sources
                            .source_enabled("portfolio", ctx.epoch)?;
                        let sec_enabled = ctx.sources.source_enabled("sec", ctx.epoch)?;
                        let financials_enabled =
                            ctx.sources.source_enabled("financials", ctx.epoch)?;
                        let price_sources = ctx.sources.enabled_price_sources(ctx.epoch)?;
                        let enrich_scope = JournalEnrichScope {
                            allow_portfolio: portfolio_enabled,
                            allow_sec: sec_enabled,
                            allow_financials: financials_enabled,
                            allowed_price_sources: Some(price_sources.clone()),
                        };
                        let bundle = enrich_bundle_for_journal_tool(
                            store.journal_bundle()?,
                            &ctx.sources.warehouse,
                            &methods,
                            protocol_updated_at.as_deref(),
                            &enrich_scope,
                        );
                        let today = bundle.as_of_date.clone();
                        let due_ids: BTreeSet<&str> =
                            bundle.review_due_ids.iter().map(String::as_str).collect();
                        let sym_filter = args
                            .symbol
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(crate::sources::Sources::canonical_symbol);
                        let holding_map: BTreeMap<String, &JournalHolding> = bundle
                            .holdings
                            .iter()
                            .map(|h| (crate::sources::Sources::canonical_symbol(&h.symbol), h))
                            .collect();
                        let ticker_map: BTreeMap<&str, &JournalTicker> = bundle
                            .tickers
                            .iter()
                            .map(|t| (t.symbol.as_str(), t))
                            .collect();

                        let mut latest_seen = BTreeSet::new();
                        let mut selected: Vec<&JournalEntry> = Vec::new();
                        let mut entries_sorted: Vec<&JournalEntry> = bundle.entries.iter().collect();
                        entries_sorted.sort_by(|a, b| {
                            b.session_date
                                .cmp(&a.session_date)
                                .then_with(|| b.revision.cmp(&a.revision))
                        });

                        for entry in entries_sorted {
                            if let Some(ref sym) = sym_filter {
                                if crate::sources::Sources::canonical_symbol(&entry.symbol) != *sym {
                                    continue;
                                }
                            }
                            if args.only_latest && !latest_seen.insert(entry.symbol.as_str()) {
                                continue;
                            }
                            if let Some(st) = args.stance {
                                if entry.stance != st {
                                    continue;
                                }
                            }
                            if args.only_due && !due_ids.contains(entry.id.as_str()) {
                                continue;
                            }
                            selected.push(entry);
                        }

                        let limit = args.limit.clamp(1, 200);
                        let truncated = selected.len() > limit;
                        selected.truncate(limit);

                        // Fetch latest cached local close + trade_date strictly from authorized
                        // stock_daily sources (never fall back silently to stale anchor_price or
                        // read from disabled quote providers).
                        let allow_yahoo = i64::from(price_sources.contains(&"yahoo"));
                        let allow_stooq = i64::from(price_sources.contains(&"stooq"));
                        let latest_prices: BTreeMap<String, (String, f64)> =
                            if allow_yahoo == 0 && allow_stooq == 0 {
                                BTreeMap::new()
                            } else {
                                ctx.sources
                                    .warehouse
                                    .with(|db| {
                                        let mut out = BTreeMap::new();
                                        let mut stmt = db.prepare(
                                            "SELECT trade_date, close FROM stock_daily
                                             WHERE symbol=?1
                                               AND ((?2 = 1 AND source = 'yahoo') OR (?3 = 1 AND source = 'stooq'))
                                             ORDER BY trade_date DESC LIMIT 1",
                                        )?;
                                        for entry in &selected {
                                            let canonical =
                                                crate::sources::Sources::canonical_symbol(
                                                    &entry.symbol,
                                                );
                                            if out.contains_key(&canonical) {
                                                continue;
                                            }
                                            if let Some(pair) = stmt
                                                .query_row(
                                                    rusqlite::params![
                                                        &canonical,
                                                        allow_yahoo,
                                                        allow_stooq
                                                    ],
                                                    |r| {
                                                        Ok((
                                                            r.get::<_, String>(0)?,
                                                            r.get::<_, f64>(1)?,
                                                        ))
                                                    },
                                                )
                                                .optional()?
                                            {
                                                out.insert(canonical, pair);
                                            }
                                        }
                                        Ok(out)
                                    })
                                    .unwrap_or_default()
                            };

                        let rows: Vec<JournalEntryRow<'_>> = selected
                            .into_iter()
                            .map(|e| {
                                let canonical = crate::sources::Sources::canonical_symbol(&e.symbol);
                                let live_pair = latest_prices.get(&canonical);
                                let live_price = live_pair.map(|(_, c)| *c);
                                let live_price_date = live_pair.map(|(d, _)| d.clone());
                                let price_source = if live_price.is_some() {
                                    "stock_daily"
                                } else {
                                    "missing"
                                };
                                let base_upside_pct = match (e.target_base, live_price) {
                                    (Some(b), Some(p)) if p > 0.0 => {
                                        Some((((b - p) / p) * 1000.0).round() / 10.0)
                                    }
                                    _ => None,
                                };
                                let holding = holding_map.get(&canonical).copied();
                                let ticker = ticker_map.get(e.symbol.as_str()).copied();
                                let real = bundle.realizations.get(&e.id);
                                JournalEntryRow {
                                    id: &e.id,
                                    revision: e.revision,
                                    symbol: &e.symbol,
                                    company_name: if e.company_name.is_empty() {
                                        ticker.map(|t| t.company_name.as_str()).unwrap_or("")
                                    } else {
                                        e.company_name.as_str()
                                    },
                                    session_date: &e.session_date,
                                    stance: e.stance,
                                    previous_stance: e.previous_stance,
                                    direction: e.direction,
                                    conviction: e.conviction,
                                    anchor_price: e.anchor_price,
                                    live_price: live_price.map(|v| (v * 10000.0).round() / 10000.0),
                                    live_price_date,
                                    price_source,
                                    target_bear: e.target_bear,
                                    target_base: e.target_base,
                                    target_bull: e.target_bull,
                                    target_horizon_days: e.target_horizon_days,
                                    target_horizon_unit: e.target_horizon_unit,
                                    target_date: &e.target_date,
                                    comparability_key: primary_comparability_key(e),
                                    base_upside_pct,
                                    holding_weight_pct: if portfolio_enabled {
                                        holding
                                            .and_then(|h| h.weight_pct)
                                            .or_else(|| ticker.and_then(|t| t.weight_pct))
                                    } else {
                                        None
                                    },
                                    holding_pnl_pct: if portfolio_enabled {
                                        holding.and_then(|h| h.unrealized_pnl_pct)
                                    } else {
                                        None
                                    },
                                    realization_status: real.map(|r| r.status),
                                    realized_price: real.and_then(|r| r.realized_price),
                                    realized_return_pct: real.and_then(|r| r.realized_return_pct),
                                    nearest_tier: real.and_then(|r| r.nearest_tier),
                                    claims_count: e.claims.len(),
                                    triggered_conditions: real
                                        .map(|r| {
                                            r.condition_evaluations
                                                .iter()
                                                .filter(|c| {
                                                    c.status == ConditionEvalStatus::Triggered
                                                })
                                                .count()
                                        })
                                        .unwrap_or(0),
                                    expired_conditions: real
                                        .map(|r| {
                                            r.condition_evaluations
                                                .iter()
                                                .filter(|c| {
                                                    c.status == ConditionEvalStatus::Expired
                                                })
                                                .count()
                                        })
                                        .unwrap_or(0),
                                    review_date: &e.review_date,
                                    review_verdict: e.review_verdict,
                                    stale_reasons: bundle
                                        .stale_entries
                                        .get(&e.id)
                                        .map(|s| s.reasons.clone())
                                        .unwrap_or_default(),
                                    summary: &e.summary,
                                    invalidation: &e.invalidation,
                                    updated_at: &e.updated_at,
                                }
                            })
                            .collect();

                        Ok(json!({
                            "asOf": today,
                            "rows": rows,
                            "truncated": truncated,
                        }))
                    })
                },
            ),
            SourceTool::new(
                "entity_links",
                "读取本地不可变溯源与引用关系图（日记引用研究方法、反例、支持证据、共享事件传导、组合目标依据与修订链）。支持按 kind、id、relation 筛选，适用于方法复盘与证据溯源看板。",
                SHARED,
                json!({
                    "asOf": "date",
                    "columns": [
                        "id", "from_kind", "from_id", "from_rev",
                        "to_kind", "to_id", "to_rev", "relation", "note", "created_at"
                    ],
                    "rows": [{
                        "id": "string", "from_kind": "string", "from_id": "string", "from_rev": "integer",
                        "to_kind": "string", "to_id": "string", "to_rev": "integer",
                        "relation": "string", "note": "string", "created_at": "string"
                    }],
                    "truncated": false
                }),
                |ctx, args: EntityLinksToolArgs| {
                    Box::pin(async move {
                        let today = us_eastern_today();
                        let Some(store) = ctx.sources.store.as_ref() else {
                            return Ok(json!({ "asOf": today, "rows": [], "truncated": false }));
                        };
                        let portfolio_enabled = ctx
                            .sources
                            .source_enabled("portfolio", ctx.epoch)?;
                        let sec_enabled = ctx.sources.source_enabled("sec", ctx.epoch)?;
                        let links = store.list_entity_links_filtered(
                            &EntityLinkQuery {
                                kind: args.kind,
                                id: args.id,
                                relation: args.relation,
                                limit: Some(args.limit + 1),
                            },
                            portfolio_enabled,
                            sec_enabled,
                        )?;
                        let truncated = links.len() > args.limit;
                        let rows: Vec<Value> = links
                            .into_iter()
                            .take(args.limit)
                            .map(|l| {
                                json!({
                                    "id": l.id,
                                    "from_kind": l.from_kind.as_str(),
                                    "from_id": l.from_id,
                                    "from_rev": l.from_rev,
                                    "to_kind": l.to_kind.as_str(),
                                    "to_id": l.to_id,
                                    "to_rev": l.to_rev,
                                    "relation": l.relation.as_str(),
                                    "note": l.note,
                                    "created_at": l.created_at,
                                })
                            })
                            .collect();
                        Ok(json!({
                            "asOf": today,
                            "rows": rows,
                            "truncated": truncated,
                        }))
                    })
                },
            ),
        ],
    }
}
