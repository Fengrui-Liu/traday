//! Brokerage portfolio holdings, snapshots, EWMA risk, rebalance check, plan diff,
//! sync, and versioned plan proposal tools.
use super::{ConnectionSource, SourceTool, ToolSpec, SHARED};
use crate::portfolio::{
    current_position_weights, evaluate_target_portfolio, load_risk_closes,
    portfolio_context_fingerprint, query_holdings, query_plan_diff, query_snapshots,
    risk::{
        calculate_portfolio_risk, PortfolioRiskReport, PositionWeight, ANNUALIZATION_FACTOR,
        DECAY_FACTOR, MIN_OBSERVATIONS, REBALANCE_COLUMNS, RISK_COLUMNS,
    },
    round2, validate_rebalance_current, AssetClass, Broker, ProposePortfolioPlanArgs,
    SyncPortfolioInput, PLAN_DIFF_COLUMNS,
};
use chrono::Utc;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

pub(crate) fn sync_portfolio_spec() -> ToolSpec {
    ToolSpec::agent::<SyncPortfolioInput>(
        "sync_portfolio",
        "将从用户券商 MCP 或 Connector 只读获取的真实账户净值、多币种现金和当前持仓（股票/ETF/期权/基金等）标准化写入 Traday 本地持仓仓（portfolio_holdings、portfolio_cash、portfolio_snapshots），自动与上次同步对比新增/清仓/调仓差异，并生成可一键撤销的同步回执。请务必只传入券商返回的真实持仓数据，绝不编造数字，也不传递密码、Cookie 或 Token；必须显式传入 positions 数组，若某账号当前全部清仓请显式传空数组 []，数量为 0 的已平仓行会被自动忽略。",
    )
}

pub(crate) fn propose_portfolio_plan_spec() -> ToolSpec {
    ToolSpec::agent::<ProposePortfolioPlanArgs>(
        "propose_portfolio_plan",
        "提交一份可持久化版本化的目标组合配置方案供用户确认（包含上期目标 vs 当前实盘 vs 本期目标三方对照、EWMA 波动率变化、可比口径 BASE 情景收益桥）。必须传入从 portfolio_holdings 或 portfolio_rebalance_check 读取到的最新 contextFingerprint（持仓或策略变动将拒收防陈旧），必须显式覆盖所有当前非零股票持仓（清仓写 0），股票目标权重 + 现金目标权重必须合计 100%，且严禁违反已启用的 strict 组合约束或 PolicyClause。仅供确认，不会直接落库或下单。",
    )
}

