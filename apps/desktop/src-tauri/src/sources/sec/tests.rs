use super::facts::extract_company_facts;
use super::insiders::{parse_form4_xml, strip_xslt_prefix};
use super::submissions::parse_submissions_json;
use super::*;
use crate::tools::sec::example_symbols;
use crate::tools::Caller;
// Subset of Company Facts for the three accessions below. No test data in the app.
const MU: u32 = 723125;
const NVDA: u32 = 1045810;
#[test]
fn contact_is_runtime_only_and_process_overrides_connection_file() {
    let tmp = tempfile::tempdir().unwrap();
    let default_id = client_id(tmp.path(), None).unwrap();
    assert!(default_id.starts_with("traday-desktop/"));
    assert!(default_id.ends_with(&format!(" {DEFAULT_SEC_CONTACT}")));
    assert!(
        !default_id.contains('(') && !default_id.contains(')'),
        "default SEC User-Agent must not wrap contact in parentheses: {default_id}"
    );
    std::fs::write(
        tmp.path().join("connection.env"),
        "TRADAY_API_KEY=unrelated\nTRADAY_SEC_USER_AGENT=contact@example.org\n",
    )
    .unwrap();
    let id = client_id(tmp.path(), None).unwrap();
    assert!(id.starts_with("traday-desktop/"));
    assert!(id.ends_with(" contact@example.org"));
    assert!(!id.contains("unrelated"));
    let custom = "PrivateResearch/1.2 contact@example.org";
    assert_eq!(client_id(tmp.path(), Some(custom.into())).unwrap(), custom);
    assert_eq!(
        client_id(tmp.path(), Some("bad\nheader".into())).unwrap_err(),
        "error.secClient"
    );
}

