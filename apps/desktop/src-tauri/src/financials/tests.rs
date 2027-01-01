use super::schema::PeriodFilter;
use super::*;

#[test]
fn scales_units_derives_margins_detects_unit_mismatch_and_supports_undo() {
    let w = Warehouse::temporary();
    let saved = save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "NVDA",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q2",
                    "periodStart": "2025-04-28",
                    "periodEnd": "2025-07-27",
                    "filedDate": "2025-08-27",
                    "currency": "USD",
                    "basis": "GAAP",
                    "form": "10-Q",
                    "amountUnit": "millions",
                    "sharesUnit": "millions",
                    "revenue": 35082,
                    "grossProfit": 26156,
                    "operatingIncome": 21869,
                    "netIncome": 19309,
                    "epsDiluted": 0.78,
                    "operatingCashFlow": 17627,
                    "capex": -813,
                    "sharesDiluted": 24774,
                    "guidanceRevenueLow": 36750,
                    "guidanceRevenueHigh": 38250,
                    "accession": "0001045810-25-000100",
                    "sourceType": "sec_filing",
                    "extraMetrics": [
                        {"key": "data_center_revenue", "label": "Data Center Revenue", "group": "Segment", "value": 30771, "unit": "millions USD"}
                    ]
                }]
            }),
            "codex",
        )
        .unwrap();
    assert_eq!(saved["saved"], true);
    assert_eq!(saved["inserted"], 1);
    assert_eq!(saved["extraMetricsCount"], 1);
    let batch_id = saved["batchId"].as_str().unwrap().to_owned();

    // Read back with Point-in-Time filtering
    let before = query_stored(
        &w,
        &["NVDA".into()],
        None,
        PeriodFilter::Quarterly,
        8,
        true,
        "2025-08-26",
    )
    .unwrap();
    assert_eq!(before["rows"].as_array().unwrap().len(), 0);
    let after = query_stored(
        &w,
        &["NVDA".into()],
        None,
        PeriodFilter::Quarterly,
        8,
        true,
        "2025-08-27",
    )
    .unwrap();
    let row = &after["rows"][0];
    assert_eq!(row["revenue"], 35_082_000_000.0);
    assert_eq!(row["capex"], 813_000_000.0);
    assert_eq!(row["free_cash_flow"], 16_814_000_000.0);
    assert_eq!(row["gross_margin_pct"], 74.56);
    assert_eq!(row["shares_diluted"], 24_774_000_000.0);
    assert_eq!(
        row["extra_metrics"]["data_center_revenue"]["value"],
        30771.0
    );

    // Magnitude continuity guard catches forgotten amountUnit="millions" on next quarter
    let bad_unit = save_batch(
        &w,
        json!({
            "records": [{
                "symbol": "NVDA",
                "fiscalYear": 2026,
                "fiscalPeriod": "Q3",
                "periodEnd": "2025-10-26",
                "filedDate": "2025-11-20",
                "amountUnit": "ones",
                "revenue": 39331,
                "sourceType": "sec_filing",
                "notes": "Q3 10-Q"
            }]
        }),
        "codex",
    );
    assert!(bad_unit.is_err());
    assert!(bad_unit.unwrap_err().contains("50 倍"));

    // Margin mismatch guard catches bad AI math
    let bad_margin = save_batch(
        &w,
        json!({
            "records": [{
                "symbol": "MSFT",
                "fiscalYear": 2026,
                "fiscalPeriod": "Q1",
                "periodEnd": "2025-09-30",
                "filedDate": "2025-10-30",
                "amountUnit": "millions",
                "revenue": 65000,
                "grossProfit": 45500,
                "grossMarginPct": 85.0,
                "sourceType": "sec_filing",
                "notes": "10-Q"
            }]
        }),
        "codex",
    );
    assert!(bad_margin.is_err());
    assert!(bad_margin.unwrap_err().contains("校验不一致"));

    // Undo cleanly removes inserted records and metrics
    let undone = undo_batch(&w, &batch_id).unwrap();
    assert_eq!(undone["undone"], true);
    assert_eq!(undone["removedRows"], 1);
    assert_eq!(undone["removedMetrics"], 1);
    let empty = query_stored(
        &w,
        &["NVDA".into()],
        None,
        PeriodFilter::All,
        8,
        true,
        "2026-12-31",
    )
    .unwrap();
    assert_eq!(empty["rows"].as_array().unwrap().len(), 0);
}