fn default_holdings_limit() -> usize {
    200
}
fn default_snapshots_limit() -> usize {
    90
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct QueryHoldingsArgs {
    #[serde(default)]
    pub(crate) broker: Option<Broker>,
    #[serde(default)]
    pub(crate) account_id: Option<String>,
    #[serde(default)]
    pub(crate) symbol: Option<String>,
    #[serde(default)]
    pub(crate) asset_class: Option<AssetClass>,
    #[serde(default = "default_holdings_limit")]
    #[schemars(range(min = 1, max = 500))]
    pub(crate) limit: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct QuerySnapshotsArgs {
    #[serde(default)]
    pub(crate) broker: Option<Broker>,
    #[serde(default)]
    pub(crate) account_id: Option<String>,
    #[serde(default = "default_snapshots_limit")]
    #[schemars(range(min = 1, max = 365))]
    pub(crate) limit: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PortfolioRiskArgs {
    #[serde(default)]
    broker: Option<Broker>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    #[schemars(length(max = 80))]
    positions: Vec<PositionWeight>,
    #[serde(default)]
    #[schemars(length(max = 80))]
    previous_positions: Vec<PositionWeight>,
    #[serde(default)]
    previous_volatility_pct: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TargetAllocationInput {
    #[schemars(length(min = 1, max = 36))]
    symbol: String,
    #[schemars(range(min = 0.0, max = 100.0))]
    target_weight_pct: f64,
    #[serde(default)]
    #[schemars(length(max = 600))]
    rationale: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RebalanceCheckArgs {
    #[serde(default)]
    broker: Option<Broker>,
    #[serde(default)]
    account_id: Option<String>,
    #[schemars(range(min = 0.0, max = 100.0))]
    cash_target_weight_pct: f64,
    #[schemars(length(max = 100))]
    target_allocations: Vec<TargetAllocationInput>,
    #[serde(default)]
    constraints: Option<crate::methods::PortfolioConstraints>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanDiffQueryArgs {
    #[serde(default)]
    broker: Option<Broker>,
    #[serde(default)]
    account_id: Option<String>,
}

pub(crate) fn source() -> ConnectionSource {
    ConnectionSource {
        id: "portfolio".into(),
        name: "持仓组合".into(),
        kind: "portfolio",
        external: true,
        summary: "本地券商持仓仓 · 多账户持仓、多币种现金与历史净值快照",
        probe: Value::Null,
        tools: vec![
            SourceTool::new(
                "portfolio_holdings",
                "读取本地已同步的券商最新持仓明细、账户净值汇总与多币种现金余额，支持按券商 broker、账号 accountId、标的 symbol 或资产类别 assetClass 筛选。",
                SHARED,
                json!({
                    "asOf": "date",
                    "accounts": [{
                        "account_key": "string", "broker": "string", "account_id": "string",
                        "account_name": "string", "base_currency": "string", "as_of": "date",
                        "net_liquidation": "number | null", "total_cash": "number | null",
                        "market_value": "number | null", "unrealized_pnl": "number | null",
                        "day_pnl": "number | null", "positions_count": "integer"
                    }],
                    "cashBalances": [{
                        "account_key": "string", "broker": "string", "currency": "string",
                        "amount": "number", "base_equivalent": "number | null"
                    }],
                    "columns": ["string"],
                    "rows": [{
                        "account_key": "string", "broker": "string", "account_id": "string",
                        "symbol": "string", "underlying": "string", "name": "string",
                        "asset_class": "string", "market": "string", "currency": "string",
                        "quantity": "number", "avg_cost": "number | null",
                        "market_price": "number | null", "cost_basis": "number | null",
                        "market_value": "number | null", "unrealized_pnl": "number | null",
                        "unrealized_pnl_pct": "number | null", "day_pnl": "number | null",
                        "weight_pct": "number | null", "expiry": "string | null",
                        "strike": "number | null", "put_call": "string | null",
                        "as_of": "date"
                    }],
                    "truncated": false
                }),
                |ctx, args: QueryHoldingsArgs| {
                    Box::pin(async move {
                        let broker = args.broker;
                        let account_id = args.account_id.clone();
                        let mut out = query_holdings(&ctx.sources.warehouse, args, ctx.caller)?;
                        if let Ok(fp) = portfolio_context_fingerprint(
                            &ctx.sources.warehouse,
                            ctx.sources.store.as_ref(),
                            broker,
                            account_id.as_deref(),
                        ) {
                            out["contextFingerprint"] = json!(fp);
                        }
                        Ok(out)
                    })
                },
            ),
            SourceTool::new(
                "portfolio_snapshots",
                "读取本地已同步的账户历史净值、现金与浮盈快照曲线（按日期升序排列），支持按 broker、accountId 筛选，适用于组合净值走势图与仓位变化复盘。",
                SHARED,
                json!({
                    "asOf": "date",
                    "columns": ["string"],
                    "rows": [{
                        "account_key": "string", "as_of": "date", "broker": "string",
                        "account_id": "string", "account_name": "string", "account_type": "string",
                        "base_currency": "string", "net_liquidation": "number | null",
                        "total_cash": "number | null", "market_value": "number | null",
                        "unrealized_pnl": "number | null", "realized_pnl": "number | null",
                        "day_pnl": "number | null", "buying_power": "number | null",
                        "twr_pct": "number | null",
                        "positions_count": "integer"
                    }],
                    "truncated": false
                }),
                |ctx, args: QuerySnapshotsArgs| {
                    Box::pin(async move {
                        query_snapshots(&ctx.sources.warehouse, args, ctx.caller)
                    })
                },
            ),
            SourceTool::new(
                "portfolio_risk",
                "基于 EWMA 对数收益协方差矩阵（λ=0.94，至少 120 个共同交易日且 80% 仓位覆盖）计算当前持仓（或传入 positions）的组合年化波动率、单股边际风险贡献占比、两两相关性，并支持对照 previousPositions 拆解市场效应与调仓效应。数据不足时诚实返回 insufficient_data 与缺口说明，绝不编造数字。",
                SHARED,
                json!({
                    "asOf": "date",
                    "status": "available | insufficient_data",
                    "annualizedVolatilityPct": "number | null",
                    "observationCount": "integer",
                    "coveragePct": "number",
                    "dominantSymbol": "string | null",
                    "changePctPoint": "number | null",
                    "marketEffectPctPoint": "number | null",
                    "allocationEffectPctPoint": "number | null",
                    "correlations": [{"left": "string", "right": "string", "correlation": "number", "observations": "integer"}],
                    "issues": ["string"],
                    "columns": RISK_COLUMNS,
                    "rows": [{
                        "symbol": "string", "weight_pct": "number",
                        "annualized_contribution_pct": "number", "share_pct": "number",
                        "share_change_pct_point": "number | null"
                    }],
                    "truncated": false
                }),
                |ctx, args: PortfolioRiskArgs| {
                    Box::pin(async move {
                        let positions = if !args.positions.is_empty() {
                            args.positions
                        } else {
                            let current = current_position_weights(
                                &ctx.sources.warehouse,
                                args.broker,
                                args.account_id.as_deref(),
                            )?;
                            if !current.unweighted_symbols.is_empty()
                                || !current.unsupported_option_symbols.is_empty()
                            {
                                let risky_weight_pct = round2(
                                    current
                                        .weights
                                        .iter()
                                        .map(|p| p.weight_pct.abs())
                                        .sum::<f64>(),
                                );
                                let mut issues = Vec::new();
                                if !current.unweighted_symbols.is_empty() {
                                    issues.push(format!(
                                        "Portfolio weights are unavailable for active holding(s): {} (for example, multi-currency accounts without a common base NAV or missing market value). Filter by broker/accountId or pass explicit positions.",
                                        current.unweighted_symbols.join(", ")
                                    ));
                                }
                                if !current.unsupported_option_symbols.is_empty() {
                                    issues.push(format!(
                                        "Option position(s) are not supported by linear EWMA equity covariance: {}. Filter to an equity-only account or pass explicit positions.",
                                        current.unsupported_option_symbols.join(", ")
                                    ));
                                }
                                let report = PortfolioRiskReport {
                                    as_of_date: current
                                        .latest_as_of
                                        .unwrap_or_else(|| Utc::now().date_naive().to_string()),
                                    status: "insufficient_data",
                                    model: "EWMA_LOG_RETURN",
                                    decay_factor: DECAY_FACTOR,
                                    annualization_factor: ANNUALIZATION_FACTOR,
                                    minimum_observations: MIN_OBSERVATIONS,
                                    risky_weight_pct,
                                    coverage_pct: 0.0,
                                    issues,
                                    ..Default::default()
                                };
                                return Ok(report.into_tool_value());
                            }
                            current.weights
                        };
                        let prev = (!args.previous_positions.is_empty())
                            .then_some(args.previous_positions.as_slice());
                        let (closes, as_of) = load_risk_closes(
                            ctx.sources,
                            ctx.epoch,
                            positions
                                .iter()
                                .chain(prev.into_iter().flatten())
                                .map(|p| p.symbol.clone()),
                        )
                        .await;
                        let report = calculate_portfolio_risk(
                            &as_of,
                            &positions,
                            &closes,
                            prev,
                            args.previous_volatility_pct,
                        );
                        Ok(report.into_tool_value())
                    })
                },
            ),
            SourceTool::new(
                "portfolio_rebalance_check",
                "对照当前已同步持仓与用户投资画像中的结构化组合约束（最小/最大单股权重、持仓数、新建/调整数、单边换手上限、单股变化上限），评估目标配置方案（股票目标权重 + 现金目标权重 = 100%）的合规性、调仓明细，并对比调仓前后的 EWMA 组合年化波动率。严格限制（strict）下超限必须返回 passed=false 且不可自行豁免。",
                SHARED,
                json!({
                    "asOf": "date",
                    "mode": "none | guidance | strict",
                    "passed": "boolean",
                    "metrics": {
                        "holdings": "integer", "newPositions": "integer",
                        "adjustedPositions": "integer", "oneWayTurnoverPct": "number",
                        "largestWeightChangePctPoints": "number", "cashTargetWeightPct": "number"
                    },
                    "violations": ["string"],
                    "currentVolatilityPct": "number | null",
                    "proposedVolatilityPct": "number | null",
                    "volatilityDeltaPp": "number | null",
                    "riskIssues": ["string"],
                    "columns": REBALANCE_COLUMNS,
                    "rows": [{
                        "symbol": "string", "current_weight_pct": "number",
                        "target_weight_pct": "number", "weight_delta_pp": "number",
                        "action": "string", "rationale": "string"
                    }],
                    "truncated": false
                }),
                |ctx, args: RebalanceCheckArgs| {
                    Box::pin(async move {
                        let current = current_position_weights(
                            &ctx.sources.warehouse,
                            args.broker,
                            args.account_id.as_deref(),
                        )?;
                        validate_rebalance_current(&current)?;
                        let targets: Vec<(String, f64, String)> = args
                            .target_allocations
                            .into_iter()
                            .map(|t| (t.symbol, t.target_weight_pct, t.rationale))
                            .collect();
                        let outcome = evaluate_target_portfolio(
                            ctx.sources,
                            ctx.epoch,
                            ctx.sources.store.as_ref(),
                            args.broker,
                            args.account_id.as_deref(),
                            &current.weights,
                            &targets,
                            args.cash_target_weight_pct,
                            args.constraints,
                        )
                        .await?;
                        let fp = portfolio_context_fingerprint(
                            &ctx.sources.warehouse,
                            ctx.sources.store.as_ref(),
                            args.broker,
                            args.account_id.as_deref(),
                        )
                        .unwrap_or_default();
                        let mut out = json!({
                            "asOf": outcome.as_of,
                            "contextFingerprint": fp,
                            "mode": outcome.eval.mode,
                            "passed": outcome.eval.passed,
                            "constraints": outcome.constraints,
                            "metrics": outcome.eval.metrics,
                            "violations": outcome.eval.violations,
                            "currentVolatilityPct": outcome.risk.previous_annualized_volatility_pct,
                            "proposedVolatilityPct": outcome.risk.annualized_volatility_pct,
                            "volatilityDeltaPp": outcome.risk.allocation_effect_pct_point,
                            "riskStatus": outcome.risk.status,
                            "riskIssues": outcome.risk.issues,
                            "columns": REBALANCE_COLUMNS,
                            "rows": outcome.eval.rows,
                            "truncated": false
                        });
                        if let Some(strict_c) = outcome.saved_strict_constraints {
                            out["savedStrictConstraints"] = json!(strict_c);
                        }
                        Ok(out)
                    })
                },
            ),
            SourceTool::new(
                "portfolio_plan_diff",
                "读取最新已保存的目标组合方案，与当前已同步实盘持仓及上一版目标进行三方对照（区分目标变动 target_delta_pp 与实盘配置差额 allocation_gap_pp），并按可比日记口径计算 BASE 情景收益桥。适用于 OpenUI 组合看板。",
                SHARED,
                json!({
                    "asOf": "date",
                    "hasPlan": "boolean",
                    "planId": "string | null",
                    "planRevision": "integer | null",
                    "title": "string | null",
                    "cashTargetWeightPct": "number | null",
                    "columns": PLAN_DIFF_COLUMNS,
                    "rows": [{
                        "symbol": "string",
                        "previous_target_weight_pct": "number | null",
                        "current_weight_pct": "number",
                        "target_weight_pct": "number",
                        "target_delta_pp": "number | null",
                        "allocation_gap_pp": "number",
                        "action": "string",
                        "rationale": "string",
                        "base_scenario_return_pct": "number | null",
                        "current_contribution_pct": "number | null",
                        "proposed_contribution_pct": "number | null"
                    }],
                    "truncated": false
                }),
                |ctx, args: PlanDiffQueryArgs| {
                    Box::pin(async move {
                        let journal_enabled = ctx.sources.source_enabled("journal", ctx.epoch)?;
                        let price_sources = ctx.sources.enabled_price_sources(ctx.epoch)?;
                        let journal_store = if journal_enabled {
                            ctx.sources.store.as_ref()
                        } else {
                            None
                        };
                        query_plan_diff(
                            &ctx.sources.warehouse,
                            journal_store,
                            args.broker,
                            args.account_id.as_deref(),
                            Some(price_sources.as_slice()),
                        )
                    })
                },
            ),
        ],
    }
}
