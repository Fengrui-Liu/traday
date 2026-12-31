use super::{date, sec_context, submissions::sync_submissions, FORM4_RETRY_TTL};
use crate::{
    model::Result,
    sources::Sources,
    warehouse::{transport::SecError, Stamp},
};
use chrono::{NaiveDate, Utc};
use rusqlite::{named_params, params};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InsiderTx {
    pub transaction_date: String,
    pub insider_name: String,
    pub insider_title: String,
    pub is_director: bool,
    pub is_officer: bool,
    pub transaction_code: String,
    pub shares: f64,
    pub price: Option<f64>,
    pub acquired_disposed: String,
    pub shares_after: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Doc {
    #[serde(rename = "reportingOwner")]
    owners: Vec<Form4Owner>,
    non_derivative_table: Form4Table,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Owner {
    reporting_owner_id: Form4OwnerId,
    reporting_owner_relationship: Form4Rel,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4OwnerId {
    rpt_owner_name: String,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Rel {
    is_director: String,
    is_officer: String,
    officer_title: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Form4Table {
    #[serde(rename = "nonDerivativeTransaction")]
    txs: Vec<Form4Tx>,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Tx {
    transaction_date: Form4Val,
    transaction_coding: Form4Coding,
    transaction_amounts: Form4Amounts,
    post_transaction_amounts: Form4Post,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Coding {
    transaction_code: String,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Amounts {
    transaction_shares: Form4Val,
    transaction_price_per_share: Form4Val,
    transaction_acquired_disposed_code: Form4Val,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Form4Post {
    shares_owned_following_transaction: Form4Val,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Form4Val {
    #[serde(rename = "$text")]
    text: String,
    value: String,
}
impl Form4Val {
    fn as_str(&self) -> &str {
        let v = self.value.trim();
        if v.is_empty() {
            self.text.trim()
        } else {
            v
        }
    }
    fn parse_f64(&self, positive_only: bool) -> Option<f64> {
        self.as_str()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && if positive_only { *v > 0.0 } else { *v >= 0.0 })
    }
}

pub(crate) fn parse_form4_xml(xml: &str) -> Vec<InsiderTx> {
    let Ok(doc) = quick_xml::de::from_str::<Form4Doc>(xml) else {
        return Vec::new();
    };
    let owner = doc.owners.first();
    let insider_name = owner
        .map(|o| o.reporting_owner_id.rpt_owner_name.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown");
    let insider_title = owner
        .map(|o| o.reporting_owner_relationship.officer_title.trim())
        .unwrap_or("");
    let flag = |s: &str| matches!(s.trim(), "1" | "true" | "True");
    let is_director = owner.is_some_and(|o| flag(&o.reporting_owner_relationship.is_director));
    let is_officer = owner.is_some_and(|o| flag(&o.reporting_owner_relationship.is_officer));

    doc.non_derivative_table
        .txs
        .into_iter()
        .filter_map(|tx| {
            let tx_date = tx.transaction_date.as_str();
            date(tx_date)?;
            let shares = tx.transaction_amounts.transaction_shares.parse_f64(true)?;
            Some(InsiderTx {
                transaction_date: tx_date.to_owned(),
                insider_name: insider_name.to_owned(),
                insider_title: insider_title.to_owned(),
                is_director,
                is_officer,
                transaction_code: tx.transaction_coding.transaction_code.trim().to_owned(),
                shares,
                price: tx
                    .transaction_amounts
                    .transaction_price_per_share
                    .parse_f64(false),
                acquired_disposed: tx
                    .transaction_amounts
                    .transaction_acquired_disposed_code
                    .as_str()
                    .to_owned(),
                shares_after: tx
                    .post_transaction_amounts
                    .shares_owned_following_transaction
                    .parse_f64(false),
            })
        })
        .collect()
}

pub(super) fn strip_xslt_prefix(doc: &str) -> &str {
    // Submissions primaryDocument for Form 4 often has "xslF345X05/form4.xml".
    match doc.rsplit_once('/') {
        Some((_, filename)) if filename.to_ascii_lowercase().ends_with(".xml") => filename,
        _ => doc,
    }
}

pub(super) async fn fetch_insider_trades(
    sources: &Sources,
    epoch: u64,
    symbol: &str,
    cutoff: NaiveDate,
    limit: usize,
) -> Result<Value> {
    let (http, cik) = sec_context(sources, epoch, symbol).await?;
    sync_submissions(&http, sources, epoch, cik, symbol).await?;
    let cutoff_s = cutoff.to_string();

    let _insider_guard = sources
        .warehouse
        .lock(&format!("sec/insiders/{symbol}"))
        .await;
    let now_ts = Utc::now().timestamp();
    // Find up to 10 most recent Form 4 filings not yet parsed into _sec_insiders
    // and not already marked processed (or cooling down after a transient error) in _sync.
    let pending: Vec<(String, String, String)> = sources.warehouse.with(|db| {
        let mut stmt = db.prepare(
            "SELECT s.accession, s.filed_date, s.primary_document
             FROM _sec_submissions s
             WHERE s.symbol=?1 AND s.form='4' AND s.filed_date<=?2
               AND NOT EXISTS(SELECT 1 FROM _sec_insiders i WHERE i.symbol=s.symbol AND i.accession=s.accession)
               AND NOT EXISTS(
                 SELECT 1 FROM _sync sy
                 WHERE sy.resource = ('sec/form4/' || s.symbol || '/' || s.accession)
                   AND sy.next_check > ?3
               )
             ORDER BY s.filed_date DESC, s.accession DESC
             LIMIT 10",
        )?;
        let rows = stmt.query_map(params![symbol, cutoff_s, now_ts], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        rows.collect()
    })?;

    if !pending.is_empty() {
        enum Form4Outcome {
            Parsed {
                accn: String,
                filed_date: String,
                txs: Vec<InsiderTx>,
                observed: String,
            },
            PermanentSkip {
                accn: String,
                observed: String,
            },
            RetryLater {
                accn: String,
                observed: String,
            },
            CooldownSkip,
        }

        let now_rfc3339 = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let futs = pending
            .into_iter()
            .map(|(accn, filed_date, primary_doc)| {
                let http = &http;
                let now_rfc3339 = now_rfc3339.clone();
                Box::pin(async move {
                    let raw_xml_name = strip_xslt_prefix(&primary_doc);
                    if !raw_xml_name.to_ascii_lowercase().ends_with(".xml") {
                        return Form4Outcome::PermanentSkip {
                            accn,
                            observed: now_rfc3339,
                        };
                    }
                    let clean_accn = accn.replace('-', "");
                    let url = format!(
                        "https://www.sec.gov/Archives/edgar/data/{cik}/{clean_accn}/{raw_xml_name}"
                    );
                    match sources
                        .download_text(
                            epoch,
                            "www.sec.gov",
                            http.get(url),
                            &Stamp::default(),
                            86400,
                            1_000_000,
                        )
                        .await
                    {
                        Ok((Some(xml), stamp)) => {
                            let txs = parse_form4_xml(&xml);
                            Form4Outcome::Parsed {
                                accn,
                                filed_date,
                                txs,
                                observed: stamp.observed,
                            }
                        }
                        Ok((None, stamp)) => Form4Outcome::PermanentSkip {
                            accn,
                            observed: stamp.observed,
                        },
                        Err(e) if SecError::from_code(&e).is_some_and(SecError::is_hard_block) => {
                            Form4Outcome::CooldownSkip
                        }
                        Err(_) => Form4Outcome::RetryLater {
                            accn,
                            observed: now_rfc3339,
                        },
                    }
                }) as crate::warehouse::transport::BoxFuture<'_, Form4Outcome>
            })
            .collect();
        let outcomes = crate::warehouse::transport::join_all(futs).await;
        sources.access(epoch)?;
        let sym_owned = symbol.to_owned();
        let retry_until = Utc::now().timestamp() + FORM4_RETRY_TTL;
        sources
            .warehouse
            .with_blocking(move |db| {
                let tx = db.transaction()?;
                {
                    let mut stmt = tx.prepare(
                        "INSERT OR REPLACE INTO _sec_insiders(
                           symbol,accession,seq,filed_date,transaction_date,insider_name,insider_title,
                           is_director,is_officer,transaction_code,shares,price,acquired_disposed,shares_after,observed_at
                         ) VALUES(
                           :symbol,:accession,:seq,:filed_date,:transaction_date,:insider_name,:insider_title,
                           :is_director,:is_officer,:transaction_code,:shares,:price,:acquired_disposed,:shares_after,:observed_at
                         )",
                    )?;
                    for outcome in outcomes {
                        match outcome {
                            Form4Outcome::Parsed {
                                accn,
                                filed_date,
                                txs,
                                observed,
                            } => {
                                for (seq, item) in txs.iter().enumerate() {
                                    stmt.execute(named_params! {
                                        ":symbol": &sym_owned,
                                        ":accession": &accn,
                                        ":seq": seq as i64,
                                        ":filed_date": &filed_date,
                                        ":transaction_date": &item.transaction_date,
                                        ":insider_name": &item.insider_name,
                                        ":insider_title": &item.insider_title,
                                        ":is_director": item.is_director as i64,
                                        ":is_officer": item.is_officer as i64,
                                        ":transaction_code": &item.transaction_code,
                                        ":shares": item.shares,
                                        ":price": item.price,
                                        ":acquired_disposed": &item.acquired_disposed,
                                        ":shares_after": item.shares_after,
                                        ":observed_at": &observed,
                                    })?;
                                }
                                // Mark parsed Form 4 accessions permanently processed (Form 4s are
                                // immutable), so derivative-only filings never re-download.
                                Stamp::permanent(observed)
                                    .save(&tx, &format!("sec/form4/{sym_owned}/{accn}"))?;
                            }
                            Form4Outcome::PermanentSkip { accn, observed } => {
                                Stamp::permanent(observed)
                                    .save(&tx, &format!("sec/form4/{sym_owned}/{accn}"))?;
                            }
                            Form4Outcome::RetryLater { accn, observed } => {
                                Stamp::retry_at(observed, retry_until)
                                    .save(&tx, &format!("sec/form4/{sym_owned}/{accn}"))?;
                            }
                            Form4Outcome::CooldownSkip => {}
                        }
                    }
                }
                tx.commit()
            })
            .await?;
    }

    sources.warehouse.with(|db| {
        let mut stmt = db.prepare(
            "SELECT symbol,accession,filed_date,transaction_date,insider_name,insider_title,
                    is_director,is_officer,transaction_code,shares,price,acquired_disposed,shares_after
             FROM _sec_insiders
             WHERE symbol=?1 AND filed_date<=?2
             ORDER BY filed_date DESC, transaction_date DESC, seq ASC
             LIMIT ?3",
        )?;
        let rows: Vec<Value> = stmt
            .query_map(params![symbol, cutoff_s, limit as i64], |r| {
                let shares: f64 = r.get("shares")?;
                let price: Option<f64> = r.get("price")?;
                let total_value = price.map(|p| ((shares * p) * 100.0).round() / 100.0);
                Ok(json!({
                    "symbol": r.get::<_, String>("symbol")?,
                    "accession": r.get::<_, String>("accession")?,
                    "filed_date": r.get::<_, String>("filed_date")?,
                    "transaction_date": r.get::<_, String>("transaction_date")?,
                    "insider_name": r.get::<_, String>("insider_name")?,
                    "insider_title": r.get::<_, String>("insider_title")?,
                    "is_director": r.get::<_, i64>("is_director")? != 0,
                    "is_officer": r.get::<_, i64>("is_officer")? != 0,
                    "transaction_code": r.get::<_, String>("transaction_code")?,
                    "shares": shares,
                    "price": price,
                    "total_value": total_value,
                    "acquired_disposed": r.get::<_, String>("acquired_disposed")?,
                    "shares_after": r.get::<_, Option<f64>>("shares_after")?,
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
