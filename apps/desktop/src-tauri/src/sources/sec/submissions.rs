use super::{date, map_sec_error, sec_context, FILINGS_TTL};
use crate::{model::Result, sources::Sources};
use chrono::NaiveDate;
use rusqlite::named_params;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Submission {
    pub symbol: String,
    pub accession: String,
    pub form: String,
    pub filed_date: String,
    pub report_date: String,
    pub primary_document: String,
    pub items: String,
    pub description: String,
    pub doc_url: String,
    pub observed_at: String,
}

pub(crate) fn parse_submissions_json(
    symbol: &str,
    cik: u32,
    manifest: &Value,
    observed: &str,
) -> Result<Vec<Submission>> {
    let recent = &manifest["filings"]["recent"];
    let accns = recent["accessionNumber"]
        .as_array()
        .ok_or("error.secCatalog")?;
    let forms = recent["form"].as_array().ok_or("error.secCatalog")?;
    let filed = recent["filingDate"].as_array().ok_or("error.secCatalog")?;
    let report = recent["reportDate"].as_array();
    let docs = recent["primaryDocument"].as_array();
    let items = recent["items"].as_array();
    let descs = recent["primaryDocDescription"].as_array();

    // Persist all entries from SEC's `filings.recent` manifest (typically <= 1,000 rows)
    // so downstream form and Point-in-Time cutoff filters never miss older 10-K/10-Q filings
    // sitting behind bursts of recent Form 4 / 8-K submissions.
    const MAX_RECENT_SUBMISSIONS: usize = 5_000;
    let mut rows = Vec::new();
    let len = accns
        .len()
        .min(forms.len())
        .min(filed.len())
        .min(MAX_RECENT_SUBMISSIONS);
    for i in 0..len {
        let (Some(accn), Some(form), Some(filed_date)) =
            (accns[i].as_str(), forms[i].as_str(), filed[i].as_str())
        else {
            continue;
        };
        if date(filed_date).is_none() {
            continue;
        }
        let report_date = report
            .and_then(|a| a.get(i))
            .and_then(Value::as_str)
            .unwrap_or("");
        let primary_doc = docs
            .and_then(|a| a.get(i))
            .and_then(Value::as_str)
            .unwrap_or("");
        let item_str = match items.and_then(|a| a.get(i)) {
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(","),
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        };
        let description = descs
            .and_then(|a| a.get(i))
            .and_then(Value::as_str)
            .unwrap_or("");
        let clean_accn = accn.replace('-', "");
        let doc_url = if primary_doc.is_empty() {
            format!("https://www.sec.gov/Archives/edgar/data/{cik}/{clean_accn}/")
        } else {
            format!("https://www.sec.gov/Archives/edgar/data/{cik}/{clean_accn}/{primary_doc}")
        };
        rows.push(Submission {
            symbol: symbol.to_owned(),
            accession: accn.to_owned(),
            form: form.to_owned(),
            filed_date: filed_date.to_owned(),
            report_date: report_date.to_owned(),
            primary_document: primary_doc.to_owned(),
            items: item_str,
            description: description.to_owned(),
            doc_url,
            observed_at: observed.to_owned(),
        });
    }
    Ok(rows)
}