#[test]
fn cross_verifies_against_sec_filings_and_restores_previous_row_on_undo() {
    let w = Warehouse::temporary();
    w.with(|db| {
            db.execute(
                "INSERT INTO _filings(
                    symbol,accession,filed,period_end,fy,fp,
                    period_start,revenue,gross_profit,revenue_tag,
                    cumulative_start,cumulative_revenue,cumulative_gross_profit,cumulative_tag,observed_at
                 ) VALUES(
                    'NVDA','0001045810-26-000088','2026-08-26','2026-07-26',2027,'Q2',
                    '2026-04-27',96221000000,72142000000,'Revenues',
                    NULL,NULL,NULL,NULL,'2026-08-26T22:00:00Z'
                 )",
                [],
            )
        })
        .unwrap();

    let first = save_batch(
        &w,
        json!({
            "records": [{
                "symbol": "NVDA",
                "fiscalYear": 2027,
                "fiscalPeriod": "Q2",
                "periodEnd": "2026-07-26",
                "filedDate": "2026-08-26",
                "currency": "USD",
                "basis": "GAAP",
                "amountUnit": "millions",
                "revenue": 96221,
                "grossProfit": 72142,
                "accession": "0001045810-26-000088",
                "sourceType": "sec_filing"
            }]
        }),
        "codex",
    )
    .unwrap();
    assert_eq!(first["secMatched"], 1);
    assert_eq!(first["items"][0]["verification"], "sec_matched");

    // Overwrite with an updated note/EPS in a second batch, then undo second batch
    let second = save_batch(
        &w,
        json!({
            "records": [{
                "symbol": "NVDA",
                "fiscalYear": 2027,
                "fiscalPeriod": "Q2",
                "periodEnd": "2026-07-26",
                "filedDate": "2026-08-26",
                "currency": "USD",
                "basis": "GAAP",
                "amountUnit": "millions",
                "revenue": 96221,
                "grossProfit": 72142,
                "epsDiluted": 1.45,
                "accession": "0001045810-26-000088",
                "sourceType": "sec_filing",
                "notes": "Updated with EPS"
            }]
        }),
        "codex",
    )
    .unwrap();
    assert_eq!(second["updated"], 1);
    let second_id = second["batchId"].as_str().unwrap().to_owned();
    w.with(|c| {
        let fin = read_one_financial(c, "NVDA", 2027, FiscalPeriod::Q2, Basis::Gaap, "2026-08-26")?
            .expect("overwritten financial row");
        assert_eq!(fin.verification, Verification::SecMatched);
        assert_eq!(fin.source_type, super::schema::SourceType::SecFiling);
        assert_eq!(fin.eps_diluted, Some(1.45));
        assert_eq!(fin.batch_id, second_id);
        let rows: i64 =
            c.query_row("SELECT COUNT(*) FROM _company_financials", [], |r| r.get(0))?;
        assert_eq!(rows, 1);
        Ok(())
    })
    .unwrap();
    let undone = undo_batch(&w, &second_id).unwrap();
    assert_eq!(undone["restoredRows"], 1);

    let restored = query_stored(
        &w,
        &["NVDA".into()],
        Some(Basis::Gaap),
        PeriodFilter::Quarterly,
        4,
        false,
        "2026-08-26",
    )
    .unwrap();
    assert_eq!(restored["rows"].as_array().unwrap().len(), 1);
    assert!(restored["rows"][0]["eps_diluted"].is_null());
    assert_eq!(restored["rows"][0]["verification"], "sec_matched");
}