#[tokio::test]
async fn sec_cooldown_serves_only_complete_authorized_cache_without_refreshing_it() {
    let sources = Sources::default();
    let facts = parse(&facts()["723125"], MU).unwrap();
    let observed = "2026-10-10T12:00:00Z";
    let stamp = Stamp {
        observed: observed.to_string(),
        ..Default::default()
    };
    sources
        .warehouse
        .with(|db| {
            db.execute(
                "INSERT INTO _limits VALUES('data.sec.gov',0,?1,1,'2026-10-10',1)",
                [Utc::now().timestamp_millis() + 600_000],
            )?;
            save(db, "sec/MU", "MU", &facts, &stamp)
        })
        .unwrap();
    let args = json!({"connection":"sec","symbols":["MU"],"quarters":"4"});
    let report = sources
        .run(Caller::Dashboard, "reports", args.clone(), "2026-10-09", 0)
        .await
        .unwrap();
    assert_eq!(report["rows"][3]["MU"], 86.76);
    assert_eq!(
        report["secCache"],
        json!({"observedAt":observed,"reason":"sec.cooldown"})
    );
    let sql = json!({"connection":"warehouse","sql":"SELECT count(*) AS n FROM sec_filings","symbols":["MU"]});
    let data = sources
        .run(Caller::Agent, "sqlite_query", sql, "2026-10-09", 0)
        .await
        .unwrap();
    assert_eq!(data["secCache"], report["secCache"]);
    assert_eq!(data["asOf"], observed);
    assert!(!sources.warehouse.stamp("sec/MU").unwrap().fresh());
    assert_eq!(
        sources
            .run(
                Caller::Agent,
                "reports",
                json!({"connection":"sec","symbols":["MU","AAPL"],"quarters":"4"}),
                "",
                0
            )
            .await
            .unwrap_err(),
        "sec.cooldown"
    );
    sources
        .warehouse
        .with(|db| {
            db.execute("INSERT INTO _sec_issuers VALUES('MU',?1)", [NVDA])?;
            db.execute("INSERT INTO _filing_issuers VALUES('MU',?1)", [MU])
        })
        .unwrap();
    assert!(sources
        .run(Caller::Agent, "reports", args.clone(), "", 0)
        .await
        .unwrap_err()
        .contains("CIK mismatch"));
    sources.allow_market(false);
    assert!(sources
        .run(Caller::Agent, "reports", args, "", 1)
        .await
        .is_err());
    assert_eq!(
        sources
            .warehouse
            .requests
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}

#[test]
fn accepts_other_issuers_and_rejects_ambiguous_tickers() {
    let parsed=parse_index(&json!({"0":{"ticker":"aapl","cik_str":320193},"1":{"ticker":"XYZ","cik_str":100},"2":{"ticker":"XYZ","cik_str":200}})).unwrap();
    assert_eq!(parsed.get("AAPL"), Some(&320193));
    assert!(!parsed.contains_key("XYZ"));
    assert!(symbols(vec!["AAPL".into(), "aapl".into()]).is_err());
    assert!(symbols(vec![]).is_err());
    assert_eq!(symbols(vec!["brk.b".into()]).unwrap(), vec!["BRK-B"]);
    let co = parse(&facts()["723125"], MU).unwrap();
    let data = compare(&[co], &["TEST".into()], date("2026-10-09").unwrap(), 4).unwrap();
    assert_eq!(data["rows"][3]["TEST"], 86.76);
    assert!(data["rows"][3].get("MU").is_none());
}
fn facts() -> Value {
    serde_json::from_str(include_str!("../../../tests/fixtures/sec-facts.json")).unwrap()
}
#[test]
fn direct_and_derived_margins_follow_real_filing_dates() {
    let raw = facts();
    let companies = [
        parse(&raw["723125"], MU).unwrap(),
        parse(&raw["1045810"], NVDA).unwrap(),
    ];
    let before = compare(
        &companies,
        &example_symbols(),
        date("2026-10-08").unwrap(),
        2,
    )
    .unwrap();
    let after = compare(
        &companies,
        &example_symbols(),
        date("2026-10-09").unwrap(),
        2,
    )
    .unwrap();
    assert_eq!(before["rows"][1]["NVDA"], 74.98);
    assert_eq!(before["asOf"], "2026-08-26");
    assert!(before["rows"][1]["MU"].is_null());
    assert_eq!(after["rows"][1]["MU"], 86.76);
    assert_eq!(after["rows"][1]["MU_end"], "2026-09-03");
    assert_eq!(after["rows"][1]["NVDA_end"], "2026-07-26");
    assert_eq!(after["filings"][1]["accession"], "0000723125-26-000023");
    assert_eq!(
        after["filings"][1]["nineMonthAccession"],
        "0000723125-26-000015"
    );
    assert_eq!(after["filings"][1]["start"], "2026-05-29");
    assert_eq!(after["filings"][2]["grossProfit"], 72_142_000_000_i64);
    assert_eq!(after["filings"][2]["revenue"], 96_221_000_000_i64);
    assert!(compare(
        &companies,
        &example_symbols(),
        date("2026-06-24").unwrap(),
        4
    )
    .is_err());
}
#[test]
fn no_invented_quarter_or_cross_company_pairing() {
    let raw = facts();
    assert!(parse(&raw["723125"], NVDA).is_err());
    let mut mu = parse(&raw["723125"], MU).unwrap();
    mu.filings.retain(|f| f.fp != "Q3");
    assert!(quarters(&mu, date("2026-10-09").unwrap()).is_empty());
}
#[tokio::test]
async fn arbitrary_cached_ticker_resolves_and_reassignment_fails_closed() {
    let sources = Sources::default();
    let stamp = Stamp {
        observed: "2026-10-10T12:00:00Z".into(),
        next_check: Utc::now().timestamp() + 3600,
        ..Default::default()
    };
    // A fictional ticker for the fixture isolates the lookup from the demo pair.
    let company = parse(&facts()["723125"], MU).unwrap();
    sources
        .warehouse
        .with(|db| {
            db.execute("INSERT INTO _sec_issuers VALUES ('SAMPLE',?1)", [MU])?;
            stamp.save(db, INDEX)?;
            save(db, "sec/SAMPLE", "SAMPLE", &company, &stamp)
        })
        .unwrap();
    let args = json!({"connection":"sec","symbols":["sample"],"quarters":"4"});
    let report = sources
        .run(Caller::Agent, "reports", args.clone(), "2026-10-09", 0)
        .await
        .unwrap();
    assert_eq!(report["rows"][3]["SAMPLE"], 86.76);
    assert!(report["rows"][3].get("NVDA").is_none());
    sources
        .warehouse
        .with(|db| db.execute("UPDATE _sec_issuers SET cik=?1", [NVDA]))
        .unwrap();
    let error = sources
        .run(Caller::Dashboard, "reports", args, "2026-10-09", 0)
        .await
        .unwrap_err();
    assert!(error.contains("CIK mismatch"));
    assert_eq!(
        sources
            .warehouse
            .requests
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}

#[tokio::test]
async fn persisted_facts_share_the_disclosure_cutoff_with_sql() {
    let sources = Sources::default();
    let raw = facts();
    let stamp = Stamp {
        observed: "2026-10-10T12:00:00Z".into(),
        next_check: Utc::now().timestamp() + 3600,
        ..Default::default()
    };
    sources
        .warehouse
        .with(|db| {
            db.execute(
                "INSERT INTO _sec_issuers VALUES ('MU',?1),('NVDA',?2)",
                params![MU, NVDA],
            )?;
            stamp.save(db, INDEX)
        })
        .unwrap();
    for (cik, ticker) in [(MU, "MU"), (NVDA, "NVDA")] {
        let company = parse(&raw[cik.to_string()], cik).unwrap();
        sources
            .warehouse
            .with(|db| save(db, &format!("sec/{ticker}"), ticker, &company, &stamp))
            .unwrap();
    }
    let reports = sources
        .run(
            Caller::Dashboard,
            "reports",
            json!({"connection":"sec","quarters":"4"}),
            "2026-10-09",
            0,
        )
        .await
        .unwrap();
    assert!(reports["filings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["observedAt"] == stamp.observed));
    for (cutoff, expected) in [("2026-10-08", 0), ("2026-10-09", 1)] {
        let sql = json!({"connection":"warehouse","sql":"SELECT accession FROM sec_filings WHERE accession=?","params":["0000723125-26-000023"]});
        let result = sources
            .run(Caller::Agent, "sqlite_query", sql, cutoff, 0)
            .await
            .unwrap();
        assert_eq!(result["rows"].as_array().unwrap().len(), expected);
    }
    assert_eq!(
        sources
            .warehouse
            .requests
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}

#[test]
fn parses_submissions_extracts_company_facts_and_parses_form4_xml() {
    let manifest = json!({
        "filings": {
            "recent": {
                "accessionNumber": ["0001045810-26-000010", "0001045810-26-000011"],
                "form": ["10-Q", "4"],
                "filingDate": ["2026-08-26", "2026-08-28"],
                "reportDate": ["2026-07-26", "2026-08-26"],
                "primaryDocument": ["nvda-20260726.htm", "xslF345X05/form4.xml"],
                "items": [[], []],
                "primaryDocDescription": ["10-Q", "FORM 4"]
            }
        }
    });
    let rows = parse_submissions_json("NVDA", NVDA, &manifest, "2026-08-29T00:00:00Z").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].form, "10-Q");
    assert!(rows[0]
        .doc_url
        .ends_with("/1045810/000104581026000010/nvda-20260726.htm"));
    assert_eq!(strip_xslt_prefix("xslF345X05/form4.xml"), "form4.xml");
    assert_eq!(strip_xslt_prefix("form4.xml"), "form4.xml");

    // Extract facts from fixture with cutoff filtering and custom concept
    let raw = facts();
    let extracted = extract_company_facts(
        &raw["1045810"],
        FactGroup::Income,
        &[],
        4,
        date("2026-10-10").unwrap(),
    );
    assert!(extracted.iter().any(|r| r["field"] == "revenue"));
    assert!(extracted.iter().any(|r| r["field"] == "gross_profit"));
    assert!(extracted
        .iter()
        .all(|r| r["filed"].as_str().unwrap() <= "2026-10-10"));
    let custom = extract_company_facts(
        &raw["1045810"],
        FactGroup::All,
        &["GrossProfit".into()],
        2,
        date("2026-10-10").unwrap(),
    );
    assert!(!custom.is_empty());
    assert!(custom.iter().all(|r| r["tag"] == "GrossProfit"));

    // Parse Form 4 XML
    let xml = r#"<ownershipDocument>
            <reportingOwner>
                <reportingOwnerId><rptOwnerName>Huang Jen Hsun</rptOwnerName></reportingOwnerId>
                <reportingOwnerRelationship>
                    <isDirector>1</isDirector>
                    <isOfficer>1</isOfficer>
                    <officerTitle>President and CEO</officerTitle>
                </reportingOwnerRelationship>
            </reportingOwner>
            <nonDerivativeTable>
                <nonDerivativeTransaction>
                    <transactionDate><value>2026-08-25</value></transactionDate>
                    <transactionCoding><transactionCode>S</transactionCode></transactionCoding>
                    <transactionAmounts>
                        <transactionShares><value>120000</value></transactionShares>
                        <transactionPricePerShare><value>130.25</value></transactionPricePerShare>
                        <transactionAcquiredDisposedCode><value>D</value></transactionAcquiredDisposedCode>
                    </transactionAmounts>
                    <postTransactionAmounts>
                        <sharesOwnedFollowingTransaction><value>75000000</value></sharesOwnedFollowingTransaction>
                    </postTransactionAmounts>
                </nonDerivativeTransaction>
            </nonDerivativeTable>
        </ownershipDocument>"#;
    let txs = parse_form4_xml(xml);
    assert_eq!(txs.len(), 1);
    assert_eq!(txs[0].insider_name, "Huang Jen Hsun");
    assert_eq!(txs[0].insider_title, "President and CEO");
    assert!(txs[0].is_director);
    assert!(txs[0].is_officer);
    assert_eq!(txs[0].transaction_code, "S");
    assert_eq!(txs[0].shares, 120000.0);
    assert_eq!(txs[0].price, Some(130.25));
    assert_eq!(txs[0].acquired_disposed, "D");
    assert_eq!(txs[0].shares_after, Some(75000000.0));
}
#[tokio::test]
#[ignore = "SEC Company Facts, public financial statements"]
async fn filings_live() {
    let s = Sources::default();
    let args = json!({"connection":"sec","quarters":"8"});
    let (agent, board) = tokio::join!(
        s.run(Caller::Agent, "reports", args.clone(), "", 0),
        s.run(Caller::Dashboard, "reports", args.clone(), "", 0)
    );
    let r = agent.unwrap();
    assert_eq!(r, board.unwrap());
    assert_eq!(r["rows"].as_array().unwrap().len(), 8);
    assert_eq!(r["provider"], "SEC EDGAR");
    eprintln!(
        "SEC through {}, {} filings, {}",
        r["asOf"],
        r["filings"].as_array().unwrap().len(),
        r["periodEnds"]
    );
    eprintln!("{}", r["rows"]);
    let historical = s
        .run(
            Caller::Dashboard,
            "reports",
            json!({"connection":"sec","quarters":"4"}),
            "2026-10-10",
            0,
        )
        .await
        .unwrap();
    let filings = historical["filings"].as_array().unwrap();
    assert!(filings
        .iter()
        .all(|v| v["filed"].as_str().unwrap() <= "2026-10-10"));
    assert!(filings.iter().any(|v| v["symbol"] == "MU"
        && v["end"] == "2026-09-03"
        && v["grossMarginPct"] == 86.76
        && v["method"] == "annual_minus_nine_months"));
    assert!(filings.iter().any(|v| v["symbol"] == "NVDA"
        && v["end"] == "2026-07-26"
        && v["grossProfit"] == 72_142_000_000_i64
        && v["revenue"] == 96_221_000_000_i64
        && v["grossMarginPct"] == 74.98
        && v["method"] == "reported"));
    assert!(s
        .run(Caller::Dashboard, "reports", args, "1970-01-01", 0)
        .await
        .is_err());
    s.allow_market(false);
    assert!(s
        .run(
            Caller::Agent,
            "reports",
            json!({"connection":"sec","quarters":"8"}),
            "",
            1
        )
        .await
        .is_err());
}

#[tokio::test]
async fn insider_trades_skips_processed_form4_and_reports_reuses_fresh_submissions() {
    let sources = Sources::default();
    let fresh_stamp = Stamp {
        observed: "2026-10-10T12:00:00Z".into(),
        next_check: Utc::now().timestamp() + FILINGS_TTL,
        ..Default::default()
    };
    let stale_stamp = Stamp {
        observed: "2026-10-09T12:00:00Z".into(),
        next_check: 0,
        ..Default::default()
    };
    let company = parse(&facts()["723125"], MU).unwrap();
    let latest_accn = company.filings.last().unwrap().accession.clone();
    sources
            .warehouse
            .with(|db| {
                db.execute("INSERT INTO _sec_issuers VALUES ('MU',?1)", [MU])?;
                fresh_stamp.save(db, INDEX)?;
                // Stale reports stamp + fresh submissions cache containing the latest 10-K/10-Q.
                save(db, "sec/MU", "MU", &company, &stale_stamp)?;
                fresh_stamp.save(db, "sec/submissions/MU")?;
                db.execute(
                    "INSERT INTO _sec_submissions(symbol,accession,form,filed_date,report_date,primary_document,items,description,doc_url,observed_at)
                     VALUES('MU',?1,'10-K','2026-10-09','2026-09-03','mu.htm','','10-K','https://www.sec.gov/','2026-10-10T12:00:00Z')",
                    [&latest_accn],
                )?;
                // One Form 4 already marked processed (derivative-only, 0 rows in _sec_insiders)
                // and one non-XML Form 4 that should be marked permanently skipped without HTTP.
                db.execute(
                    "INSERT INTO _sec_submissions(symbol,accession,form,filed_date,report_date,primary_document,items,description,doc_url,observed_at)
                     VALUES('MU','0000723125-26-000901','4','2026-10-08','2026-10-07','form4.xml','','4','https://www.sec.gov/','2026-10-10T12:00:00Z'),
                           ('MU','0000723125-26-000902','4','2026-10-07','2026-10-06','form4.htm','','4','https://www.sec.gov/','2026-10-10T12:00:00Z')",
                    [],
                )?;
                Stamp {
                    observed: "2026-10-10T12:00:00Z".into(),
                    next_check: i64::MAX / 2,
                    ..Default::default()
                }
                .save(db, "sec/form4/MU/0000723125-26-000901")
            })
            .unwrap();

    // Reports reuses fresh _sec_submissions without hitting network and refreshes sec/MU stamp.
    let report = sources
        .run(
            Caller::Dashboard,
            "reports",
            json!({"connection":"sec","symbols":["MU"],"quarters":"4"}),
            "2026-10-09",
            0,
        )
        .await
        .unwrap();
    assert_eq!(report["rows"][3]["MU"], 86.76);
    assert!(sources.warehouse.stamp("sec/MU").unwrap().fresh());

    // Insider trades skips already-processed derivative-only Form 4 and marks non-XML skipped.
    let insiders = sources
        .run(
            Caller::Dashboard,
            "sec_insider_trades",
            json!({"connection":"sec","symbol":"MU","limit":10}),
            "2026-10-09",
            0,
        )
        .await
        .unwrap();
    assert_eq!(insiders["rows"], json!([]));
    assert!(sources
        .warehouse
        .stamp("sec/form4/MU/0000723125-26-000902")
        .unwrap()
        .fresh());
    assert_eq!(
        sources
            .warehouse
            .requests
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}

#[tokio::test]
async fn submissions_parser_and_filter_apply_before_truncation() {
    // Build a manifest with 240 newer Form 4 entries followed by an older 10-K and 10-K/A.
    let mut accns = Vec::with_capacity(242);
    let mut forms = Vec::with_capacity(242);
    let mut filed = Vec::with_capacity(242);
    let mut report = Vec::with_capacity(242);
    let mut docs = Vec::with_capacity(242);
    for i in 0..240 {
        accns.push(json!(format!("0001045810-26-{:06}", 9000 - i)));
        forms.push(json!("4"));
        filed.push(json!("2026-09-01"));
        report.push(json!("2026-08-30"));
        docs.push(json!("form4.xml"));
    }
    accns.push(json!("0001045810-26-000100"));
    forms.push(json!("10-K/A"));
    filed.push(json!("2026-04-01"));
    report.push(json!("2026-01-25"));
    docs.push(json!("nvda-10ka.htm"));

    accns.push(json!("0001045810-26-000050"));
    forms.push(json!("10-K"));
    filed.push(json!("2026-02-26"));
    report.push(json!("2026-01-25"));
    docs.push(json!("nvda-10k.htm"));

    let manifest = json!({
        "filings": {
            "recent": {
                "accessionNumber": accns,
                "form": forms,
                "filingDate": filed,
                "reportDate": report,
                "primaryDocument": docs,
            }
        }
    });

    let parsed =
        parse_submissions_json("NVDA", 1_045_810, &manifest, "2026-09-02T00:00:00Z").unwrap();
    assert_eq!(parsed.len(), 242);

    let sources = Sources::default();
    let fresh = Stamp {
        observed: "2026-09-02T00:00:00Z".into(),
        next_check: i64::MAX / 2,
        ..Default::default()
    };
    sources
            .warehouse
            .with(|db| {
                db.execute("INSERT INTO _sec_issuers VALUES('NVDA', 1045810)", [])?;
                fresh.save(db, INDEX)?;
                fresh.save(db, "sec/submissions/NVDA")?;
                let mut stmt = db.prepare(
                    "INSERT INTO _sec_submissions(symbol,accession,form,filed_date,report_date,primary_document,items,description,doc_url,observed_at)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                )?;
                for r in &parsed {
                    stmt.execute(params![
                        &r.symbol,
                        &r.accession,
                        &r.form,
                        &r.filed_date,
                        &r.report_date,
                        &r.primary_document,
                        &r.items,
                        &r.description,
                        &r.doc_url,
                        &r.observed_at,
                    ])?;
                }
                Ok(())
            })
            .unwrap();

    // Querying for 10-K with a cutoff after the 240 Form 4s must still return both 10-K/A and 10-K.
    let all_10k = sources
        .run(
            Caller::Agent,
            "sec_filings_list",
            json!({"connection": "sec", "symbol": "NVDA", "forms": ["10-K"], "limit": 10}),
            "2026-09-02",
            0,
        )
        .await
        .unwrap();
    let rows = all_10k["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["form"], "10-K/A");
    assert_eq!(rows[1]["form"], "10-K");

    // Historical cutoff between 10-K and 10-K/A returns only the original 10-K.
    let historical = sources
        .run(
            Caller::Agent,
            "sec_filings_list",
            json!({"connection": "sec", "symbol": "NVDA", "forms": ["10-K"], "limit": 10}),
            "2026-03-15",
            0,
        )
        .await
        .unwrap();
    let hist_rows = historical["rows"].as_array().unwrap();
    assert_eq!(hist_rows.len(), 1);
    assert_eq!(hist_rows[0]["form"], "10-K");
    assert_eq!(hist_rows[0]["filed_date"], "2026-02-26");
}
