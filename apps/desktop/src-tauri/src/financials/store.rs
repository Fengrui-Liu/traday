use super::schema::{
    Basis, FiscalPeriod, PeriodFilter, SourceType, StoredFinancial, StoredMetric, Verification,
    FINANCIAL_NUMERIC_COLUMNS, FINANCIAL_PROVENANCE_COLUMNS, PUBLIC_FINANCIAL_COLUMNS,
    PUBLIC_METRIC_COLUMNS,
};
use crate::{model::Result, warehouse::Warehouse};
use rusqlite::{named_params, params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) fn read_one_financial(
    c: &rusqlite::Connection,
    symbol: &str,
    fy: i64,
    fp: FiscalPeriod,
    basis: Basis,
    filed_date: &str,
) -> rusqlite::Result<Option<StoredFinancial>> {
    let sql = format!(
        "SELECT {}, batch_id FROM _company_financials
         WHERE symbol=:symbol AND fiscal_year=:fy AND fiscal_period=:fp AND basis=:basis AND filed_date=:filed_date",
        PUBLIC_FINANCIAL_COLUMNS.join(",")
    );
    c.query_row(
        &sql,
        named_params! {
            ":symbol": symbol,
            ":fy": fy,
            ":fp": fp.as_str(),
            ":basis": basis.as_str(),
            ":filed_date": filed_date,
        },
        |r| {
            let fp_raw: String = r.get("fiscal_period")?;
            let basis_raw: String = r.get("basis")?;
            let source_type_raw: String = r.get("source_type")?;
            let verification_raw: String = r.get("verification")?;
            Ok(StoredFinancial {
                symbol: r.get("symbol")?,
                fiscal_year: r.get("fiscal_year")?,
                fiscal_period: FiscalPeriod::from_db(&fp_raw)?,
                basis: Basis::from_db(&basis_raw)?,
                period_start: r.get("period_start")?,
                period_end: r.get("period_end")?,
                filed_date: r.get("filed_date")?,
                currency: r.get("currency")?,
                form: r.get("form")?,
                revenue: r.get("revenue")?,
                cost_of_revenue: r.get("cost_of_revenue")?,
                gross_profit: r.get("gross_profit")?,
                r_and_d: r.get("r_and_d")?,
                sga: r.get("sga")?,
                operating_income: r.get("operating_income")?,
                ebitda: r.get("ebitda")?,
                net_income: r.get("net_income")?,
                eps_basic: r.get("eps_basic")?,
                eps_diluted: r.get("eps_diluted")?,
                sbc: r.get("sbc")?,
                operating_cash_flow: r.get("operating_cash_flow")?,
                capex: r.get("capex")?,
                free_cash_flow: r.get("free_cash_flow")?,
                share_buybacks: r.get("share_buybacks")?,
                dividends_paid: r.get("dividends_paid")?,
                cash_and_short_term_investments: r.get("cash_and_short_term_investments")?,
                total_debt: r.get("total_debt")?,
                accounts_receivable: r.get("accounts_receivable")?,
                inventory: r.get("inventory")?,
                deferred_revenue: r.get("deferred_revenue")?,
                total_assets: r.get("total_assets")?,
                total_liabilities: r.get("total_liabilities")?,
                stockholders_equity: r.get("stockholders_equity")?,
                shares_diluted: r.get("shares_diluted")?,
                gross_margin_pct: r.get("gross_margin_pct")?,
                operating_margin_pct: r.get("operating_margin_pct")?,
                net_margin_pct: r.get("net_margin_pct")?,
                fcf_margin_pct: r.get("fcf_margin_pct")?,
                guidance_revenue_low: r.get("guidance_revenue_low")?,
                guidance_revenue_high: r.get("guidance_revenue_high")?,
                guidance_eps_low: r.get("guidance_eps_low")?,
                guidance_eps_high: r.get("guidance_eps_high")?,
                accession: r.get("accession")?,
                source_url: r.get("source_url")?,
                source_type: SourceType::from_db(&source_type_raw)?,
                reported_by: r.get("reported_by")?,
                verification: Verification::from_db(&verification_raw)?,
                notes: r.get("notes")?,
                batch_id: r.get("batch_id")?,
                observed_at: r.get("observed_at")?,
            })
        },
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
    let sql = format!(
        "SELECT {}, batch_id FROM _company_financial_metrics
         WHERE symbol=:symbol AND fiscal_year=:fy AND fiscal_period=:fp AND basis=:basis AND metric_key=:key AND filed_date=:filed_date",
        PUBLIC_METRIC_COLUMNS.join(",")
    );
    c.query_row(
        &sql,
        named_params! {
            ":symbol": symbol,
            ":fy": fy,
            ":fp": fp.as_str(),
            ":basis": basis.as_str(),
            ":key": key,
            ":filed_date": filed_date,
        },
        |r| {
            let fp_raw: String = r.get("fiscal_period")?;
            let basis_raw: String = r.get("basis")?;
            Ok(StoredMetric {
                symbol: r.get("symbol")?,
                fiscal_year: r.get("fiscal_year")?,
                fiscal_period: FiscalPeriod::from_db(&fp_raw)?,
                basis: Basis::from_db(&basis_raw)?,
                metric_key: r.get("metric_key")?,
                filed_date: r.get("filed_date")?,
                metric_label: r.get("metric_label")?,
                metric_group: r.get("metric_group")?,
                value: r.get("value")?,
                unit: r.get("unit")?,
                source_url: r.get("source_url")?,
                note: r.get("note")?,
                batch_id: r.get("batch_id")?,
                observed_at: r.get("observed_at")?,
            })
        },
    )
    .optional()
}

pub(super) fn upsert_financial(
    c: &rusqlite::Connection,
    r: &StoredFinancial,
) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO _company_financials(
           symbol,fiscal_year,fiscal_period,basis,period_start,period_end,filed_date,currency,form,
           revenue,cost_of_revenue,gross_profit,r_and_d,sga,operating_income,ebitda,net_income,
           eps_basic,eps_diluted,sbc,operating_cash_flow,capex,free_cash_flow,share_buybacks,
           dividends_paid,cash_and_short_term_investments,total_debt,accounts_receivable,
           inventory,deferred_revenue,total_assets,total_liabilities,stockholders_equity,
           shares_diluted,gross_margin_pct,operating_margin_pct,net_margin_pct,fcf_margin_pct,
           guidance_revenue_low,guidance_revenue_high,guidance_eps_low,guidance_eps_high,
           accession,source_url,source_type,reported_by,verification,notes,batch_id,observed_at
         ) VALUES (
           :symbol,:fiscal_year,:fiscal_period,:basis,:period_start,:period_end,:filed_date,:currency,:form,
           :revenue,:cost_of_revenue,:gross_profit,:r_and_d,:sga,:operating_income,:ebitda,:net_income,
           :eps_basic,:eps_diluted,:sbc,:operating_cash_flow,:capex,:free_cash_flow,:share_buybacks,
           :dividends_paid,:cash_and_short_term_investments,:total_debt,:accounts_receivable,
           :inventory,:deferred_revenue,:total_assets,:total_liabilities,:stockholders_equity,
           :shares_diluted,:gross_margin_pct,:operating_margin_pct,:net_margin_pct,:fcf_margin_pct,
           :guidance_revenue_low,:guidance_revenue_high,:guidance_eps_low,:guidance_eps_high,
           :accession,:source_url,:source_type,:reported_by,:verification,:notes,:batch_id,:observed_at
         )
         ON CONFLICT(symbol,fiscal_year,fiscal_period,basis,filed_date) DO UPDATE SET
           period_start=excluded.period_start, period_end=excluded.period_end,
           currency=excluded.currency, form=excluded.form,
           revenue=excluded.revenue, cost_of_revenue=excluded.cost_of_revenue,
           gross_profit=excluded.gross_profit, r_and_d=excluded.r_and_d, sga=excluded.sga,
           operating_income=excluded.operating_income, ebitda=excluded.ebitda,
           net_income=excluded.net_income, eps_basic=excluded.eps_basic,
           eps_diluted=excluded.eps_diluted, sbc=excluded.sbc,
           operating_cash_flow=excluded.operating_cash_flow, capex=excluded.capex,
           free_cash_flow=excluded.free_cash_flow, share_buybacks=excluded.share_buybacks,
           dividends_paid=excluded.dividends_paid,
           cash_and_short_term_investments=excluded.cash_and_short_term_investments,
           total_debt=excluded.total_debt, accounts_receivable=excluded.accounts_receivable,
           inventory=excluded.inventory, deferred_revenue=excluded.deferred_revenue,
           total_assets=excluded.total_assets, total_liabilities=excluded.total_liabilities,
           stockholders_equity=excluded.stockholders_equity, shares_diluted=excluded.shares_diluted,
           gross_margin_pct=excluded.gross_margin_pct,
           operating_margin_pct=excluded.operating_margin_pct,
           net_margin_pct=excluded.net_margin_pct, fcf_margin_pct=excluded.fcf_margin_pct,
           guidance_revenue_low=excluded.guidance_revenue_low,
           guidance_revenue_high=excluded.guidance_revenue_high,
           guidance_eps_low=excluded.guidance_eps_low,
           guidance_eps_high=excluded.guidance_eps_high,
           accession=excluded.accession, source_url=excluded.source_url,
           source_type=excluded.source_type, reported_by=excluded.reported_by,
           verification=excluded.verification, notes=excluded.notes,
           batch_id=excluded.batch_id, observed_at=excluded.observed_at",
        named_params! {
            ":symbol": r.symbol,
            ":fiscal_year": r.fiscal_year,
            ":fiscal_period": r.fiscal_period.as_str(),
            ":basis": r.basis.as_str(),
            ":period_start": r.period_start,
            ":period_end": r.period_end,
            ":filed_date": r.filed_date,
            ":currency": r.currency,
            ":form": r.form,
            ":revenue": r.revenue,
            ":cost_of_revenue": r.cost_of_revenue,
            ":gross_profit": r.gross_profit,
            ":r_and_d": r.r_and_d,
            ":sga": r.sga,
            ":operating_income": r.operating_income,
            ":ebitda": r.ebitda,
            ":net_income": r.net_income,
            ":eps_basic": r.eps_basic,
            ":eps_diluted": r.eps_diluted,
            ":sbc": r.sbc,
            ":operating_cash_flow": r.operating_cash_flow,
            ":capex": r.capex,
            ":free_cash_flow": r.free_cash_flow,
            ":share_buybacks": r.share_buybacks,
            ":dividends_paid": r.dividends_paid,
            ":cash_and_short_term_investments": r.cash_and_short_term_investments,
            ":total_debt": r.total_debt,
            ":accounts_receivable": r.accounts_receivable,
            ":inventory": r.inventory,
            ":deferred_revenue": r.deferred_revenue,
            ":total_assets": r.total_assets,
            ":total_liabilities": r.total_liabilities,
            ":stockholders_equity": r.stockholders_equity,
            ":shares_diluted": r.shares_diluted,
            ":gross_margin_pct": r.gross_margin_pct,
            ":operating_margin_pct": r.operating_margin_pct,
            ":net_margin_pct": r.net_margin_pct,
            ":fcf_margin_pct": r.fcf_margin_pct,
            ":guidance_revenue_low": r.guidance_revenue_low,
            ":guidance_revenue_high": r.guidance_revenue_high,
            ":guidance_eps_low": r.guidance_eps_low,
            ":guidance_eps_high": r.guidance_eps_high,
            ":accession": r.accession,
            ":source_url": r.source_url,
            ":source_type": r.source_type.as_str(),
            ":reported_by": r.reported_by,
            ":verification": r.verification.as_str(),
            ":notes": r.notes,
            ":batch_id": r.batch_id,
            ":observed_at": r.observed_at,
        },
    )?;
    Ok(())
}