pub(super) async fn sync_submissions(
    http: &reqwest::Client,
    sources: &Sources,
    epoch: u64,
    cik: u32,
    symbol: &str,
) -> Result<()> {
    const HOST: &str = "data.sec.gov";
    let w = &sources.warehouse;
    let key = format!("sec/submissions/{symbol}");
    let _guard = w.lock(&key).await;
    let stamp = w.stamp(&key)?;
    if stamp.fresh() {
        return Ok(());
    }
    let req = http.get(format!("https://{HOST}/submissions/CIK{cik:010}.json"));
    let (body, updated) = sources
        .download(epoch, HOST, req, &stamp, FILINGS_TTL, 6_000_000)
        .await
        .map_err(|e| map_sec_error(symbol, e))?;
    if let Some(manifest) = body {
        let rows = parse_submissions_json(symbol, cik, &manifest, &updated.observed)?;
        sources.access(epoch)?;
        let key_owned = key.clone();
        w.with_blocking(move |db| {
            let tx = db.transaction()?;
            {
                let mut stmt = tx.prepare(
                    "INSERT INTO _sec_submissions(
                       symbol,accession,form,filed_date,report_date,primary_document,items,description,doc_url,observed_at
                     ) VALUES(
                       :symbol,:accession,:form,:filed_date,:report_date,:primary_document,:items,:description,:doc_url,:observed_at
                     )
                     ON CONFLICT(symbol,accession) DO UPDATE SET
                       form=excluded.form, filed_date=excluded.filed_date, report_date=excluded.report_date,
                       primary_document=excluded.primary_document, items=excluded.items,
                       description=excluded.description, doc_url=excluded.doc_url, observed_at=excluded.observed_at",
                )?;
                for r in &rows {
                    stmt.execute(named_params! {
                        ":symbol": &r.symbol,
                        ":accession": &r.accession,
                        ":form": &r.form,
                        ":filed_date": &r.filed_date,
                        ":report_date": &r.report_date,
                        ":primary_document": &r.primary_document,
                        ":items": &r.items,
                        ":description": &r.description,
                        ":doc_url": &r.doc_url,
                        ":observed_at": &updated.observed,
                    })?;
                }
            }
            updated.save(&tx, &key_owned)?;
            tx.commit()
        })
        .await?;
    } else {
        w.with(|db| updated.save(db, &key))?;
    }
    Ok(())
}

pub(crate) async fn fetch_submissions_list(
    sources: &Sources,
    epoch: u64,
    symbol: &str,
    forms: &[String],
    cutoff: NaiveDate,
    limit: usize,
) -> Result<Value> {
    let (http, cik) = sec_context(sources, epoch, symbol).await?;
    sync_submissions(&http, sources, epoch, cik, symbol).await?;
    let cutoff_s = cutoff.to_string();
    let mut accepted_forms: Vec<String> = Vec::with_capacity(forms.len() * 2);
    for form in forms {
        let upper = form.to_ascii_uppercase();
        if !accepted_forms.contains(&upper) {
            accepted_forms.push(upper.clone());
        }
        let amended = format!("{upper}/A");
        if !accepted_forms.contains(&amended) {
            accepted_forms.push(amended);
        }
    }
    sources.warehouse.with(|db| {
        // Apply symbol, disclosure cutoff, and form filters in SQL *before* LIMIT so bursts of
        // unrelated filings (e.g. Form 4s) never truncate matching 10-K/10-Q rows.
        let placeholders = (0..accepted_forms.len())
            .map(|i| format!("?{}", i + 3))
            .collect::<Vec<_>>()
            .join(",");
        let limit_slot = accepted_forms.len() + 3;
        let sql = format!(
            "SELECT symbol,accession,form,filed_date,report_date,items,description,doc_url
             FROM _sec_submissions
             WHERE symbol=?1 AND filed_date<=?2 AND UPPER(form) IN ({placeholders})
             ORDER BY filed_date DESC, accession DESC
             LIMIT ?{limit_slot}"
        );
        let mut bind_values: Vec<rusqlite::types::Value> =
            Vec::with_capacity(accepted_forms.len() + 3);
        bind_values.push(symbol.to_owned().into());
        bind_values.push(cutoff_s.into());
        for f in &accepted_forms {
            bind_values.push(f.clone().into());
        }
        bind_values.push((limit as i64).into());

        let mut stmt = db.prepare(&sql)?;
        let rows: Vec<Value> = stmt
            .query_map(rusqlite::params_from_iter(bind_values), |r| {
                Ok(json!({
                    "symbol": r.get::<_, String>("symbol")?,
                    "accession": r.get::<_, String>("accession")?,
                    "form": r.get::<_, String>("form")?,
                    "filed_date": r.get::<_, String>("filed_date")?,
                    "report_date": r.get::<_, String>("report_date")?,
                    "items": r.get::<_, String>("items")?,
                    "description": r.get::<_, String>("description")?,
                    "doc_url": r.get::<_, String>("doc_url")?,
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let as_of = rows
            .first()
            .and_then(|r| r["filed_date"].as_str())
            .unwrap_or("")
            .to_owned();
        Ok(json!({"asOf": as_of, "rows": rows}))
    })
}
