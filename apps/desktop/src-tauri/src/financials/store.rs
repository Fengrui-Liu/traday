use super::schema::{
    Basis, FiscalPeriod, PeriodFilter, SourceType, StoredFinancial, StoredMetric, Verification,
    FINANCIAL_NUMERIC_COLUMNS, FINANCIAL_PROVENANCE_COLUMNS,
};
use crate::{
    model::Result,
    warehouse::{mapped::mapped_row, Warehouse},
};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::BTreeMap;

mapped_row!(
    StoredFinancial,
    "_company_financials",
    PUBLIC_FINANCIAL_COLUMNS,
    FINANCIAL_COLS,
    pub(super) financial_from_row,
    upsert_financial,
    [symbol, fiscal_year, fiscal_period, basis, filed_date],
    {
        symbol,
        fiscal_year,
        fiscal_period: FiscalPeriod,
        basis: Basis,
        period_start,
        period_end,
        filed_date,
        currency,
        form,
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
        source_type: SourceType,
        reported_by,
        verification: Verification,
        notes,
    }
);

mapped_row!(
    StoredMetric,
    "_company_financial_metrics",
    PUBLIC_METRIC_COLUMNS,
    METRIC_COLS,
    pub(super) metric_from_row,
    upsert_metric,
    [symbol, fiscal_year, fiscal_period, basis, metric_key, filed_date],
    {
        symbol,
        fiscal_year,
        fiscal_period: FiscalPeriod,
        basis: Basis,
        metric_key,
        filed_date,
        metric_label,
        metric_group,
        value,
        unit,
        source_url,
        note,
    }
);

pub(super) fn read_one_financial(
    c: &rusqlite::Connection,
    symbol: &str,
    fy: i64,
    fp: FiscalPeriod,
    basis: Basis,
    filed_date: &str,
) -> rusqlite::Result<Option<StoredFinancial>> {
    c.query_row(
        &format!(
            "SELECT {FINANCIAL_COLS} FROM _company_financials
             WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4 AND filed_date=?5"
        ),
        params![symbol, fy, fp.as_str(), basis.as_str(), filed_date],
        financial_from_row,
    )
    .optional()
}

pub(super) fn read_one_metric(
    c: &rusqlite::Connection,
    symbol: &str,
    fy: i64,
    fp: FiscalPeriod,
    basis: Basis,
    key: &str,
    filed_date: &str,
) -> rusqlite::Result<Option<StoredMetric>> {
    c.query_row(
        &format!(
            "SELECT {METRIC_COLS} FROM _company_financial_metrics
             WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4 AND metric_key=?5 AND filed_date=?6"
        ),
        params![symbol, fy, fp.as_str(), basis.as_str(), key, filed_date],
        metric_from_row,
    )
    .optional()
}