pub(super) fn upsert_metric(c: &rusqlite::Connection, m: &StoredMetric) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO _company_financial_metrics(
           symbol,fiscal_year,fiscal_period,basis,metric_key,filed_date,metric_label,
           metric_group,value,unit,source_url,note,batch_id,observed_at
         ) VALUES(
           :symbol,:fiscal_year,:fiscal_period,:basis,:metric_key,:filed_date,:metric_label,
           :metric_group,:value,:unit,:source_url,:note,:batch_id,:observed_at
         )
         ON CONFLICT(symbol,fiscal_year,fiscal_period,basis,metric_key,filed_date) DO UPDATE SET
           metric_label=excluded.metric_label,
           metric_group=excluded.metric_group, value=excluded.value, unit=excluded.unit,
           source_url=excluded.source_url, note=excluded.note, batch_id=excluded.batch_id,
           observed_at=excluded.observed_at",
        named_params! {
            ":symbol": m.symbol,
            ":fiscal_year": m.fiscal_year,
            ":fiscal_period": m.fiscal_period.as_str(),
            ":basis": m.basis.as_str(),
            ":metric_key": m.metric_key,
            ":filed_date": m.filed_date,
            ":metric_label": m.metric_label,
            ":metric_group": m.metric_group,
            ":value": m.value,
            ":unit": m.unit,
            ":source_url": m.source_url,
            ":note": m.note,
            ":batch_id": m.batch_id,
            ":observed_at": m.observed_at,
        },
    )?;
    Ok(())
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
