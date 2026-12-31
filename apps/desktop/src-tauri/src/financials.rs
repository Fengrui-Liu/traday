//! AI-analyzed company financials warehouse: 33 preset accounting & guidance fields,
//! dynamic industry KPIs, automated unit/accounting guardrails, SEC XBRL cross-check,
//! Point-in-Time views, and atomic one-click batch undo.
mod schema;
mod store;

pub(crate) use schema::{PUBLIC_FINANCIAL_COLUMNS, PUBLIC_METRIC_COLUMNS};

use crate::{
    model::Result,
    sources::Sources,
    tools::{parse_validated, ConnectionSource, SourceTool, ToolSpec, SHARED},
    warehouse::Warehouse,
};
use chrono::{NaiveDate, Utc};
use rusqlite::{params, OptionalExtension};
use schema::{
    Basis, BatchSnapshot, FinancialKey, FinancialRecordInput, FiscalPeriod, MetricKey,
    QueryFinancialsArgs, SaveBatchInput, StoredFinancial, StoredMetric, Verification,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use store::{query_stored, read_one_financial, read_one_metric, upsert_financial, upsert_metric};

pub fn save_tool_definition() -> ToolSpec {
    ToolSpec::agent::<SaveBatchInput>(
        "save_company_financials",
        "将分析核实后的公司财报数据直接写入本地数据仓库（company_financials 预设宽表 + company_financial_metrics 动态行业指标表），供后续看板、SQL 查询、日记和回测零 Token 复用。支持一次提交 1 至 8 期财报。请务必通过 amountUnit 指定金额单位（如财报表头为 in millions 则传 millions），宿主会自动换算为标准原始币种数值并执行日期、量级连续性、现金流与利润率交叉校验；未披露的字段传 null，不得编造 0。",
    )
}

pub fn source() -> ConnectionSource {
    ConnectionSource {
        id: "financials".into(),
        name: "公司财报库".into(),
        kind: "financials",
        external: true,
        summary: "本地结构化财报仓 · 33 项三表/指引预设字段 + 动态行业指标",
        probe: Value::Null,
        tools: vec![SourceTool::new(
            "company_financials",
            "读取已入仓的公司财报（含 33 项三表/现金流/指引预设字段及行业自定义指标 extraMetrics），严格按披露日 filed_date <= cutoff 过滤，支持 1 至 6 只美股/ADR 多期对比。",
            SHARED,
            json!({
                "asOf": "date",
                "rows": [{
                    "symbol": "string", "fiscal_year": "integer", "fiscal_period": "string",
                    "basis": "string", "period_end": "date", "filed_date": "date",
                    "currency": "string", "revenue": "number | null", "gross_profit": "number | null",
                    "operating_income": "number | null", "net_income": "number | null",
                    "eps_diluted": "number | null", "operating_cash_flow": "number | null",
                    "capex": "number | null", "free_cash_flow": "number | null",
                    "gross_margin_pct": "number | null", "operating_margin_pct": "number | null",
                    "net_margin_pct": "number | null", "fcf_margin_pct": "number | null",
                    "verification": "string"
                }]
            }),
            |ctx, args: QueryFinancialsArgs| {
                Box::pin(async move {
                    let mut tickers = Vec::new();
                    let mut seen = BTreeSet::new();
                    for raw in args.symbols {
                        let sym = Sources::validated_equity_symbol(raw.trim().replace('.', "-"))?;
                        if seen.insert(sym.clone()) {
                            tickers.push(sym);
                        }
                    }
                    if tickers.is_empty() || tickers.len() > 6 {
                        return Err("请提供 1 至 6 个不重复的股票代码".into());
                    }
                    let cutoff = if ctx.date.is_empty() {
                        Utc::now().date_naive().to_string()
                    } else {
                        NaiveDate::parse_from_str(ctx.date, "%Y-%m-%d")
                            .map_err(|_| "请选择有效的财报披露截止日")?
                            .to_string()
                    };
                    query_stored(
                        &ctx.sources.warehouse,
                        &tickers,
                        args.basis,
                        args.period_type,
                        args.limit.clamp(1, 24),
                        args.include_metrics,
                        &cutoff,
                    )
                })
            },
        )],
    }
}

fn finite(v: Option<f64>, field: &str) -> Result<Option<f64>> {
    match v {
        None => Ok(None),
        Some(n) if n.is_finite() => Ok(Some(n)),
        Some(_) => Err(format!("字段 {field} 包含非有限数值")),
    }
}

fn scale_opt(v: Option<f64>, mult: f64, field: &str) -> Result<Option<f64>> {
    Ok(finite(v, field)?.map(|n| n * mult))
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn check_or_derive_margin(
    provided: Option<f64>,
    num: Option<f64>,
    rev: Option<f64>,
    name: &str,
) -> Result<Option<f64>> {
    let provided = finite(provided, name)?;
    let computed = match (num, rev) {
        (Some(n), Some(r)) if r > 0.0 => Some(round2((n / r) * 100.0)),
        _ => None,
    };
    match (provided, computed) {
        (Some(p), Some(c)) if (p - c).abs() > 1.5 => Err(format!(
            "{name} 校验不一致：上报为 {p:.2}%，但按金额计算为 {c:.2}%，请核对分子/分母或 amountUnit 后重试"
        )),
        (Some(p), _) => Ok(Some(round2(p))),
        (None, Some(c)) => Ok(Some(c)),
        (None, None) => Ok(None),
    }
}

fn validate_metric_key(raw: &str) -> Result<String> {
    let key = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let ok = (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && key.as_bytes()[0].is_ascii_lowercase();
    if !ok {
        return Err(format!(
            "扩展指标 key 无效：{raw}（仅允许小写字母、数字和下划线，且以字母开头）"
        ));
    }
    Ok(key)
}

fn prepare_record(
    rec: FinancialRecordInput,
    today: NaiveDate,
    batch_id: &str,
    observed_at: &str,
    reported_by: &str,
    seen_pks: &mut BTreeSet<(String, i64, FiscalPeriod, Basis)>,
) -> Result<(StoredFinancial, Vec<StoredMetric>)> {
    let symbol = Sources::validated_equity_symbol(rec.symbol.trim().replace('.', "-"))?;
    let period_end = NaiveDate::parse_from_str(rec.period_end.trim(), "%Y-%m-%d")
        .map_err(|_| format!("{symbol} 的 periodEnd 格式应为 YYYY-MM-DD"))?;
    let filed_date = NaiveDate::parse_from_str(rec.filed_date.trim(), "%Y-%m-%d")
        .map_err(|_| format!("{symbol} 的 filedDate 格式应为 YYYY-MM-DD"))?;
    if filed_date < period_end {
        return Err(format!(
            "{symbol} FY{} {} 的披露日 ({filed_date}) 早于财季结束日 ({period_end})",
            rec.fiscal_year,
            rec.fiscal_period.as_str()
        ));
    }
    if filed_date > today {
        return Err(format!(
            "{symbol} 的披露日 ({filed_date}) 不能晚于今天 ({today})"
        ));
    }
    let period_start = match rec
        .period_start
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => {
            let d = NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .map_err(|_| format!("{symbol} 的 periodStart 格式应为 YYYY-MM-DD"))?;
            if d >= period_end {
                return Err(format!("{symbol} 的 periodStart 必须早于 periodEnd"));
            }
            Some(d.to_string())
        }
        None => None,
    };
    let currency = rec.currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(format!(
            "{symbol} 的币种 currency 须为 3 位字母代码（如 USD、TWD、EUR）"
        ));
    }
    let accession = rec.accession.trim().to_owned();
    let source_url = rec.source_url.trim().to_owned();
    let notes = rec.notes.trim().to_owned();
    if !source_url.is_empty()
        && !source_url.starts_with("https://")
        && !source_url.starts_with("http://")
    {
        return Err(format!("{symbol} 的 sourceUrl 必须为 http(s) 链接"));
    }
    if accession.is_empty() && source_url.is_empty() && notes.is_empty() {
        return Err(format!(
            "{symbol} FY{} {} 缺少溯源信息：请至少填写 accession、sourceUrl 或 notes",
            rec.fiscal_year,
            rec.fiscal_period.as_str()
        ));
    }
    if !seen_pks.insert((
        symbol.clone(),
        rec.fiscal_year,
        rec.fiscal_period,
        rec.basis,
    )) {
        return Err(format!(
            "同批次包含重复期次：{symbol} FY{} {} ({})",
            rec.fiscal_year,
            rec.fiscal_period.as_str(),
            rec.basis.as_str()
        ));
    }

    let mult = rec.amount_unit.multiplier();
    let shares_mult = rec.shares_unit.multiplier();

    let revenue = scale_opt(rec.revenue, mult, "revenue")?;
    let cost_of_revenue = scale_opt(rec.cost_of_revenue, mult, "costOfRevenue")?;
    let gross_profit = scale_opt(rec.gross_profit, mult, "grossProfit")?;
    let r_and_d = scale_opt(rec.r_and_d, mult, "rAndD")?;
    let sga = scale_opt(rec.sga, mult, "sga")?;
    let operating_income = scale_opt(rec.operating_income, mult, "operatingIncome")?;
    let ebitda = scale_opt(rec.ebitda, mult, "ebitda")?;
    let net_income = scale_opt(rec.net_income, mult, "netIncome")?;
    let eps_basic = finite(rec.eps_basic, "epsBasic")?;
    let eps_diluted = finite(rec.eps_diluted, "epsDiluted")?;
    let sbc = scale_opt(rec.sbc, mult, "sbc")?;

    let operating_cash_flow = scale_opt(rec.operating_cash_flow, mult, "operatingCashFlow")?;
    // Normalize CapEx to positive outflow so FCF = OCF - CapEx stays consistent.
    let capex = scale_opt(rec.capex, mult, "capex")?.map(f64::abs);
    let free_cash_flow = match (
        scale_opt(rec.free_cash_flow, mult, "freeCashFlow")?,
        operating_cash_flow,
        capex,
    ) {
        (Some(fcf), Some(ocf), Some(cx)) => {
            let expected = ocf - cx;
            let tol = (ocf.abs() * 0.15).max(5_000_000.0);
            if (fcf - expected).abs() > tol {
                return Err(format!(
                    "{symbol} FY{} {} 的自由现金流校验不一致：freeCashFlow={fcf:.0}，但 OCF({ocf:.0}) - CapEx({cx:.0}) = {expected:.0}，请核对符号或 amountUnit",
                    rec.fiscal_year,
                    rec.fiscal_period.as_str()
                ));
            }
            Some(fcf)
        }
        (Some(fcf), _, _) => Some(fcf),
        (None, Some(ocf), Some(cx)) => Some(ocf - cx),
        (None, _, _) => None,
    };
    let share_buybacks = scale_opt(rec.share_buybacks, mult, "shareBuybacks")?.map(f64::abs);
    let dividends_paid = scale_opt(rec.dividends_paid, mult, "dividendsPaid")?.map(f64::abs);

    let cash_and_short_term_investments = scale_opt(
        rec.cash_and_short_term_investments,
        mult,
        "cashAndShortTermInvestments",
    )?;
    let total_debt = scale_opt(rec.total_debt, mult, "totalDebt")?;
    let accounts_receivable = scale_opt(rec.accounts_receivable, mult, "accountsReceivable")?;
    let inventory = scale_opt(rec.inventory, mult, "inventory")?;
    let deferred_revenue = scale_opt(rec.deferred_revenue, mult, "deferredRevenue")?;
    let total_assets = scale_opt(rec.total_assets, mult, "totalAssets")?;
    let total_liabilities = scale_opt(rec.total_liabilities, mult, "totalLiabilities")?;
    let stockholders_equity = scale_opt(rec.stockholders_equity, mult, "stockholdersEquity")?;
    let shares_diluted = scale_opt(rec.shares_diluted, shares_mult, "sharesDiluted")?;

    let guidance_revenue_low = scale_opt(rec.guidance_revenue_low, mult, "guidanceRevenueLow")?;
    let guidance_revenue_high = scale_opt(rec.guidance_revenue_high, mult, "guidanceRevenueHigh")?;
    if let (Some(lo), Some(hi)) = (guidance_revenue_low, guidance_revenue_high) {
        if lo > hi {
            return Err(format!(
                "{symbol} 的 guidanceRevenueLow 不能大于 guidanceRevenueHigh"
            ));
        }
    }
    let guidance_eps_low = finite(rec.guidance_eps_low, "guidanceEpsLow")?;
    let guidance_eps_high = finite(rec.guidance_eps_high, "guidanceEpsHigh")?;
    if let (Some(lo), Some(hi)) = (guidance_eps_low, guidance_eps_high) {
        if lo > hi {
            return Err(format!(
                "{symbol} 的 guidanceEpsLow 不能大于 guidanceEpsHigh"
            ));
        }
    }

    let gross_margin_pct = check_or_derive_margin(
        rec.gross_margin_pct,
        gross_profit,
        revenue,
        "grossMarginPct",
    )?;
    let operating_margin_pct = check_or_derive_margin(
        rec.operating_margin_pct,
        operating_income,
        revenue,
        "operatingMarginPct",
    )?;
    let net_margin_pct =
        check_or_derive_margin(rec.net_margin_pct, net_income, revenue, "netMarginPct")?;
    let fcf_margin_pct =
        check_or_derive_margin(rec.fcf_margin_pct, free_cash_flow, revenue, "fcfMarginPct")?;

    let numeric_fields = [
        revenue,
        cost_of_revenue,
        gross_profit,
        r_and_d,
        sga,
        operating_income,
        ebitda,
        net_income,
        eps_basic,
        eps_diluted,
        sbc,
        operating_cash_flow,
        capex,
        free_cash_flow,
        share_buybacks,
        dividends_paid,
        cash_and_short_term_investments,
        total_debt,
        accounts_receivable,
        inventory,
        deferred_revenue,
        total_assets,
        total_liabilities,
        stockholders_equity,
        shares_diluted,
        gross_margin_pct,
        operating_margin_pct,
        net_margin_pct,
        fcf_margin_pct,
        guidance_revenue_low,
        guidance_revenue_high,
        guidance_eps_low,
        guidance_eps_high,
    ];
    let has_any_metric =
        numeric_fields.iter().any(Option::is_some) || !rec.extra_metrics.is_empty();
    if !has_any_metric {
        return Err(format!(
            "{symbol} FY{} {} 至少需要提供一项有效财务或指引数值",
            rec.fiscal_year,
            rec.fiscal_period.as_str()
        ));
    }

    let mut metrics = Vec::with_capacity(rec.extra_metrics.len());
    let mut seen_mkeys = BTreeSet::new();
    for m in rec.extra_metrics {
        if !m.value.is_finite() {
            return Err(format!("扩展指标 {} 的数值无效", m.key));
        }
        let mkey = validate_metric_key(&m.key)?;
        if !seen_mkeys.insert(mkey.clone()) {
            return Err(format!("同条财报中扩展指标 key 重复：{mkey}"));
        }
        metrics.push(StoredMetric {
            symbol: symbol.clone(),
            fiscal_year: rec.fiscal_year,
            fiscal_period: rec.fiscal_period,
            basis: rec.basis,
            metric_key: mkey,
            filed_date: filed_date.to_string(),
            metric_label: m.label.trim().to_owned(),
            metric_group: m.group.trim().to_owned(),
            value: m.value,
            unit: m.unit.trim().to_owned(),
            source_url: source_url.clone(),
            note: m.note.trim().to_owned(),
            batch_id: batch_id.to_owned(),
            observed_at: observed_at.to_owned(),
        });
    }

    let row = StoredFinancial {
        symbol,
        fiscal_year: rec.fiscal_year,
        fiscal_period: rec.fiscal_period,
        basis: rec.basis,
        period_start,
        period_end: period_end.to_string(),
        filed_date: filed_date.to_string(),
        currency,
        form: rec.form.trim().to_owned(),
        revenue,
        cost_of_revenue,
        gross_profit,
        r_and_d,
        sga,
        operating_income,
        ebitda,
        net_income,
        eps_basic,
        eps_diluted,
        sbc,
        operating_cash_flow,
        capex,
        free_cash_flow,
        share_buybacks,
        dividends_paid,
        cash_and_short_term_investments,
        total_debt,
        accounts_receivable,
        inventory,
        deferred_revenue,
        total_assets,
        total_liabilities,
        stockholders_equity,
        shares_diluted,
        gross_margin_pct,
        operating_margin_pct,
        net_margin_pct,
        fcf_margin_pct,
        guidance_revenue_low,
        guidance_revenue_high,
        guidance_eps_low,
        guidance_eps_high,
        accession,
        source_url,
        source_type: rec.source_type,
        reported_by: reported_by.to_owned(),
        verification: Verification::AiExtracted,
        notes,
        batch_id: batch_id.to_owned(),
        observed_at: observed_at.to_owned(),
    };
    Ok((row, metrics))
}

/// Rejects >50x intra-batch revenue swings for the same symbol, currency, and period class.
fn check_intra_batch_magnitude(rows: &[StoredFinancial]) -> Result<()> {
    for i in 0..rows.len() {
        for j in (i + 1)..rows.len() {
            let a = &rows[i];
            let b = &rows[j];
            if a.symbol == b.symbol
                && a.currency == b.currency
                && a.fiscal_period.is_annual() == b.fiscal_period.is_annual()
            {
                if let (Some(ra), Some(rb)) = (a.revenue, b.revenue) {
                    if ra > 0.0 && rb > 0.0 && (ra.max(rb) / ra.min(rb)) > 50.0 {
                        return Err(format!(
                            "{} 同批次营收量级差异超过 50 倍（FY{} {}={ra:.0} vs FY{} {}={rb:.0}），请核对 amountUnit 是否混用了 millions 与 ones",
                            a.symbol,
                            a.fiscal_year,
                            a.fiscal_period.as_str(),
                            b.fiscal_year,
                            b.fiscal_period.as_str()
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Runs DB magnitude continuity checks and SEC XBRL cross-verification, returning
/// `Ok(Err(validation_msg))` on guardrail failure and `Ok(Ok(sec_matched_count))` on success.
fn check_db_and_sec_guards(
    db: &rusqlite::Connection,
    rows: &mut [StoredFinancial],
) -> rusqlite::Result<Result<usize>> {
    let mut matched_sec_count = 0usize;
    for row in rows {
        if let Some(rev) = row.revenue.filter(|v| *v > 0.0) {
            let existing_rev: Option<f64> = db
                .query_row(
                    "SELECT revenue FROM _company_financials
                     WHERE symbol=?1 AND currency=?2 AND revenue > 0
                       AND (fiscal_period='FY') = ?3
                       AND NOT (fiscal_year=?4 AND fiscal_period=?5 AND basis=?6)
                     ORDER BY period_end DESC LIMIT 1",
                    params![
                        row.symbol,
                        row.currency,
                        row.fiscal_period.is_annual(),
                        row.fiscal_year,
                        row.fiscal_period.as_str(),
                        row.basis.as_str()
                    ],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(prev) = existing_rev {
                if (rev.max(prev) / rev.min(prev)) > 50.0 {
                    return Ok(Err(format!(
                        "{} FY{} {} 上报营收 ({rev:.0}) 与库中已有期次 ({prev:.0}) 量级相差超过 50 倍，请核对 amountUnit",
                        row.symbol,
                        row.fiscal_year,
                        row.fiscal_period.as_str()
                    )));
                }
            }
        }
        // Cross-verify against cached SEC XBRL _filings when accession matches
        if !row.accession.is_empty() && row.currency == "USD" && row.basis == Basis::Gaap {
            type SecAmounts = (Option<i64>, Option<i64>, Option<i64>, Option<i64>);
            let sec_row: Option<SecAmounts> = db
                .query_row(
                    "SELECT revenue, gross_profit, cumulative_revenue, cumulative_gross_profit
                     FROM _filings WHERE symbol=?1 AND accession=?2",
                    params![row.symbol, row.accession],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            if let Some((d_rev, d_gp, c_rev, c_gp)) = sec_row {
                let (target_rev, target_gp) = if row.fiscal_period.is_annual() {
                    (c_rev.or(d_rev), c_gp.or(d_gp))
                } else {
                    (d_rev, d_gp)
                };
                let rev_ok = match (row.revenue, target_rev) {
                    (Some(a), Some(b)) if b > 0 => ((a - b as f64).abs() / b as f64) <= 0.005,
                    _ => false,
                };
                let gp_ok = match (row.gross_profit, target_gp) {
                    (Some(a), Some(b)) if b != 0 => {
                        ((a - b as f64).abs() / (b as f64).abs()) <= 0.005
                    }
                    (None, _) => true,
                    _ => false,
                };
                if rev_ok && gp_ok {
                    row.verification = Verification::SecMatched;
                    matched_sec_count += 1;
                }
            }
        }
    }
    Ok(Ok(matched_sec_count))
}

pub fn save_batch(warehouse: &Warehouse, args: Value, reported_by: &str) -> Result<Value> {
    let input: SaveBatchInput = parse_validated(args)?;
    let today = Utc::now().date_naive();
    let observed_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let batch_id = uuid::Uuid::new_v4().to_string();

    let mut prepared_rows: Vec<StoredFinancial> = Vec::with_capacity(input.records.len());
    let mut prepared_metrics: Vec<StoredMetric> = Vec::new();
    let mut seen_pks = BTreeSet::new();

    for rec in input.records {
        let (row, metrics) = prepare_record(
            rec,
            today,
            &batch_id,
            &observed_at,
            reported_by,
            &mut seen_pks,
        )?;
        prepared_rows.push(row);
        prepared_metrics.extend(metrics);
    }

    check_intra_batch_magnitude(&prepared_rows)?;

    let mut matched_sec_count = 0usize;
    let mut updated_count = 0usize;
    let mut inserted_count = 0usize;
    let mut symbols_touched = BTreeSet::new();
    let mut period_labels = Vec::new();

    warehouse.with(|db| -> rusqlite::Result<Result<()>> {
        match check_db_and_sec_guards(db, &mut prepared_rows)? {
            Ok(matched) => matched_sec_count = matched,
            Err(validation_err) => return Ok(Err(validation_err)),
        }

        let tx = db.transaction()?;
        let mut prior_financials = Vec::new();
        let mut prior_metrics = Vec::new();
        let mut written_financials = Vec::with_capacity(prepared_rows.len());
        let mut written_metrics = Vec::with_capacity(prepared_metrics.len());

        for row in &prepared_rows {
            symbols_touched.insert(row.symbol.clone());
            period_labels.push(format!(
                "{} FY{} {}",
                row.symbol,
                row.fiscal_year,
                row.fiscal_period.as_str()
            ));
            written_financials.push(FinancialKey {
                symbol: row.symbol.clone(),
                fiscal_year: row.fiscal_year,
                fiscal_period: row.fiscal_period.as_str().to_owned(),
                basis: row.basis.as_str().to_owned(),
                filed_date: row.filed_date.clone(),
            });
            if let Some(existing) = read_one_financial(
                &tx,
                &row.symbol,
                row.fiscal_year,
                row.fiscal_period,
                row.basis,
                &row.filed_date,
            )? {
                prior_financials.push(existing);
                updated_count += 1;
            } else {
                inserted_count += 1;
            }
            upsert_financial(&tx, row)?;
        }

        for m in &prepared_metrics {
            written_metrics.push(MetricKey {
                symbol: m.symbol.clone(),
                fiscal_year: m.fiscal_year,
                fiscal_period: m.fiscal_period.as_str().to_owned(),
                basis: m.basis.as_str().to_owned(),
                metric_key: m.metric_key.clone(),
                filed_date: m.filed_date.clone(),
            });
            if let Some(existing) = read_one_metric(
                &tx,
                &m.symbol,
                m.fiscal_year,
                m.fiscal_period,
                m.basis,
                &m.metric_key,
                &m.filed_date,
            )? {
                prior_metrics.push(existing);
            }
            upsert_metric(&tx, m)?;
        }

        let summary = format!(
            "{} ({} 期，{} 项扩展指标)",
            symbols_touched
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
            prepared_rows.len(),
            prepared_metrics.len()
        );
        let snapshot = serde_json::to_string(&BatchSnapshot {
            prior_financials,
            prior_metrics,
            written_financials,
            written_metrics,
        })
        .unwrap_or_else(|_| "{}".into());
        tx.execute(
            "INSERT INTO _financial_batches(batch_id,created_at,reported_by,summary,snapshot,undone)
             VALUES(?1,?2,?3,?4,?5,0)",
            params![batch_id, observed_at, reported_by, summary, snapshot],
        )?;
        tx.commit()?;
        Ok(Ok(()))
    })??;

    let items: Vec<Value> = prepared_rows
        .iter()
        .map(|r| {
            json!({
                "symbol": r.symbol,
                "fiscalYear": r.fiscal_year,
                "fiscalPeriod": r.fiscal_period.as_str(),
                "basis": r.basis.as_str(),
                "periodEnd": r.period_end,
                "filedDate": r.filed_date,
                "currency": r.currency,
                "revenue": r.revenue,
                "grossMarginPct": r.gross_margin_pct,
                "operatingMarginPct": r.operating_margin_pct,
                "netMarginPct": r.net_margin_pct,
                "freeCashFlow": r.free_cash_flow,
                "verification": r.verification.as_str(),
                "sourceUrl": r.source_url,
                "accession": r.accession,
            })
        })
        .collect();

    Ok(json!({
        "saved": true,
        "batchId": batch_id,
        "symbols": symbols_touched.into_iter().collect::<Vec<_>>(),
        "periods": period_labels,
        "inserted": inserted_count,
        "updated": updated_count,
        "secMatched": matched_sec_count,
        "extraMetricsCount": prepared_metrics.len(),
        "items": items,
    }))
}

fn localized_error(key: &str, params: Value) -> String {
    json!({"key": key, "params": params}).to_string()
}

pub fn undo_batch(warehouse: &Warehouse, batch_id: &str) -> Result<Value> {
    let id = batch_id.trim();
    if id.is_empty() {
        return Err("error.financialsBatchRequired".into());
    }
    warehouse.with(|db| -> rusqlite::Result<Result<Value>> {
        let tx = db.transaction()?;
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT snapshot, undone FROM _financial_batches WHERE batch_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((snap_str, undone)) = row else {
            return Ok(Err("error.financialsBatchNotFound".into()));
        };
        if undone != 0 {
            return Ok(Err("error.financialsBatchAlreadyUndone".into()));
        }
        let snapshot: BatchSnapshot = match serde_json::from_str(&snap_str) {
            Ok(s) => s,
            Err(e) => {
                return Ok(Err(localized_error(
                    "error.financialsBatchSnapshotCorrupt",
                    json!({"detail": e.to_string()}),
                )));
            }
        };

        // Fail closed if any row or metric written by this batch has since been
        // overwritten (or removed) by another batch, preventing out-of-order
        // undos from clobbering newer revisions with stale snapshots.
        let mut financial_keys: BTreeSet<FinancialKey> =
            snapshot.written_financials.iter().cloned().collect();
        for prior in &snapshot.prior_financials {
            financial_keys.insert(FinancialKey {
                symbol: prior.symbol.clone(),
                fiscal_year: prior.fiscal_year,
                fiscal_period: prior.fiscal_period.as_str().to_owned(),
                basis: prior.basis.as_str().to_owned(),
                filed_date: prior.filed_date.clone(),
            });
        }
        for key in &financial_keys {
            let current_batch: Option<String> = if key.filed_date.is_empty() {
                tx.query_row(
                    "SELECT batch_id FROM _company_financials
                     WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4
                     ORDER BY filed_date DESC LIMIT 1",
                    params![key.symbol, key.fiscal_year, key.fiscal_period, key.basis],
                    |r| r.get(0),
                )
                .optional()?
            } else {
                tx.query_row(
                    "SELECT batch_id FROM _company_financials
                     WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4 AND filed_date=?5",
                    params![
                        key.symbol,
                        key.fiscal_year,
                        key.fiscal_period,
                        key.basis,
                        key.filed_date
                    ],
                    |r| r.get(0),
                )
                .optional()?
            };
            if current_batch.as_deref() != Some(id) {
                return Ok(Err(localized_error(
                    "error.financialsRowOverwritten",
                    json!({
                        "symbol": key.symbol,
                        "year": key.fiscal_year,
                        "period": key.fiscal_period,
                        "basis": key.basis,
                    }),
                )));
            }
        }

        let mut metric_keys: BTreeSet<MetricKey> =
            snapshot.written_metrics.iter().cloned().collect();
        for prior in &snapshot.prior_metrics {
            metric_keys.insert(MetricKey {
                symbol: prior.symbol.clone(),
                fiscal_year: prior.fiscal_year,
                fiscal_period: prior.fiscal_period.as_str().to_owned(),
                basis: prior.basis.as_str().to_owned(),
                metric_key: prior.metric_key.clone(),
                filed_date: prior.filed_date.clone(),
            });
        }
        for key in &metric_keys {
            let current_batch: Option<String> = if key.filed_date.is_empty() {
                tx.query_row(
                    "SELECT batch_id FROM _company_financial_metrics
                     WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4 AND metric_key=?5
                     ORDER BY filed_date DESC LIMIT 1",
                    params![
                        key.symbol,
                        key.fiscal_year,
                        key.fiscal_period,
                        key.basis,
                        key.metric_key
                    ],
                    |r| r.get(0),
                )
                .optional()?
            } else {
                tx.query_row(
                    "SELECT batch_id FROM _company_financial_metrics
                     WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4 AND metric_key=?5 AND filed_date=?6",
                    params![
                        key.symbol,
                        key.fiscal_year,
                        key.fiscal_period,
                        key.basis,
                        key.metric_key,
                        key.filed_date
                    ],
                    |r| r.get(0),
                )
                .optional()?
            };
            if current_batch.as_deref() != Some(id) {
                return Ok(Err(localized_error(
                    "error.financialsMetricOverwritten",
                    json!({
                        "symbol": key.symbol,
                        "year": key.fiscal_year,
                        "period": key.fiscal_period,
                        "metric": key.metric_key,
                    }),
                )));
            }
        }

        let deleted_rows = tx.execute("DELETE FROM _company_financials WHERE batch_id=?1", [id])?;
        let deleted_metrics = tx.execute(
            "DELETE FROM _company_financial_metrics WHERE batch_id=?1",
            [id],
        )?;
        // Backwards-compatibility guard for legacy snapshots written before `written_*` keys were stored.
        if deleted_rows == 0 && deleted_metrics == 0 {
            return Ok(Err("error.financialsBatchOverwritten".into()));
        }
        for prior in &snapshot.prior_financials {
            upsert_financial(&tx, prior)?;
        }
        for prior in &snapshot.prior_metrics {
            upsert_metric(&tx, prior)?;
        }
        tx.execute(
            "UPDATE _financial_batches SET undone=1 WHERE batch_id=?1",
            [id],
        )?;
        tx.commit()?;
        Ok(Ok(json!({
            "undone": true,
            "batchId": id,
            "removedRows": deleted_rows,
            "removedMetrics": deleted_metrics,
            "restoredRows": snapshot.prior_financials.len(),
            "restoredMetrics": snapshot.prior_metrics.len(),
        })))
    })?
}

#[cfg(test)]
mod tests;