#[test]
fn rejects_out_of_order_undo_for_financials_and_metrics_without_corrupting_newer_batch() {
    let w = Warehouse::temporary();
    let submit = |rev: f64, dc: f64, note: &str| {
        save_batch(
                &w,
                json!({
                    "records": [{
                        "symbol": "NVDA",
                        "fiscalYear": 2027,
                        "fiscalPeriod": "Q2",
                        "periodEnd": "2026-07-26",
                        "filedDate": "2026-08-26",
                        "currency": "USD",
                        "basis": "GAAP",
                        "amountUnit": "millions",
                        "revenue": rev,
                        "sourceType": "sec_filing",
                        "notes": note,
                        "extraMetrics": [
                            {"key": "data_center_revenue", "label": "Data Center", "group": "Segment", "value": dc, "unit": "millions USD"}
                        ]
                    }]
                }),
                "codex",
            )
            .unwrap()["batchId"]
                .as_str()
                .unwrap()
                .to_owned()
    };

    let batch_a = submit(90_000.0, 80_000.0, "batch A");
    let batch_b = submit(95_000.0, 85_000.0, "batch B");
    let batch_c = submit(98_000.0, 88_000.0, "batch C");
    w.with(|c| {
        let metric = read_one_metric(
            c,
            "NVDA",
            2027,
            FiscalPeriod::Q2,
            Basis::Gaap,
            "data_center_revenue",
            "2026-08-26",
        )?
        .expect("overwritten metric row");
        assert_eq!(metric.value, 88_000.0);
        assert_eq!(metric.batch_id, batch_c);
        let rows: i64 =
            c.query_row("SELECT COUNT(*) FROM _company_financial_metrics", [], |r| {
                r.get(0)
            })?;
        assert_eq!(rows, 1);
        Ok(())
    })
    .unwrap();

    // Disjoint batch on another symbol can still be undone independently.
    let batch_d = save_batch(
        &w,
        json!({
            "records": [{
                "symbol": "MSFT",
                "fiscalYear": 2026,
                "fiscalPeriod": "Q1",
                "periodEnd": "2025-09-30",
                "filedDate": "2025-10-30",
                "amountUnit": "millions",
                "revenue": 65_000,
                "sourceType": "earnings_release",
                "notes": "disjoint MSFT"
            }]
        }),
        "codex",
    )
    .unwrap()["batchId"]
        .as_str()
        .unwrap()
        .to_owned();

    // Out-of-order undo of B (update) and A (insert) must fail closed with localized error payloads and preserve C intact.
    for stale_id in [&batch_b, &batch_a] {
        let err = undo_batch(&w, stale_id).unwrap_err();
        let parsed: Value = serde_json::from_str(&err)
            .unwrap_or_else(|_| panic!("expected localized JSON error, got: {err}"));
        assert_eq!(parsed["key"], "error.financialsRowOverwritten");
        assert_eq!(parsed["params"]["symbol"], "NVDA");
        assert_eq!(parsed["params"]["year"], 2027);
        assert_eq!(parsed["params"]["period"], "Q2");
        assert_eq!(parsed["params"]["basis"], "GAAP");
        let current = query_stored(
            &w,
            &["NVDA".into()],
            Some(Basis::Gaap),
            PeriodFilter::Quarterly,
            4,
            true,
            "2026-08-26",
        )
        .unwrap();
        assert_eq!(current["rows"][0]["revenue"], 98_000_000_000.0);
        assert_eq!(current["rows"][0]["notes"], "batch C");
        assert_eq!(
            current["rows"][0]["extra_metrics"]["data_center_revenue"]["value"],
            88_000.0
        );
        let undone_flag: i64 = w
            .with(|db| {
                db.query_row(
                    "SELECT undone FROM _financial_batches WHERE batch_id=?1",
                    [stale_id],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(undone_flag, 0);
    }

    // Legacy snapshot (without written_financials/written_metrics) also refuses out-of-order undo.
    w.with(|db| {
        let raw: String = db.query_row(
            "SELECT snapshot FROM _financial_batches WHERE batch_id=?1",
            [&batch_b],
            |r| r.get(0),
        )?;
        let mut val: Value = serde_json::from_str(&raw).unwrap();
        val.as_object_mut().unwrap().remove("written_financials");
        val.as_object_mut().unwrap().remove("written_metrics");
        db.execute(
            "UPDATE _financial_batches SET snapshot=?1 WHERE batch_id=?2",
            params![val.to_string(), &batch_b],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&undo_batch(&w, &batch_b).unwrap_err()).unwrap()["key"],
        "error.financialsRowOverwritten"
    );
    // Legacy insert snapshot (no prior_financials/prior_metrics and no written_* keys) triggers batch-level fallback key.
    let batch_legacy_err = {
        let w2 = Warehouse::temporary();
        let first = save_batch(
            &w2,
            json!({
                "records": [{
                    "symbol": "AAPL",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q1",
                    "periodEnd": "2025-12-27",
                    "filedDate": "2026-01-30",
                    "amountUnit": "millions",
                    "revenue": 124_000,
                    "sourceType": "sec_filing",
                    "notes": "legacy batch 1"
                }]
            }),
            "codex",
        )
        .unwrap()["batchId"]
            .as_str()
            .unwrap()
            .to_owned();
        save_batch(
            &w2,
            json!({
                "records": [{
                    "symbol": "AAPL",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q1",
                    "periodEnd": "2025-12-27",
                    "filedDate": "2026-01-30",
                    "amountUnit": "millions",
                    "revenue": 125_000,
                    "sourceType": "sec_filing",
                    "notes": "legacy batch 2"
                }]
            }),
            "codex",
        )
        .unwrap();
        w2.with(|db| {
            db.execute(
                "UPDATE _financial_batches SET snapshot=?1 WHERE batch_id=?2",
                params![r#"{"prior_financials":[],"prior_metrics":[]}"#, &first],
            )?;
            Ok(())
        })
        .unwrap();
        let legacy_err = undo_batch(&w2, &first).unwrap_err();
        w2.with(|db| {
                db.execute(
                    r#"UPDATE _financial_batches SET snapshot='{"prior_financials":"bad"}' WHERE batch_id=?1"#,
                    [&first],
                )?;
                Ok(())
            })
            .unwrap();
        let corrupt_err: Value =
            serde_json::from_str(&undo_batch(&w2, &first).unwrap_err()).unwrap();
        assert_eq!(corrupt_err["key"], "error.financialsBatchSnapshotCorrupt");
        assert!(corrupt_err["params"]["detail"]
            .as_str()
            .is_some_and(|s| !s.is_empty()));
        legacy_err
    };
    assert_eq!(batch_legacy_err, "error.financialsBatchOverwritten");

    // Metric-only overwrite returns the localized metric overwrite error key.
    w.with(|db| {
        db.execute(
            "UPDATE _company_financial_metrics SET batch_id='newer_metric_batch' WHERE batch_id=?1",
            [&batch_c],
        )?;
        Ok(())
    })
    .unwrap();
    let metric_err: Value = serde_json::from_str(&undo_batch(&w, &batch_c).unwrap_err()).unwrap();
    assert_eq!(metric_err["key"], "error.financialsMetricOverwritten");
    assert_eq!(metric_err["params"]["metric"], "data_center_revenue");
    w.with(|db| {
        db.execute(
            "UPDATE _company_financial_metrics SET batch_id=?1 WHERE batch_id='newer_metric_batch'",
            [&batch_c],
        )?;
        Ok(())
    })
    .unwrap();

    // Standard undo error paths also return clean i18n keys without SQLite prefixes.
    assert_eq!(
        undo_batch(&w, "   ").unwrap_err(),
        "error.financialsBatchRequired"
    );
    assert_eq!(
        undo_batch(&w, "missing_batch_id").unwrap_err(),
        "error.financialsBatchNotFound"
    );

    // Disjoint batch D can still be undone cleanly at any time, and repeating returns already-undone key.
    assert_eq!(undo_batch(&w, &batch_d).unwrap()["undone"], true);
    assert_eq!(
        undo_batch(&w, &batch_d).unwrap_err(),
        "error.financialsBatchAlreadyUndone"
    );

    // Undoing in reverse order C -> B -> A succeeds and restores each prior revision cleanly.
    assert_eq!(undo_batch(&w, &batch_c).unwrap()["restoredRows"], 1);
    let after_c = query_stored(
        &w,
        &["NVDA".into()],
        Some(Basis::Gaap),
        PeriodFilter::Quarterly,
        4,
        true,
        "2026-08-26",
    )
    .unwrap();
    assert_eq!(after_c["rows"][0]["revenue"], 95_000_000_000.0);
    assert_eq!(
        after_c["rows"][0]["extra_metrics"]["data_center_revenue"]["value"],
        85_000.0
    );

    assert_eq!(undo_batch(&w, &batch_b).unwrap()["restoredRows"], 1);
    let after_b = query_stored(
        &w,
        &["NVDA".into()],
        Some(Basis::Gaap),
        PeriodFilter::Quarterly,
        4,
        true,
        "2026-08-26",
    )
    .unwrap();
    assert_eq!(after_b["rows"][0]["revenue"], 90_000_000_000.0);
    assert_eq!(
        after_b["rows"][0]["extra_metrics"]["data_center_revenue"]["value"],
        80_000.0
    );

    assert_eq!(undo_batch(&w, &batch_a).unwrap()["removedRows"], 1);
    let empty = query_stored(
        &w,
        &["NVDA".into()],
        Some(Basis::Gaap),
        PeriodFilter::All,
        4,
        true,
        "2026-08-26",
    )
    .unwrap();
    assert!(empty["rows"].as_array().unwrap().is_empty());
}

#[test]
fn accepts_every_source_type_variant_against_sqlite_check() {
    let w = Warehouse::temporary();
    let variants = [
        ("sec_xbrl", 2022, "Q1", "2022-03-31", "2022-05-01"),
        ("sec_filing", 2022, "Q2", "2022-06-30", "2022-08-01"),
        ("earnings_release", 2022, "Q3", "2022-09-30", "2022-11-01"),
        (
            "investor_presentation",
            2022,
            "Q4",
            "2022-12-31",
            "2023-02-01",
        ),
        ("web_verified", 2022, "FY", "2022-12-31", "2023-02-15"),
    ];
    let records: Vec<Value> = variants
        .iter()
        .map(|(st, fy, fp, end, filed)| {
            json!({
                "symbol": "AAPL",
                "fiscalYear": fy,
                "fiscalPeriod": fp,
                "periodEnd": end,
                "filedDate": filed,
                "amountUnit": "millions",
                "revenue": if *fp == "FY" { 394_000 } else { 95_000 },
                "sourceType": st,
                "notes": format!("source_type={st}")
            })
        })
        .collect();

    let saved = save_batch(&w, json!({ "records": records }), "codex").unwrap();
    assert_eq!(saved["saved"], true);
    assert_eq!(saved["inserted"], variants.len());

    let stored = query_stored(
        &w,
        &["AAPL".into()],
        Some(Basis::Gaap),
        PeriodFilter::All,
        10,
        false,
        "2024-01-01",
    )
    .unwrap();
    let actual: BTreeSet<&str> = stored["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["source_type"].as_str().unwrap())
        .collect();
    let expected: BTreeSet<&str> = variants.iter().map(|(st, ..)| *st).collect();
    assert_eq!(actual, expected);
}

#[test]
fn preserves_prior_disclosures_across_amended_filings_for_pit_queries() {
    let w = Warehouse::temporary();
    save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "NVDA",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q2",
                    "periodEnd": "2025-07-27",
                    "filedDate": "2025-08-27",
                    "currency": "USD",
                    "basis": "GAAP",
                    "form": "10-Q",
                    "amountUnit": "millions",
                    "revenue": 35082,
                    "sourceType": "sec_filing",
                    "notes": "Original 10-Q",
                    "extraMetrics": [
                        {"key": "data_center_revenue", "label": "Data Center", "value": 30771, "unit": "millions USD"}
                    ]
                }]
            }),
            "codex",
        )
        .unwrap();

    let amended = save_batch(
            &w,
            json!({
                "records": [{
                    "symbol": "NVDA",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q2",
                    "periodEnd": "2025-07-27",
                    "filedDate": "2026-02-26",
                    "currency": "USD",
                    "basis": "GAAP",
                    "form": "10-Q/A",
                    "amountUnit": "millions",
                    "revenue": 35200,
                    "sourceType": "sec_filing",
                    "notes": "Amended 10-Q/A",
                    "extraMetrics": [
                        {"key": "data_center_revenue", "label": "Data Center", "value": 30900, "unit": "millions USD"}
                    ]
                }]
            }),
            "codex",
        )
        .unwrap();
    assert_eq!(amended["inserted"], 1);
    let amended_id = amended["batchId"].as_str().unwrap().to_owned();

    // Cutoff between original and amended returns the original 10-Q version.
    let between = query_stored(
        &w,
        &["NVDA".into()],
        Some(Basis::Gaap),
        PeriodFilter::Quarterly,
        8,
        true,
        "2025-10-01",
    )
    .unwrap();
    assert_eq!(between["rows"].as_array().unwrap().len(), 1);
    assert_eq!(between["rows"][0]["filed_date"], "2025-08-27");
    assert_eq!(between["rows"][0]["revenue"], 35_082_000_000.0);
    assert_eq!(
        between["rows"][0]["extra_metrics"]["data_center_revenue"]["value"],
        30771.0
    );

    // Cutoff on/after amended returns only the latest amended version (no duplicates).
    let latest = query_stored(
        &w,
        &["NVDA".into()],
        Some(Basis::Gaap),
        PeriodFilter::Quarterly,
        8,
        true,
        "2026-03-01",
    )
    .unwrap();
    assert_eq!(latest["rows"].as_array().unwrap().len(), 1);
    assert_eq!(latest["rows"][0]["filed_date"], "2026-02-26");
    assert_eq!(latest["rows"][0]["revenue"], 35_200_000_000.0);
    assert_eq!(
        latest["rows"][0]["extra_metrics"]["data_center_revenue"]["value"],
        30900.0
    );

    // Undoing the amended batch restores the latest view to the original 10-Q.
    undo_batch(&w, &amended_id).unwrap();
    let after_undo = query_stored(
        &w,
        &["NVDA".into()],
        Some(Basis::Gaap),
        PeriodFilter::Quarterly,
        8,
        true,
        "2026-03-01",
    )
    .unwrap();
    assert_eq!(after_undo["rows"].as_array().unwrap().len(), 1);
    assert_eq!(after_undo["rows"][0]["filed_date"], "2025-08-27");
    assert_eq!(after_undo["rows"][0]["revenue"], 35_082_000_000.0);
}

#[test]
fn accepts_balance_sheet_and_other_preset_numeric_fields_without_income_metrics() {
    let w = Warehouse::temporary();
    let saved = save_batch(
        &w,
        json!({
            "records": [
                {
                    "symbol": "AAPL",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q2",
                    "periodEnd": "2026-03-28",
                    "filedDate": "2026-05-01",
                    "amountUnit": "millions",
                    "totalAssets": 360_000,
                    "totalLiabilities": 290_000,
                    "stockholdersEquity": 70_000,
                    "totalDebt": 100_000,
                    "sourceType": "sec_filing",
                    "notes": "Balance-sheet-only filing extract"
                },
                {
                    "symbol": "MSFT",
                    "fiscalYear": 2026,
                    "fiscalPeriod": "Q3",
                    "periodEnd": "2026-03-31",
                    "filedDate": "2026-04-30",
                    "epsBasic": 3.46,
                    "sourceType": "earnings_release",
                    "notes": "EPS basic only"
                },
                {
                    "symbol": "NVDA",
                    "fiscalYear": 2027,
                    "fiscalPeriod": "Q1",
                    "periodEnd": "2026-04-26",
                    "filedDate": "2026-05-20",
                    "amountUnit": "millions",
                    "guidanceRevenueHigh": 45_000,
                    "sourceType": "earnings_release",
                    "notes": "Guidance high only"
                }
            ]
        }),
        "codex",
    )
    .unwrap();
    assert_eq!(saved["inserted"], 3);

    let aapl = query_stored(
        &w,
        &["AAPL".into()],
        Some(Basis::Gaap),
        PeriodFilter::Quarterly,
        4,
        false,
        "2026-05-02",
    )
    .unwrap();
    assert_eq!(aapl["rows"][0]["total_assets"], 360_000_000_000.0);
    assert_eq!(aapl["rows"][0]["stockholders_equity"], 70_000_000_000.0);

    // Completely empty numeric/extra payload is still rejected.
    let empty_err = save_batch(
        &w,
        json!({
            "records": [{
                "symbol": "AAPL",
                "fiscalYear": 2026,
                "fiscalPeriod": "Q3",
                "periodEnd": "2026-06-27",
                "filedDate": "2026-08-01",
                "sourceType": "sec_filing",
                "notes": "No numeric metrics supplied"
            }]
        }),
        "codex",
    )
    .unwrap_err();
    assert!(
        empty_err.contains("至少需要提供一项有效财务或指引数值"),
        "{empty_err}"
    );
}