pub(super) fn query_stored(
    warehouse: &Warehouse,
    tickers: &[String],
    basis: Option<Basis>,
    period_type: PeriodFilter,
    limit: usize,
    include_metrics: bool,
    cutoff: &str,
) -> Result<Value> {
    warehouse.with(|db| {
        let mut all_rows = Vec::new();
        let mut as_of = String::new();
        let cols_sql = PUBLIC_FINANCIAL_COLUMNS.join(",");
        for sym in tickers {
            let period_clause = match period_type {
                PeriodFilter::Quarterly => "AND fiscal_period != 'FY'",
                PeriodFilter::Annual => "AND fiscal_period = 'FY'",
                PeriodFilter::All => "",
            };
            let basis_clause = if basis.is_some() {
                "AND basis = ?3"
            } else {
                ""
            };
            let sql = format!(
                "SELECT {cols_sql}
                 FROM (
                   SELECT {cols_sql},
                          ROW_NUMBER() OVER (
                            PARTITION BY symbol, fiscal_year, fiscal_period, basis
                            ORDER BY filed_date DESC
                          ) AS _pit_rn
                   FROM _company_financials
                   WHERE symbol=?1 AND filed_date<=?2 {basis_clause} {period_clause}
                 )
                 WHERE _pit_rn = 1
                 ORDER BY period_end DESC, fiscal_year DESC, fiscal_period DESC
                 LIMIT {limit}"
            );
            let mut stmt = db.prepare(&sql)?;
            let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Value> {
                let mut m = serde_json::Map::with_capacity(PUBLIC_FINANCIAL_COLUMNS.len() + 1);
                m.insert("symbol".into(), json!(r.get::<_, String>("symbol")?));
                m.insert("fiscal_year".into(), json!(r.get::<_, i64>("fiscal_year")?));
                m.insert(
                    "fiscal_period".into(),
                    json!(r.get::<_, String>("fiscal_period")?),
                );
                m.insert("basis".into(), json!(r.get::<_, String>("basis")?));
                m.insert(
                    "period_start".into(),
                    json!(r.get::<_, Option<String>>("period_start")?),
                );
                m.insert("period_end".into(), json!(r.get::<_, String>("period_end")?));
                m.insert("filed_date".into(), json!(r.get::<_, String>("filed_date")?));
                m.insert("currency".into(), json!(r.get::<_, String>("currency")?));
                m.insert("form".into(), json!(r.get::<_, String>("form")?));
                for &name in FINANCIAL_NUMERIC_COLUMNS {
                    m.insert(name.into(), json!(r.get::<_, Option<f64>>(name)?));
                }
                for &name in FINANCIAL_PROVENANCE_COLUMNS {
                    m.insert(name.into(), json!(r.get::<_, String>(name)?));
                }
                Ok(Value::Object(m))
            };
            let mut fetched: Vec<Value> = if let Some(b) = basis {
                stmt.query_map(params![sym, cutoff, b.as_str()], map_row)?
                    .collect::<rusqlite::Result<_>>()?
            } else {
                stmt.query_map(params![sym, cutoff], map_row)?
                    .collect::<rusqlite::Result<_>>()?
            };
            fetched.reverse(); // chronological order for charts
            for row in &mut fetched {
                if let Some(fd) = row["filed_date"].as_str() {
                    if fd > as_of.as_str() {
                        as_of = fd.to_owned();
                    }
                }
                if include_metrics {
                    let fy = row["fiscal_year"].as_i64().unwrap_or(0);
                    let fp = row["fiscal_period"].as_str().unwrap_or("");
                    let b = row["basis"].as_str().unwrap_or("");
                    let mut mstmt = db.prepare(
                        "SELECT metric_key,metric_label,metric_group,value,unit,note
                         FROM (
                           SELECT metric_key,metric_label,metric_group,value,unit,note,
                                  ROW_NUMBER() OVER (
                                    PARTITION BY metric_key
                                    ORDER BY filed_date DESC
                                  ) AS _pit_rn
                           FROM _company_financial_metrics
                           WHERE symbol=?1 AND fiscal_year=?2 AND fiscal_period=?3 AND basis=?4 AND filed_date<=?5
                         )
                         WHERE _pit_rn = 1
                         ORDER BY metric_key",
                    )?;
                    let extras: BTreeMap<String, Value> = mstmt
                        .query_map(params![sym, fy, fp, b, cutoff], |mr| {
                            Ok((
                                mr.get::<_, String>("metric_key")?,
                                json!({
                                    "label": mr.get::<_, String>("metric_label")?,
                                    "group": mr.get::<_, String>("metric_group")?,
                                    "value": mr.get::<_, f64>("value")?,
                                    "unit": mr.get::<_, String>("unit")?,
                                    "note": mr.get::<_, String>("note")?,
                                }),
                            ))
                        })?
                        .collect::<rusqlite::Result<_>>()?;
                    if !extras.is_empty() {
                        row["extra_metrics"] = json!(extras);
                    }
                }
            }
            all_rows.extend(fetched);
        }
        Ok(json!({"asOf": as_of, "rows": all_rows}))
    })
}
