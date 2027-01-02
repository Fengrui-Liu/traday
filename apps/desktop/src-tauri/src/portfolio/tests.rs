use super::*;
use crate::{methods::ConstraintMode, sources::Sources, tools::Caller};

fn query_all_holdings(w: &Warehouse, broker: Option<Broker>, account_id: Option<&str>) -> Value {
    query_holdings(
        w,
        QueryHoldingsArgs {
            broker,
            account_id: account_id.map(str::to_owned),
            symbol: None,
            asset_class: None,
            limit: 50,
        },
        Caller::Agent,
    )
    .unwrap()
}

fn sync_account(
    w: &Warehouse,
    broker: &str,
    account_id: &str,
    as_of: &str,
    nav: f64,
    cash: f64,
    positions: Value,
) -> Value {
    sync_batch(
        w,
        json!({
            "broker": broker,
            "accountId": account_id,
            "asOf": as_of,
            "netLiquidation": nav,
            "totalCash": cash,
            "positions": positions,
        }),
        "codex",
    )
    .unwrap()
}

#[test]
fn sync_computes_derived_metrics_diffs_and_lifo_undo_atomically() {
    let w = Warehouse::temporary();

    // 1. Initial sync (strict enum schema, auto-derived cost/mv/pnl/weight, zero-qty skipped).
    let first = sync_batch(
        &w,
        json!({
            "broker": "ibkr",
            "accountId": "U***1234",
            "accountName": "IBKR Margin",
            "accountType": "margin",
            "baseCurrency": "USD",
            "asOf": "2026-03-01",
            "totalCash": 20000,
            "positions": [
                {"symbol": "nvda", "name": "NVIDIA", "market": "US", "quantity": 100, "avgCost": 120.0, "marketPrice": 150.0},
                {"symbol": "SPY", "assetClass": "etf", "market": "US", "quantity": 50, "avgCost": 500.0, "marketPrice": 520.0},
                {"symbol": "CLOSED", "quantity": 0, "avgCost": 10.0, "marketPrice": 12.0}
            ]
        }),
        "codex",
    )
    .unwrap();

    assert_eq!(first["broker"], "ibkr");
    assert_eq!(first["accountKey"], "ibkr:U***1234");
    assert_eq!(first["isInitialSync"], true);
    // Market value = 15000 + 26000 = 41000; NAV = 41000 + 20000 = 61000.
    assert_eq!(first["summary"]["marketValue"], 41000.0);
    assert_eq!(first["summary"]["netLiquidation"], 61000.0);
    assert_eq!(first["summary"]["unrealizedPnl"], 4000.0);
    assert_eq!(first["summary"]["positionsCount"], 2);
    assert_eq!(first["diff"]["addedCount"], 2);
    let batch1 = first["batchId"].as_str().unwrap().to_owned();

    // 2. Second sync on next day: NVDA increased, SPY closed, HK stock & option added.
    let second = sync_batch(
        &w,
        json!({
            "broker": "ibkr",
            "accountId": "U***1234",
            "accountType": "margin",
            "baseCurrency": "USD",
            "asOf": "2026-03-02",
            "netLiquidation": 68000,
            "cashBalances": [
                {"currency": "USD", "amount": 12000, "baseEquivalent": 12000},
                {"currency": "HKD", "amount": 7800, "baseEquivalent": 1000}
            ],
            "positions": [
                {"symbol": "NVDA", "name": "NVIDIA", "market": "US", "quantity": 120, "avgCost": 125.0, "marketPrice": 160.0},
                {"symbol": "0700.HK", "name": "Tencent", "market": "HK", "currency": "HKD", "quantity": 100, "avgCost": 380.0, "marketPrice": 420.0},
                {
                    "symbol": "NVDA 20260619 180 C",
                    "underlying": "NVDA",
                    "assetClass": "option",
                    "market": "US",
                    "quantity": 2,
                    "costBasis": 1400.0,
                    "marketValue": 1800.0,
                    "expiry": "2026-06-19",
                    "strike": 180.0,
                    "putCall": "C"
                }
            ]
        }),
        "codex",
    )
    .unwrap();

    assert_eq!(second["isInitialSync"], false);
    assert_eq!(second["summary"]["totalCash"], 13000.0);
    assert_eq!(second["summary"]["netLiquidationDelta"], 7000.0);
    assert_eq!(second["summary"]["totalCashDelta"], -7000.0);
    assert_eq!(second["diff"]["addedCount"], 2); // 0700.HK + NVDA option
    assert_eq!(second["diff"]["removedCount"], 1); // SPY
    assert_eq!(second["diff"]["changedCount"], 1); // NVDA +20
    assert_eq!(second["diff"]["changed"][0]["quantityDelta"], 20.0);
    let hk_row = query_all_holdings(&w, Some(Broker::Ibkr), None)["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["symbol"] == "0700.HK")
        .cloned()
        .unwrap();
    assert_eq!(hk_row["market"], "HK");
    let batch2 = second["batchId"].as_str().unwrap().to_owned();
    w.with(|c| {
        let holdings = read_account_holdings(c, "ibkr:U***1234")?;
        let opt = holdings
            .iter()
            .find(|h| h.asset_class == "option")
            .expect("option holding");
        assert_eq!(
            (opt.expiry.as_deref(), opt.strike, opt.put_call.as_deref()),
            (Some("2026-06-19"), Some(180.0), Some("C"))
        );
        assert_eq!(opt.batch_id, batch2);
        assert!(insert_holding(c, opt).is_err());

        let cash = read_account_cash(c, "ibkr:U***1234")?;
        assert_eq!(cash.len(), 2);
        assert_eq!(cash[0].batch_id, batch2);
        assert!(insert_cash(c, &cash[0]).is_err());
        Ok(())
    })
    .unwrap();

    // Out-of-order undo of batch1 must fail closed.
    assert!(undo_batch(&w, &batch1)
        .unwrap_err()
        .contains("portfolioBatchSuperseded"));

    // Undo batch2 restores exact batch1 holdings, cash, and removes 2026-03-02 snapshot.
    let undone2 = undo_batch(&w, &batch2).unwrap();
    assert_eq!(undone2["undone"], true);
    assert_eq!(undone2["restoredHoldings"], 2);
    assert_eq!(undone2["restoredCash"], 1);
    assert_eq!(undone2["restoredSnapshot"], false);

    let after_undo2 = query_all_holdings(&w, Some(Broker::Ibkr), None);
    assert_eq!(after_undo2["rows"].as_array().unwrap().len(), 2);
    assert_eq!(after_undo2["cashBalances"][0]["amount"], 20000.0);

    // Now batch1 can be undone cleanly, leaving the account empty.
    assert_eq!(undo_batch(&w, &batch1).unwrap()["restoredHoldings"], 0);
    assert!(undo_batch(&w, &batch1)
        .unwrap_err()
        .contains("portfolioBatchAlreadyUndone"));

    let empty = query_snapshots(
        &w,
        QuerySnapshotsArgs {
            broker: None,
            account_id: None,
            limit: 30,
        },
        Caller::Agent,
    )
    .unwrap();
    assert!(empty["rows"].as_array().unwrap().is_empty());
}

#[test]
fn rejects_invalid_inputs_and_option_mismatches() {
    let w = Warehouse::temporary();
    for bad in [
        json!({"broker": "Interactive Brokers", "positions": []}),
        json!({"broker": "ibkr", "positions": [{"symbol": "AAPL", "assetClass": "STK", "quantity": 10}]}),
        json!({"broker": "ibkr", "positions": [{"symbol": "AAPL", "quantity": 10, "expiry": "2026-06-19"}]}),
        json!({"broker": "ibkr", "baseCurrency": "US", "positions": []}),
        json!({"broker": "ibkr", "baseCurrency": "123", "positions": []}),
        json!({"broker": "ibkr", "positions": [{"symbol": "AAPL", "assetClass": "option", "quantity": 1, "strike": 0.0}]}),
        json!({"broker": "ibkr", "notes": "x".repeat(601), "positions": []}),
        json!({"broker": "ibkr", "accountId": "Bearer secret-token", "positions": []}),
        // Omitting `positions` must be rejected rather than silently liquidating holdings.
        json!({"broker": "ibkr", "totalCash": 50_000.0}),
    ] {
        assert!(sync_batch(&w, bad, "codex").is_err());
    }
    // Verify JSON Schema publishes strict enum + pattern + range constraints and requires `positions`.
    let schema = crate::tools::portfolio::sync_portfolio_spec().parameters;
    let text = schema.to_string();
    assert!(text.contains("\"ibkr\"") && text.contains("\"other\""));
    assert!(text.contains("exclusiveMinimum") && text.contains("^[A-Za-z]{3}$"));
    let required = schema["required"].as_array().unwrap();
    assert!(required.iter().any(|v| v == "broker"));
    assert!(required.iter().any(|v| v == "positions"));

    // Validation errors emit localized keys/payloads rather than raw language-specific text.
    let bad_date = sync_batch(
        &w,
        json!({"broker": "ibkr", "asOf": "2026-02-30", "positions": []}),
        "codex",
    )
    .unwrap_err();
    let bad_date_json: Value = serde_json::from_str(&bad_date).unwrap();
    assert_eq!(bad_date_json["key"], "error.portfolioInvalidDate");
    assert_eq!(bad_date_json["params"]["field"], "asOf");
    assert_eq!(bad_date_json["params"]["value"], "2026-02-30");

    let bad_account = sync_batch(
        &w,
        json!({"broker": "ibkr", "accountId": "Bearer secret", "positions": []}),
        "codex",
    )
    .unwrap_err();
    assert_eq!(bad_account, "error.portfolioInvalidAccountId");
}

#[test]
fn multi_account_isolation_and_same_day_resync_undo() {
    let w = Warehouse::temporary();
    let a1_batch = sync_account(
        &w,
        "ibkr",
        "U***1111",
        "2026-03-15",
        100_000.0,
        20_000.0,
        json!([{"symbol": "NVDA", "quantity": 100, "avgCost": 120.0, "marketPrice": 150.0}]),
    )["batchId"]
        .as_str()
        .unwrap()
        .to_owned();
    sync_account(
        &w,
        "ibkr",
        "U***2222",
        "2026-03-15",
        50_000.0,
        10_000.0,
        json!([{"symbol": "AAPL", "quantity": 200, "avgCost": 190.0, "marketPrice": 200.0}]),
    );

    // Re-sync Account A on the same day with an extra position.
    let a2 = sync_account(
        &w,
        "ibkr",
        "U***1111",
        "2026-03-15",
        105_000.0,
        15_000.0,
        json!([
            {"symbol": "NVDA", "quantity": 100, "avgCost": 120.0, "marketPrice": 150.0},
            {"symbol": "GOOG", "quantity": 50, "avgCost": 170.0, "marketPrice": 180.0}
        ]),
    );
    assert_eq!(a2["summary"]["netLiquidationDelta"], 5000.0);
    assert_eq!(a2["diff"]["addedCount"], 1);
    assert_eq!(a2["diff"]["unchangedCount"], 1);
    let a2_batch = a2["batchId"].as_str().unwrap().to_owned();
    w.with(|c| {
        let snap = read_snapshot(c, "ibkr:U***1111", "2026-03-15")?.expect("updated snapshot");
        assert_eq!(snap.net_liquidation, Some(105_000.0));
        assert_eq!(snap.batch_id, a2_batch);
        let rows: i64 = c.query_row(
            "SELECT COUNT(*) FROM _portfolio_snapshots WHERE account_key='ibkr:U***1111' AND as_of='2026-03-15'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(rows, 1);
        Ok(())
    })
    .unwrap();

    // Syncing another broker later must not block Account A's LIFO undo.
    sync_account(
        &w,
        "futu",
        "HK-88",
        "2026-03-16",
        300_000.0,
        100_000.0,
        json!([{"symbol": "0700.HK", "market": "HK", "quantity": 500, "avgCost": 360.0, "marketPrice": 400.0}]),
    );

    let undone = undo_batch(&w, &a2_batch).unwrap();
    assert_eq!(undone["restoredSnapshot"], true);
    assert_eq!(undone["restoredHoldings"], 1);

    let a_snaps = query_snapshots(
        &w,
        QuerySnapshotsArgs {
            broker: Some(Broker::Ibkr),
            account_id: Some("U***1111".into()),
            limit: 10,
        },
        Caller::Agent,
    )
    .unwrap();
    assert_eq!(a_snaps["rows"][0]["net_liquidation"], 100_000.0);
    assert_eq!(
        query_all_holdings(&w, Some(Broker::Ibkr), Some("U***2222"))["rows"][0]["symbol"],
        "AAPL"
    );
    assert_eq!(undo_batch(&w, &a1_batch).unwrap()["restoredHoldings"], 0);
}

#[test]
fn short_positions_negative_margin_cash_and_full_liquidation() {
    let w = Warehouse::temporary();
    let synced = sync_batch(
        &w,
        json!({
            "broker": "ibkr",
            "accountId": "U***7777",
            "accountType": "margin",
            "baseCurrency": "USD",
            "asOf": "2026-03-20T14:30:00Z",
            "netLiquidation": 84_507.05,
            "totalCash": -5492.95,
            "notes": "x".repeat(600),
            "positions": [
                {"symbol": "tsla", "assetClass": "equity", "market": "US", "quantity": -100, "avgCost": 250.0, "marketPrice": 225.0},
                {
                    "symbol": "NVDA 20260619 120 P",
                    "underlying": "nvda",
                    "assetClass": "option",
                    "market": "US",
                    "quantity": -2,
                    "costBasis": -1200.0,
                    "marketValue": -800.0,
                    "expiry": "2026-06-19",
                    "strike": 120.0,
                    "putCall": "P"
                }
            ]
        }),
        "codex",
    )
    .unwrap();

    assert_eq!(synced["broker"], "ibkr");
    assert_eq!(synced["accountType"], "margin");
    assert_eq!(synced["summary"]["totalCash"], -5492.95);

    let holdings = query_all_holdings(&w, Some(Broker::Ibkr), Some("U***7777"));
    let tsla = holdings["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["symbol"] == "TSLA")
        .unwrap();
    // Short 100 @ 250 -> now 225 => cost_basis=-25000, market_value=-22500, pnl=+2500 (+10%)
    assert_eq!(tsla["cost_basis"], -25_000.0);
    assert_eq!(tsla["market_value"], -22_500.0);
    assert_eq!(tsla["unrealized_pnl"], 2500.0);
    assert_eq!(tsla["unrealized_pnl_pct"], 10.0);

    // Full liquidation (positions: []) removes all open positions and can be undone cleanly.
    let liquidated = sync_account(
        &w,
        "ibkr",
        "U***7777",
        "2026-03-21",
        90_000.0,
        90_000.0,
        json!([]),
    );
    assert_eq!(liquidated["summary"]["positionsCount"], 0);
    assert_eq!(liquidated["diff"]["removedCount"], 2);
    let liq_batch = liquidated["batchId"].as_str().unwrap();
    assert_eq!(undo_batch(&w, liq_batch).unwrap()["restoredHoldings"], 2);
}

#[tokio::test]
async fn sources_tools_enforce_agent_byte_budget_and_serve_full_dashboard_and_snapshots() {
    let s = Sources::default();
    let positions: Vec<Value> = (0..250)
        .map(|i| {
            json!({
                "symbol": format!("SYM{i:03}"),
                "name": format!("Example Holdings Corporation #{i:03}"),
                "assetClass": "equity",
                "quantity": (i + 1) as f64 * 10.0,
                "avgCost": 50.0,
                "marketPrice": 55.0 + (i % 10) as f64
            })
        })
        .collect();

    let receipt = sync_batch(
        &s.warehouse,
        json!({
            "broker": "ibkr",
            "accountId": "U***BIG",
            "asOf": "2026-03-25",
            "totalCash": 100_000,
            "positions": positions
        }),
        "codex",
    )
    .unwrap();
    assert_eq!(receipt["summary"]["positionsCount"], 250);
    assert!(receipt.to_string().len() < 32 * 1024);

    // Agent caller gets byte-budget truncated rows; Dashboard gets all 250 rows intact.
    let agent_out = s
        .run(
            Caller::Agent,
            "portfolio_holdings",
            json!({"connection": "portfolio", "limit": 500}),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(agent_out["truncated"], true);
    assert!(agent_out.to_string().len() < 60 * 1024);
    assert!(!agent_out["rows"].as_array().unwrap().is_empty());

    let dash_out = s
        .run(
            Caller::Dashboard,
            "portfolio_holdings",
            json!({"connection": "portfolio", "limit": 500}),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(dash_out["truncated"], false);
    assert_eq!(dash_out["rows"].as_array().unwrap().len(), 250);

    let snapshots = s
        .run(
            Caller::Agent,
            "portfolio_snapshots",
            json!({"connection": "portfolio"}),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(snapshots["rows"].as_array().unwrap().len(), 1);
}

#[test]
fn sync_preserves_high_precision_fractional_quantities_and_diffs() {
    let w = Warehouse::temporary();

    let first = sync_batch(
        &w,
        json!({
            "broker": "robinhood",
            "accountId": "crypto-1",
            "asOf": "2026-03-10",
            "positions": [
                {
                    "symbol": "BTC",
                    "name": "Bitcoin",
                    "assetClass": "crypto",
                    "market": "GLOBAL",
                    "quantity": 0.00001,
                    "avgCost": 95000.0,
                    "marketPrice": 100000.0
                }
            ]
        }),
        "codex",
    )
    .unwrap();

    assert_eq!(first["diff"]["added"][0]["quantity"], 0.00001);
    assert_eq!(first["topHoldings"][0]["quantity"], 0.00001);
    assert_eq!(first["topHoldings"][0]["marketValue"], 1.0);

    let stored_first = query_all_holdings(&w, Some(Broker::Robinhood), None);
    assert_eq!(stored_first["rows"][0]["quantity"], 0.00001);
    assert_eq!(stored_first["rows"][0]["market_value"], 1.0);

    let second = sync_batch(
        &w,
        json!({
            "broker": "robinhood",
            "accountId": "crypto-1",
            "asOf": "2026-03-11",
            "positions": [
                {
                    "symbol": "BTC",
                    "name": "Bitcoin",
                    "assetClass": "crypto",
                    "market": "GLOBAL",
                    "quantity": 0.000025,
                    "avgCost": 96000.0,
                    "marketPrice": 100000.0
                }
            ]
        }),
        "codex",
    )
    .unwrap();

    assert_eq!(second["diff"]["changedCount"], 1);
    assert_eq!(second["diff"]["unchangedCount"], 0);
    assert_eq!(second["diff"]["changed"][0]["previousQuantity"], 0.00001);
    assert_eq!(second["diff"]["changed"][0]["quantity"], 0.000025);
    let delta = second["diff"]["changed"][0]["quantityDelta"]
        .as_f64()
        .unwrap();
    assert!((delta - 0.000015).abs() < 1e-12);
    assert_eq!(second["topHoldings"][0]["quantity"], 0.000025);
    assert_eq!(second["topHoldings"][0]["marketValue"], 2.5);

    let third = sync_batch(
        &w,
        json!({
            "broker": "robinhood",
            "accountId": "crypto-1",
            "asOf": "2026-03-12",
            "positions": [
                {
                    "symbol": "BTC",
                    "name": "Bitcoin",
                    "assetClass": "crypto",
                    "market": "GLOBAL",
                    "quantity": 0.000025,
                    "avgCost": 96000.0,
                    "marketPrice": 100000.0
                }
            ]
        }),
        "codex",
    )
    .unwrap();

    assert_eq!(third["diff"]["changedCount"], 0);
    assert_eq!(third["diff"]["unchangedCount"], 1);

    // Low-priced crypto unit prices (< 0.0001) must also preserve full precision.
    let micro = sync_batch(
        &w,
        json!({
            "broker": "robinhood",
            "accountId": "crypto-micro",
            "asOf": "2026-03-12",
            "positions": [
                {
                    "symbol": "PEPE",
                    "name": "Pepe",
                    "assetClass": "crypto",
                    "market": "GLOBAL",
                    "quantity": 1_000_000.0,
                    "avgCost": 0.000008,
                    "marketPrice": 0.00001
                }
            ]
        }),
        "codex",
    )
    .unwrap();
    assert_eq!(micro["topHoldings"][0]["avgCost"], 0.000008);
    assert_eq!(micro["topHoldings"][0]["marketPrice"], 0.00001);
    assert_eq!(micro["topHoldings"][0]["marketValue"], 10.0);

    let stored_micro = query_all_holdings(&w, Some(Broker::Robinhood), Some("crypto-micro"));
    assert_eq!(stored_micro["rows"][0]["avg_cost"], 0.000008);
    assert_eq!(stored_micro["rows"][0]["market_price"], 0.00001);
    assert_eq!(stored_micro["rows"][0]["cost_basis"], 8.0);
    assert_eq!(stored_micro["rows"][0]["market_value"], 10.0);
}

#[test]
fn rejects_stale_as_of_and_missing_positions_without_mutating_state() {
    let w = Warehouse::temporary();

    let latest = sync_account(
        &w,
        "ibkr",
        "U***5555",
        "2026-03-30",
        120_000.0,
        20_000.0,
        json!([{"symbol": "NVDA", "quantity": 100, "avgCost": 120.0, "marketPrice": 150.0}]),
    );
    let latest_batch = latest["batchId"].as_str().unwrap().to_owned();

    // Syncing an older asOf must fail atomically and leave 2026-03-30 holdings/cash intact.
    let stale_err = sync_batch(
        &w,
        json!({
            "broker": "ibkr",
            "accountId": "U***5555",
            "asOf": "2026-03-29",
            "netLiquidation": 110_000.0,
            "totalCash": 10_000.0,
            "positions": [
                {"symbol": "AAPL", "quantity": 50, "avgCost": 190.0, "marketPrice": 200.0}
            ]
        }),
        "codex",
    )
    .unwrap_err();
    let err_json: Value = serde_json::from_str(&stale_err).unwrap();
    assert_eq!(err_json["key"], "error.portfolioStaleSnapshot");
    assert_eq!(err_json["params"]["asOf"], "2026-03-29");
    assert_eq!(err_json["params"]["latest"], "2026-03-30");

    // Omitting `positions` on an account with holdings must also fail without clearing holdings.
    assert!(sync_batch(
        &w,
        json!({
            "broker": "ibkr",
            "accountId": "U***5555",
            "asOf": "2026-03-31",
            "netLiquidation": 125_000.0,
            "totalCash": 25_000.0
        }),
        "codex",
    )
    .is_err());

    // Account holdings, cash, and snapshots remain untouched at 2026-03-30.
    let holdings = query_all_holdings(&w, Some(Broker::Ibkr), Some("U***5555"));
    assert_eq!(holdings["asOf"], "2026-03-30");
    assert_eq!(holdings["rows"].as_array().unwrap().len(), 1);
    assert_eq!(holdings["rows"][0]["symbol"], "NVDA");
    assert_eq!(holdings["cashBalances"][0]["amount"], 20_000.0);

    let snapshots = query_snapshots(
        &w,
        QuerySnapshotsArgs {
            broker: Some(Broker::Ibkr),
            account_id: Some("U***5555".into()),
            limit: 10,
        },
        Caller::Agent,
    )
    .unwrap();
    assert_eq!(snapshots["rows"].as_array().unwrap().len(), 1);
    assert_eq!(snapshots["rows"][0]["as_of"], "2026-03-30");

    // After undoing 2026-03-30, syncing 2026-03-29 succeeds cleanly.
    assert_eq!(undo_batch(&w, &latest_batch).unwrap()["undone"], true);
    let backfilled = sync_account(
        &w,
        "ibkr",
        "U***5555",
        "2026-03-29",
        110_000.0,
        10_000.0,
        json!([{"symbol": "AAPL", "quantity": 50, "avgCost": 190.0, "marketPrice": 200.0}]),
    );
    assert_eq!(backfilled["asOf"], "2026-03-29");
}

#[test]
fn distinguishes_dual_listed_positions_by_market_and_currency() {
    let w = Warehouse::temporary();

    // One IBKR account holding both SAP US ADR (USD) and SAP German ordinary shares (EUR).
    let first = sync_batch(
        &w,
        json!({
            "broker": "ibkr",
            "accountId": "U***7777",
            "baseCurrency": "USD",
            "asOf": "2026-03-28",
            "netLiquidation": 50_000.0,
            "totalCash": 5_000.0,
            "positions": [
                {
                    "symbol": "SAP",
                    "assetClass": "equity",
                    "market": "US",
                    "currency": "USD",
                    "quantity": 100.0,
                    "avgCost": 250.0,
                    "marketPrice": 260.0
                },
                {
                    "symbol": "SAP",
                    "assetClass": "equity",
                    "market": "GLOBAL",
                    "currency": "EUR",
                    "quantity": 80.0,
                    "avgCost": 220.0,
                    "marketPrice": 230.0
                }
            ]
        }),
        "codex",
    )
    .unwrap();
    assert_eq!(first["summary"]["positionsCount"], 2);

    // Changing only the EUR ordinary shares must diff independently without conflating the US ADR.
    let second = sync_batch(
        &w,
        json!({
            "broker": "ibkr",
            "accountId": "U***7777",
            "baseCurrency": "USD",
            "asOf": "2026-03-29",
            "netLiquidation": 55_000.0,
            "totalCash": 5_000.0,
            "positions": [
                {
                    "symbol": "SAP",
                    "assetClass": "equity",
                    "market": "US",
                    "currency": "USD",
                    "quantity": 100.0,
                    "avgCost": 250.0,
                    "marketPrice": 265.0
                },
                {
                    "symbol": "SAP",
                    "assetClass": "equity",
                    "market": "GLOBAL",
                    "currency": "EUR",
                    "quantity": 95.0,
                    "avgCost": 222.0,
                    "marketPrice": 235.0
                }
            ]
        }),
        "codex",
    )
    .unwrap();
    assert_eq!(second["diff"]["changedCount"], 1);
    assert_eq!(second["diff"]["unchangedCount"], 1);
    assert_eq!(second["diff"]["changed"][0]["quantityDelta"], 15.0);

    // Duplicate entries for the exact same listing (same symbol, class, market, currency) still fail.
    let dup_err = sync_batch(
        &w,
        json!({
            "broker": "ibkr",
            "accountId": "U***7777",
            "baseCurrency": "USD",
            "asOf": "2026-03-30",
            "positions": [
                {"symbol": "SAP", "assetClass": "equity", "market": "US", "currency": "USD", "quantity": 10.0},
                {"symbol": "SAP", "assetClass": "equity", "market": "US", "currency": "USD", "quantity": 20.0}
            ]
        }),
        "codex",
    )
    .unwrap_err();
    let dup_json: Value = serde_json::from_str(&dup_err).unwrap();
    assert_eq!(dup_json["key"], "error.portfolioDuplicatePosition");
}

#[tokio::test]
async fn portfolio_risk_and_rebalance_check_enforce_profile_constraints() {
    let db = crate::store::open(std::path::Path::new(":memory:")).unwrap();
    let wh = Warehouse::temporary();
    let dir = wh.test_directory().to_owned();

    // Save enabled Profile with STRICT constraints.
    let profile: crate::methods::Method = serde_json::from_value(json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "revision": 0,
        "kind": "profile",
        "title": "投资画像",
        "body": "控制单股集中度与换手",
        "group": "",
        "tags": [],
        "scope": "",
        "quote": "",
        "enabled": true,
        "constraints": {
            "mode": "strict",
            "maxPositionWeightPct": 40.0,
            "maxOneWayTurnoverPct": 25.0
        },
        "updatedAt": ""
    }))
    .unwrap();
    db.change_method(profile, false).unwrap();

    // Sync current portfolio: AAPL 60%, NVDA 40%.
    sync_batch(
        &wh,
        json!({
            "broker": "ibkr",
            "accountId": "U1",
            "baseCurrency": "USD",
            "asOf": "2026-06-01",
            "netLiquidation": 100_000.0,
            "positions": [
                {"symbol": "AAPL", "assetClass": "equity", "market": "US", "quantity": 300.0, "marketPrice": 200.0, "marketValue": 60_000.0},
                {"symbol": "NVDA", "assetClass": "equity", "market": "US", "quantity": 400.0, "marketPrice": 100.0, "marketValue": 40_000.0}
            ]
        }),
        "codex",
    )
    .unwrap();

    // Seed 140 days of synthetic stock_daily closes for AAPL and NVDA.
    let start = NaiveDate::from_ymd_opt(2025, 11, 1).unwrap();
    wh.with(|conn| {
        let mut stmt = conn.prepare(
            "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source) VALUES(?1,?2,?3,'2026-06-01T21:00:00Z','yahoo')",
        )?;
        let (mut pa, mut pn) = (180.0_f64, 90.0_f64);
        for i in 0..145u64 {
            let d = (start + chrono::Days::new(i)).to_string();
            pa *= (0.0005 + 0.012 * ((i as f64) * 0.2).sin()).exp();
            pn *= (0.0008 + 0.025 * ((i as f64) * 0.25 + 1.0).sin()).exp();
            stmt.execute(params!["AAPL", d, pa])?;
            stmt.execute(params!["NVDA", d, pn])?;
        }
        // Keep Yahoo authorized while placing its host in cooldown so the test uses cached bars without HTTP.
        let far_future_ms = (Utc::now() + chrono::TimeDelta::hours(24)).timestamp_millis();
        conn.execute(
            "INSERT OR REPLACE INTO _limits(host,next_ms,retry_ms,failures,day,requests)
             VALUES('query1.finance.yahoo.com',?1,?1,3,'2026-10-01',100)",
            params![far_future_ms],
        )?;
        Ok(())
    })
    .unwrap();

    let summary = journal_holdings_summary(&wh).unwrap();
    assert_eq!(summary.len(), 2);
    assert_eq!(summary[0].symbol, "AAPL");
    assert_eq!(summary[0].weight_pct, Some(60.0));

    let cfg: crate::sources::Config =
        serde_json::from_value(json!({"disabled": ["stooq"], "feeds": []})).unwrap();
    let sources = crate::sources::Sources::with_warehouse(true, cfg, wh, &dir)
        .unwrap()
        .with_store(db);

    let risk = sources
        .run(
            Caller::Dashboard,
            "portfolio_risk",
            json!({"connection": "portfolio"}),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(risk["status"], "available");
    assert!(risk["annualizedVolatilityPct"].as_f64().unwrap() > 0.0);
    assert_eq!(risk["rows"].as_array().unwrap().len(), 2);

    // Violates strict constraints: NVDA target 55% > 40%, turnover 30% > 25%.
    let bad_plan = sources
        .run(
            Caller::Agent,
            "portfolio_rebalance_check",
            json!({
                "connection": "portfolio",
                "cashTargetWeightPct": 15.0,
                "targetAllocations": [
                    {"symbol": "AAPL", "targetWeightPct": 30.0, "rationale": "trim"},
                    {"symbol": "NVDA", "targetWeightPct": 55.0, "rationale": "add"}
                ]
            }),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(bad_plan["mode"], "strict");
    assert_eq!(bad_plan["passed"], false);
    assert!(bad_plan["violations"].as_array().unwrap().len() >= 2);
    assert!(bad_plan["proposedVolatilityPct"].as_f64().is_some());

    // Caller overrides (`mode: none` or looser strict limits) must never waive saved strict limits.
    let waived_attempt = sources
        .run(
            Caller::Agent,
            "portfolio_rebalance_check",
            json!({
                "connection": "portfolio",
                "cashTargetWeightPct": 15.0,
                "constraints": {"mode": "none"},
                "targetAllocations": [
                    {"symbol": "AAPL", "targetWeightPct": 30.0, "rationale": "trim"},
                    {"symbol": "NVDA", "targetWeightPct": 55.0, "rationale": "add"}
                ]
            }),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(waived_attempt["mode"], "strict");
    assert_eq!(waived_attempt["passed"], false);
    assert!(waived_attempt["violations"].as_array().unwrap().len() >= 2);
    assert_eq!(
        waived_attempt["savedStrictConstraints"]["maxPositionWeightPct"],
        40.0
    );

    let loosened_attempt = sources
        .run(
            Caller::Agent,
            "portfolio_rebalance_check",
            json!({
                "connection": "portfolio",
                "cashTargetWeightPct": 15.0,
                "constraints": {"mode": "strict", "maxPositionWeightPct": 90.0},
                "targetAllocations": [
                    {"symbol": "AAPL", "targetWeightPct": 30.0, "rationale": "trim"},
                    {"symbol": "NVDA", "targetWeightPct": 55.0, "rationale": "add"}
                ]
            }),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(loosened_attempt["mode"], "strict");
    assert_eq!(loosened_attempt["passed"], false);
    assert!(loosened_attempt["violations"].as_array().unwrap().len() >= 2);

    // Compliant plan: AAPL 40%, NVDA 40%, Cash 20% (turnover 20% <= 25%, max 40% <= 40%).
    let ok_plan = sources
        .run(
            Caller::Agent,
            "portfolio_rebalance_check",
            json!({
                "connection": "portfolio",
                "cashTargetWeightPct": 20.0,
                "targetAllocations": [
                    {"symbol": "AAPL", "targetWeightPct": 40.0, "rationale": "rebalance"},
                    {"symbol": "NVDA", "targetWeightPct": 40.0, "rationale": "hold"}
                ]
            }),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(ok_plan["passed"], true);
    assert!(ok_plan["violations"].as_array().unwrap().is_empty());

    // Alias symbol inputs (`NVDA.US`) must match canonical `NVDA` history in `portfolio_risk`.
    let alias_risk = sources
        .run(
            Caller::Agent,
            "portfolio_risk",
            json!({
                "connection": "portfolio",
                "positions": [
                    {"symbol": "AAPL.US", "weightPct": 60.0},
                    {"symbol": "NVDA.US", "weightPct": 40.0}
                ]
            }),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(alias_risk["status"], "available");
    assert_eq!(alias_risk["coveragePct"], 100.0);

    // Full liquidation to 100% cash preserves before/after volatility comparison.
    let cash_plan = sources
        .run(
            Caller::Agent,
            "portfolio_rebalance_check",
            json!({
                "connection": "portfolio",
                "cashTargetWeightPct": 100.0,
                "targetAllocations": []
            }),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(cash_plan["proposedVolatilityPct"], 0.0);
    assert!(cash_plan["currentVolatilityPct"].as_f64().unwrap() > 0.0);
    assert!(cash_plan["volatilityDeltaPp"].as_f64().unwrap() < 0.0);

    // Add a second account in HKD so aggregate weights across accounts cannot be computed.
    sync_batch(
        &sources.warehouse,
        json!({
            "broker": "futu",
            "accountId": "HK1",
            "baseCurrency": "HKD",
            "asOf": "2026-06-01",
            "netLiquidation": 500_000.0,
            "positions": [
                {"symbol": "0700.HK", "assetClass": "equity", "market": "HK", "currency": "HKD", "quantity": 1000.0, "marketPrice": 400.0, "marketValue": 400_000.0}
            ]
        }),
        "codex",
    )
    .unwrap();

    let multi_cur_risk = sources
        .run(
            Caller::Agent,
            "portfolio_risk",
            json!({"connection": "portfolio"}),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(multi_cur_risk["status"], "insufficient_data");
    assert!(multi_cur_risk["annualizedVolatilityPct"].is_null());
    assert_eq!(multi_cur_risk["coveragePct"], 0.0);
    assert!(!multi_cur_risk["issues"].as_array().unwrap().is_empty());

    let multi_cur_rebal = sources
        .run(
            Caller::Agent,
            "portfolio_rebalance_check",
            json!({
                "connection": "portfolio",
                "cashTargetWeightPct": 20.0,
                "targetAllocations": [
                    {"symbol": "AAPL", "targetWeightPct": 40.0},
                    {"symbol": "NVDA", "targetWeightPct": 40.0}
                ]
            }),
            "",
            0,
        )
        .await
        .unwrap_err();
    let err_json: Value = serde_json::from_str(&multi_cur_rebal).unwrap();
    assert_eq!(err_json["key"], "error.portfolioWeightsUnavailable");

    // An options-only account must report insufficient_data rather than 0% cash volatility.
    sync_batch(
        &sources.warehouse,
        json!({
            "broker": "robinhood",
            "accountId": "OPT1",
            "baseCurrency": "USD",
            "asOf": "2026-06-01",
            "netLiquidation": 25_000.0,
            "positions": [{
                "symbol": "NVDA260918C00150000",
                "underlying": "NVDA",
                "assetClass": "option",
                "market": "US",
                "currency": "USD",
                "quantity": 5.0,
                "marketPrice": 12.0,
                "marketValue": 6_000.0,
                "expiry": "2026-09-18",
                "strike": 150.0,
                "putCall": "C"
            }]
        }),
        "codex",
    )
    .unwrap();

    let opt_risk = sources
        .run(
            Caller::Agent,
            "portfolio_risk",
            json!({"connection": "portfolio", "broker": "robinhood", "accountId": "OPT1"}),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(opt_risk["status"], "insufficient_data");
    assert!(opt_risk["annualizedVolatilityPct"].is_null());
    assert_eq!(opt_risk["coveragePct"], 0.0);
    assert!(!opt_risk["issues"].as_array().unwrap().is_empty());

    let opt_rebal = sources
        .run(
            Caller::Agent,
            "portfolio_rebalance_check",
            json!({
                "connection": "portfolio",
                "broker": "robinhood",
                "accountId": "OPT1",
                "cashTargetWeightPct": 100.0,
                "targetAllocations": []
            }),
            "",
            0,
        )
        .await
        .unwrap_err();
    let opt_err: Value = serde_json::from_str(&opt_rebal).unwrap();
    assert_eq!(opt_err["key"], "error.portfolioUnsupportedOptionPositions");
}

#[tokio::test]
async fn portfolio_plan_enforces_fingerprint_coverage_strict_policy_and_three_way_diff() {
    let store = crate::store::open(std::path::Path::new(":memory:")).unwrap();
    let wh = Warehouse::temporary();
    let dir = wh.test_directory().to_owned();

    sync_batch(
        &wh,
        json!({
            "broker": "ibkr",
            "accountId": "U99",
            "baseCurrency": "USD",
            "asOf": "2026-06-10",
            "netLiquidation": 100_000.0,
            "totalCash": 40_000.0,
            "positions": [
                {"symbol": "AAPL", "assetClass": "equity", "market": "US", "currency": "USD", "quantity": 200.0, "marketPrice": 200.0, "marketValue": 40_000.0},
                {"symbol": "NVDA", "assetClass": "equity", "market": "US", "currency": "USD", "quantity": 200.0, "marketPrice": 100.0, "marketValue": 20_000.0}
            ]
        }),
        "codex",
    )
    .unwrap();

    // Save strict profile enforcing min cash >= 15% and max single position <= 50%.
    store
        .change_method(
            crate::methods::Method {
                id: uuid::Uuid::new_v4().to_string(),
                revision: 0,
                kind: crate::methods::Kind::Profile,
                title: "核心组合".into(),
                body: "稳健核心".into(),
                group: String::new(),
                tags: vec![],
                scope: String::new(),
                quote: String::new(),
                enabled: true,
                constraints: Some(crate::methods::PortfolioConstraints {
                    mode: ConstraintMode::Strict,
                    min_cash_weight_pct: Some(15.0),
                    max_position_weight_pct: Some(50.0),
                    ..Default::default()
                }),
                clauses: vec![],
                updated_at: String::new(),
            },
            false,
        )
        .unwrap();

    let sources = Sources::with_warehouse(true, crate::sources::Config::default(), wh, &dir)
        .unwrap()
        .with_store(store.clone());

    let holdings_out = sources
        .run(
            Caller::Agent,
            "portfolio_holdings",
            json!({"connection": "portfolio", "broker": "ibkr", "accountId": "U99"}),
            "",
            0,
        )
        .await
        .unwrap();
    let fp = holdings_out["contextFingerprint"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(fp.len(), 32);

    // 1. Stale fingerprint rejected
    let stale_err = build_portfolio_plan_proposal(
        &sources,
        0,
        json!({
            "title": "Rebalance",
            "broker": "ibkr",
            "accountId": "U99",
            "contextFingerprint": "deadbeefdeadbeef",
            "cashTargetWeightPct": 20.0,
            "targetAllocations": [
                {"symbol": "AAPL", "targetWeightPct": 40.0, "rationale": "hold"},
                {"symbol": "NVDA", "targetWeightPct": 40.0, "rationale": "add"}
            ],
            "rationale": "Add NVDA"
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(stale_err, "error.portfolioContextStale");

    // 2. Omitting held symbol (NVDA) rejected (exits must be explicit 0%)
    let miss_err = build_portfolio_plan_proposal(
        &sources,
        0,
        json!({
            "title": "Rebalance",
            "broker": "ibkr",
            "accountId": "U99",
            "contextFingerprint": fp,
            "cashTargetWeightPct": 60.0,
            "targetAllocations": [
                {"symbol": "AAPL", "targetWeightPct": 40.0, "rationale": "hold"}
            ],
            "rationale": "Forgot NVDA"
        }),
    )
    .await
    .unwrap_err();
    assert!(miss_err.contains("error.portfolioPlanMissingHoldings"));

    // 3. Strict cash violation (< 15%) rejected
    let strict_err = build_portfolio_plan_proposal(
        &sources,
        0,
        json!({
            "title": "Too aggressive",
            "broker": "ibkr",
            "accountId": "U99",
            "contextFingerprint": fp,
            "cashTargetWeightPct": 10.0,
            "targetAllocations": [
                {"symbol": "AAPL", "targetWeightPct": 45.0, "rationale": "add"},
                {"symbol": "NVDA", "targetWeightPct": 45.0, "rationale": "add"}
            ],
            "rationale": "Low cash"
        }),
    )
    .await
    .unwrap_err();
    assert!(strict_err.contains("error.portfolioStrictPolicyViolation"));

    // 4. Valid plan v1 saves cleanly & v2 shows 3-way diff (previous target vs current actual vs new target)
    let prop1 = build_portfolio_plan_proposal(
        &sources,
        0,
        json!({
            "title": "Q2 Target",
            "broker": "ibkr",
            "accountId": "U99",
            "contextFingerprint": fp,
            "cashTargetWeightPct": 30.0,
            "targetAllocations": [
                {"symbol": "AAPL", "targetWeightPct": 40.0, "rationale": "core"},
                {"symbol": "NVDA", "targetWeightPct": 30.0, "rationale": "add"}
            ],
            "rationale": "Increase NVDA from 20% to 30%"
        }),
    )
    .await
    .unwrap();
    let plan1 = save_portfolio_plan(&sources, &store, prop1).await.unwrap();
    assert_eq!(plan1.revision, 1);

    // Revision 2 trims NVDA target from 30% back to 20% (same as current actual 20% -> target_delta=-10, allocation_gap=0!)
    let prop2 = build_portfolio_plan_proposal(
        &sources,
        0,
        json!({
            "title": "Q2 Revised",
            "broker": "ibkr",
            "accountId": "U99",
            "contextFingerprint": fp,
            "cashTargetWeightPct": 40.0,
            "targetAllocations": [
                {"symbol": "AAPL", "targetWeightPct": 40.0, "rationale": "core"},
                {"symbol": "NVDA", "targetWeightPct": 20.0, "rationale": "hold at actual"}
            ],
            "rationale": "Lower NVDA target back to live 20%"
        }),
    )
    .await
    .unwrap();
    let nvda_row = prop2.rows.iter().find(|r| r.symbol == "NVDA").unwrap();
    assert_eq!(nvda_row.previous_target_weight_pct, Some(30.0));
    assert_eq!(nvda_row.current_weight_pct, 20.0);
    assert_eq!(nvda_row.target_weight_pct, 20.0);
    assert_eq!(nvda_row.target_delta_pp, Some(-10.0));
    assert_eq!(nvda_row.allocation_gap_pp, 0.0);
    let plan2 = save_portfolio_plan(&sources, &store, prop2.clone())
        .await
        .unwrap();
    assert_eq!(plan2.revision, 2);
    assert_eq!(plan2.id, plan1.id);

    // Tampered persistence payloads (valid fingerprint, spoofed policy_mode/policy_passed)
    // must be revalidated from trusted host state and rejected.
    let mut tampered_strict = prop2.clone();
    tampered_strict.cash_target_weight_pct = 5.0;
    tampered_strict.allocations[0].target_weight_pct = 55.0;
    tampered_strict.allocations[1].target_weight_pct = 40.0;
    tampered_strict.policy_mode = ConstraintMode::None;
    tampered_strict.policy_passed = true;
    tampered_strict.policy_violations.clear();
    let tampered_err = save_portfolio_plan(&sources, &store, tampered_strict)
        .await
        .unwrap_err();
    assert!(tampered_err.contains("error.portfolioStrictPolicyViolation"));
    assert!(tampered_err.contains("error.policyViolation.minCash"));

    let mut tampered_sum = prop2.clone();
    tampered_sum.cash_target_weight_pct = 15.0;
    let sum_err = save_portfolio_plan(&sources, &store, tampered_sum)
        .await
        .unwrap_err();
    assert!(sum_err.contains("error.portfolioConstraintSumNot100"));

    let mut tampered_missing = prop2;
    tampered_missing.allocations.retain(|a| a.symbol != "NVDA");
    tampered_missing.cash_target_weight_pct = 60.0;
    let missing_err = save_portfolio_plan(&sources, &store, tampered_missing)
        .await
        .unwrap_err();
    assert!(missing_err.contains("error.portfolioPlanMissingHoldings"));

    // Dashboard tool portfolio_plan_diff returns the live 3-way diff (both explicit scope and default scope fallback)
    let diff_out = sources
        .run(
            Caller::Dashboard,
            "portfolio_plan_diff",
            json!({"connection": "portfolio", "broker": "ibkr", "accountId": "U99"}),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(diff_out["hasPlan"], true);
    assert_eq!(diff_out["planRevision"], 2);
    let default_diff = sources
        .run(
            Caller::Dashboard,
            "portfolio_plan_diff",
            json!({"connection": "portfolio"}),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(default_diff["hasPlan"], true);
    assert_eq!(default_diff["accountScope"], "ibkr:U99");
    assert_eq!(default_diff["rows"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn group_caps_classify_unheld_symbols_and_fail_closed_when_unclassifiable() {
    let wh = Warehouse::temporary();
    let dir = wh.test_directory().to_owned();
    let store = crate::store::open(std::path::Path::new(":memory:")).unwrap();

    sync_batch(
        &wh,
        json!({
            "broker": "ibkr",
            "accountId": "U77",
            "asOf": "2026-04-06",
            "baseCurrency": "USD",
            "netLiquidation": 100000.0,
            "totalCash": 50000.0,
            "positions": [
                {"symbol": "NVDA", "market": "US", "assetClass": "equity", "currency": "USD", "quantity": 500.0, "marketValue": 50000.0}
            ]
        }),
        "codex",
    )
    .unwrap();

    // Add strict HK market cap <= 30%.
    store
        .change_method(
            crate::methods::Method {
                id: uuid::Uuid::new_v4().to_string(),
                revision: 0,
                kind: crate::methods::Kind::Profile,
                title: "市场风控".into(),
                body: "严格限制港股敞口".into(),
                group: String::new(),
                tags: vec![],
                scope: String::new(),
                quote: String::new(),
                enabled: true,
                constraints: None,
                clauses: vec![crate::methods::PolicyClause {
                    id: "hk-cap".into(),
                    label: "HK market cap".into(),
                    enforcement: ConstraintMode::Strict,
                    scope: crate::methods::PolicyScope::Group,
                    metric: crate::methods::PolicyMetric::GroupWeightPct,
                    op: crate::methods::PolicyOp::Lte,
                    threshold: Some(30.0),
                    threshold_max: None,
                    filter_key: Some(crate::methods::GroupFilterKey::Market),
                    filter_value: Some("HK".into()),
                    required_claim_kind: None,
                }],
                updated_at: String::new(),
            },
            false,
        )
        .unwrap();

    let sources = Sources::with_warehouse(false, crate::sources::Config::default(), wh, &dir)
        .unwrap()
        .with_store(store.clone());
    let fp = portfolio_context_fingerprint(
        &sources.warehouse,
        Some(&store),
        Some(Broker::Ibkr),
        Some("U77"),
    )
    .unwrap();

    // Newly introduced unheld 0700.HK at 35% must be inferred as market=HK and rejected by the strict 30% cap.
    let hk_err = build_portfolio_plan_proposal(
        &sources,
        0,
        json!({
            "title": "Add Tencent",
            "broker": "ibkr",
            "accountId": "U77",
            "contextFingerprint": fp,
            "cashTargetWeightPct": 15.0,
            "targetAllocations": [
                {"symbol": "NVDA", "targetWeightPct": 50.0, "rationale": "hold"},
                {"symbol": "0700.HK", "targetWeightPct": 35.0, "rationale": "new hk"}
            ],
            "rationale": "Initiate Tencent above HK cap"
        }),
    )
    .await
    .unwrap_err();
    assert!(hk_err.contains("error.portfolioStrictPolicyViolation"));
    assert!(hk_err.contains("error.policyViolation.groupWeight"));

    // Adding an asset_class cap on a newly proposed unheld symbol (QQQ) must fail closed because
    // asset_class cannot be inferred safely without holding metadata.
    store
        .change_method(
            crate::methods::Method {
                id: uuid::Uuid::new_v4().to_string(),
                revision: 0,
                kind: crate::methods::Kind::Rule,
                title: "ETF 上限".into(),
                body: "严格限制 ETF 仓位".into(),
                group: String::new(),
                tags: vec![],
                scope: String::new(),
                quote: String::new(),
                enabled: true,
                constraints: None,
                clauses: vec![crate::methods::PolicyClause {
                    id: "etf-cap".into(),
                    label: "ETF cap".into(),
                    enforcement: ConstraintMode::Strict,
                    scope: crate::methods::PolicyScope::Group,
                    metric: crate::methods::PolicyMetric::GroupWeightPct,
                    op: crate::methods::PolicyOp::Lte,
                    threshold: Some(20.0),
                    threshold_max: None,
                    filter_key: Some(crate::methods::GroupFilterKey::AssetClass),
                    filter_value: Some("etf".into()),
                    required_claim_kind: None,
                }],
                updated_at: String::new(),
            },
            false,
        )
        .unwrap();
    let fp2 = portfolio_context_fingerprint(
        &sources.warehouse,
        Some(&store),
        Some(Broker::Ibkr),
        Some("U77"),
    )
    .unwrap();
    let missing_meta_err = build_portfolio_plan_proposal(
        &sources,
        0,
        json!({
            "title": "Add QQQ",
            "broker": "ibkr",
            "accountId": "U77",
            "contextFingerprint": fp2,
            "cashTargetWeightPct": 25.0,
            "targetAllocations": [
                {"symbol": "NVDA", "targetWeightPct": 50.0, "rationale": "hold"},
                {"symbol": "QQQ", "targetWeightPct": 25.0, "rationale": "new etf"}
            ],
            "rationale": "Initiate unheld QQQ"
        }),
    )
    .await
    .unwrap_err();
    assert!(missing_meta_err.contains("error.portfolioStrictPolicyViolation"));
    assert!(missing_meta_err.contains("error.policyViolation.groupMetadataMissing"));
    assert!(missing_meta_err.contains("QQQ"));
}

#[test]
fn atomic_plan_insert_rejects_midflight_sync_or_policy_changes() {
    let wh = Warehouse::temporary();
    let store = crate::store::open(std::path::Path::new(":memory:")).unwrap();

    sync_batch(
        &wh,
        json!({
            "broker": "ibkr",
            "accountId": "U88",
            "asOf": "2026-06-01",
            "baseCurrency": "USD",
            "netLiquidation": 100_000.0,
            "totalCash": 50_000.0,
            "positions": [
                {"symbol": "NVDA", "market": "US", "assetClass": "equity", "currency": "USD", "quantity": 500.0, "marketValue": 50_000.0}
            ]
        }),
        "codex",
    )
    .unwrap();

    let fp_before_sync =
        portfolio_context_fingerprint(&wh, Some(&store), Some(Broker::Ibkr), Some("U88")).unwrap();

    // Simulate a concurrent holdings sync completing while async risk loading was in flight.
    sync_batch(
        &wh,
        json!({
            "broker": "ibkr",
            "accountId": "U88",
            "asOf": "2026-06-02",
            "baseCurrency": "USD",
            "netLiquidation": 100_000.0,
            "totalCash": 20_000.0,
            "positions": [
                {"symbol": "NVDA", "market": "US", "assetClass": "equity", "currency": "USD", "quantity": 500.0, "marketValue": 50_000.0},
                {"symbol": "AAPL", "market": "US", "assetClass": "equity", "currency": "USD", "quantity": 150.0, "marketValue": 30_000.0}
            ]
        }),
        "codex",
    )
    .unwrap();

    let sync_err = super::plan::insert_portfolio_plan_if_fresh(
        &wh,
        &store,
        Some(Broker::Ibkr),
        Some("U88"),
        &fp_before_sync,
        "ibkr:U88",
        "Stale Plan",
        "2026-06-01",
        50.0,
        "[]",
        "test",
        "{}",
        "{}",
        "2026-06-02T00:00:00Z",
    )
    .unwrap_err();
    assert_eq!(sync_err, "error.portfolioContextStale");
    assert!(list_portfolio_plans(&wh, Some("ibkr:U88"))
        .unwrap()
        .is_empty());

    // Now take a fresh fingerprint, then tighten an enabled strict policy concurrently.
    let fp_before_policy =
        portfolio_context_fingerprint(&wh, Some(&store), Some(Broker::Ibkr), Some("U88")).unwrap();
    store
        .change_method(
            crate::methods::Method {
                id: uuid::Uuid::new_v4().to_string(),
                revision: 0,
                kind: crate::methods::Kind::Profile,
                title: "Strict Cap".into(),
                body: "Tighten cash floor".into(),
                group: String::new(),
                tags: vec![],
                scope: String::new(),
                quote: String::new(),
                enabled: true,
                constraints: Some(crate::methods::PortfolioConstraints {
                    mode: ConstraintMode::Strict,
                    min_cash_weight_pct: Some(25.0),
                    ..Default::default()
                }),
                clauses: vec![],
                updated_at: String::new(),
            },
            false,
        )
        .unwrap();

    let policy_err = super::plan::insert_portfolio_plan_if_fresh(
        &wh,
        &store,
        Some(Broker::Ibkr),
        Some("U88"),
        &fp_before_policy,
        "ibkr:U88",
        "Stale Policy Plan",
        "2026-06-02",
        20.0,
        "[]",
        "test",
        "{}",
        "{}",
        "2026-06-02T00:00:01Z",
    )
    .unwrap_err();
    assert_eq!(policy_err, "error.portfolioContextStale");
    assert!(list_portfolio_plans(&wh, Some("ibkr:U88"))
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn snapshot_twr_funding_spread_and_split_anomaly_warning_work() {
    let wh = Warehouse::temporary();
    let store = crate::store::open(std::path::Path::new(":memory:")).unwrap();

    // Sync with explicit twrPct and verify persistence in portfolio_snapshots.
    let receipt = sync_batch(
        &wh,
        json!({
            "broker": "ibkr",
            "accountId": "U99",
            "asOf": "2026-06-01",
            "netLiquidation": 100_000.0,
            "totalCash": 20_000.0,
            "twrPct": 14.25,
            "positions": [
                {"symbol": "AAPL", "quantity": 250.0, "marketPrice": 200.0, "marketValue": 50_000.0},
                {"symbol": "NVDA", "quantity": 300.0, "marketPrice": 100.0, "marketValue": 30_000.0}
            ]
        }),
        "codex",
    )
    .unwrap();
    assert_eq!(receipt["summary"]["twrPct"], 14.25);
    let snaps = query_snapshots(
        &wh,
        QuerySnapshotsArgs {
            broker: Some(Broker::Ibkr),
            account_id: Some("U99".into()),
            limit: 10,
        },
        Caller::Agent,
    )
    .unwrap();
    assert_eq!(snaps["rows"][0]["twr_pct"], 14.25);

    // Seed comparable 90D calendar journal entries (AAPL BASE +10%, NVDA BASE +40%) and closes.
    for (sym, px, base) in [("AAPL", 200.0, 220.0), ("NVDA", 100.0, 140.0)] {
        wh.with(|c| {
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source)
                 VALUES(?1,'2026-06-01',?2,'2026-06-01T20:00:00Z','yahoo')",
                params![sym, px],
            )?;
            Ok(())
        })
        .unwrap();
        store
            .save_journal_entry(
                crate::journal::JournalEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    revision: 0,
                    symbol: sym.into(),
                    company_name: String::new(),
                    session_date: "2026-06-01".into(),
                    stance: crate::journal::Stance::Holding,
                    previous_stance: None,
                    direction: Some(crate::journal::ResearchDirection::Bullish),
                    conviction: Some(crate::journal::Conviction::High),
                    anchor_price: Some(px),
                    anchor_observed_at: "2026-06-01T20:00:00Z".into(),
                    anchor_change_pct: None,
                    target_bear: Some(px * 0.85),
                    target_base: Some(base),
                    target_bull: Some(px * 1.6),
                    target_horizon_days: Some(90),
                    target_horizon_unit: crate::calendar::HorizonUnit::CalendarDays,
                    target_date: String::new(),
                    target_calendar_version: String::new(),
                    summary: format!("{sym} thesis"),
                    analysis: String::new(),
                    invalidation: "Margin drop".into(),
                    review_date: String::new(),
                    review_note: String::new(),
                    catalysts: vec![],
                    claims: vec![],
                    tags: vec![],
                    review_verdict: None,
                    source_quote: String::new(),
                    updated_at: String::new(),
                },
                false,
            )
            .unwrap();
    }

    let dir = tempfile::tempdir().unwrap();
    let sources = crate::sources::Sources::with_warehouse(
        false,
        crate::sources::Config::default(),
        wh,
        dir.path(),
    )
    .unwrap()
    .with_store(store.clone());

    let fp = portfolio_context_fingerprint(
        &sources.warehouse,
        Some(&store),
        Some(Broker::Ibkr),
        Some("U99"),
    )
    .unwrap();
    // Trim AAPL 50% -> 30% (+10% base), Add NVDA 30% -> 50% (+40% base) => funding spread = +30pp.
    let prop = build_portfolio_plan_proposal(
        &sources,
        0,
        json!({
            "title": "Rotate AAPL into NVDA",
            "broker": "ibkr",
            "accountId": "U99",
            "contextFingerprint": fp,
            "cashTargetWeightPct": 20.0,
            "targetAllocations": [
                {"symbol": "AAPL", "targetWeightPct": 30.0, "rationale": "trim"},
                {"symbol": "NVDA", "targetWeightPct": 50.0, "rationale": "add"}
            ],
            "rationale": "Better base risk/reward"
        }),
    )
    .await
    .unwrap();
    assert!(prop.scenario_bridge.comparable);
    assert_eq!(
        prop.scenario_bridge.funding_source_base_return_pct,
        Some(10.0)
    );
    assert_eq!(
        prop.scenario_bridge.funded_target_base_return_pct,
        Some(40.0)
    );
    assert_eq!(prop.scenario_bridge.funding_spread_pp, Some(30.0));

    let saved = save_portfolio_plan(&sources, &store, prop).await.unwrap();
    let cmp = compare_portfolio_plan(&sources.warehouse, Some(&store), &saved.id, saved.revision)
        .unwrap();
    assert_eq!(cmp.plan.revision, 1);
    assert_eq!(cmp.scenario_bridge.funding_spread_pp, Some(30.0));

    // Verify split-like 2:1 discontinuity triggers an explicit warning in EWMA risk engine.
    let mut closes = BTreeMap::new();
    let mut series = BTreeMap::new();
    let mut day = chrono::NaiveDate::from_ymd_opt(2025, 1, 2).unwrap();
    for i in 0..140 {
        let px = if i < 100 {
            200.0 + (i as f64) * 0.2
        } else {
            100.0 + ((i - 100) as f64) * 0.2
        };
        series.insert(day.format("%Y-%m-%d").to_string(), px);
        day = day.checked_add_days(chrono::Days::new(1)).unwrap();
    }
    closes.insert("SPLIT".into(), series);
    let risk = risk::calculate_portfolio_risk(
        "2026-01-01",
        &[risk::PositionWeight {
            symbol: "SPLIT".into(),
            weight_pct: 100.0,
        }],
        &closes,
        None,
        None,
    );
    assert!(risk
        .issues
        .iter()
        .any(|s| s.contains("possible unadjusted split")));
}

#[test]
fn daily_holdings_history_resolves_held_cleared_and_undoes_cleanly() {
    let wh = Warehouse::temporary();
    let store = crate::store::open(std::path::Path::new(":memory:")).unwrap();

    // Day 1: hold NVDA + AAPL
    sync_batch(
        &wh,
        json!({
            "broker": "ibkr",
            "accountId": "U1",
            "asOf": "2026-06-01",
            "baseCurrency": "USD",
            "netLiquidation": 100_000.0,
            "totalCash": 20_000.0,
            "positions": [
                {"symbol": "NVDA", "quantity": 400.0, "marketPrice": 125.0, "marketValue": 50_000.0, "unrealizedPnlPct": 12.5},
                {"symbol": "AAPL", "quantity": 150.0, "marketPrice": 200.0, "marketValue": 30_000.0}
            ]
        }),
        "codex",
    )
    .unwrap();

    // Day 2: exit AAPL, keep NVDA
    let day2 = sync_batch(
        &wh,
        json!({
            "broker": "ibkr",
            "accountId": "U1",
            "asOf": "2026-06-05",
            "baseCurrency": "USD",
            "netLiquidation": 100_000.0,
            "totalCash": 50_000.0,
            "positions": [
                {"symbol": "NVDA", "quantity": 400.0, "marketPrice": 125.0, "marketValue": 50_000.0}
            ]
        }),
        "codex",
    )
    .unwrap();

    let e_aapl_day1 = store
        .save_journal_entry(
            crate::journal::JournalEntry {
                id: uuid::Uuid::new_v4().to_string(),
                revision: 0,
                symbol: "AAPL".into(),
                company_name: String::new(),
                session_date: "2026-06-02".into(),
                stance: crate::journal::Stance::Holding,
                previous_stance: None,
                direction: None,
                conviction: None,
                anchor_price: Some(200.0),
                anchor_observed_at: String::new(),
                anchor_change_pct: None,
                target_bear: None,
                target_base: None,
                target_bull: None,
                target_horizon_days: None,
                target_horizon_unit: crate::calendar::HorizonUnit::CalendarDays,
                target_date: String::new(),
                target_calendar_version: String::new(),
                summary: "Held on day 1".into(),
                analysis: String::new(),
                invalidation: String::new(),
                review_date: String::new(),
                review_note: String::new(),
                catalysts: vec![],
                claims: vec![],
                tags: vec![],
                review_verdict: None,
                source_quote: String::new(),
                updated_at: String::new(),
            },
            false,
        )
        .unwrap()
        .unwrap();
    let e_aapl_day2 = store
        .save_journal_entry(
            crate::journal::JournalEntry {
                id: uuid::Uuid::new_v4().to_string(),
                session_date: "2026-06-06".into(),
                stance: crate::journal::Stance::Watching,
                revision: 0,
                ..e_aapl_day1.clone()
            },
            false,
        )
        .unwrap()
        .unwrap();

    let enriched = crate::journal::enrich_bundle(store.journal_bundle().unwrap(), &wh);
    assert!(enriched.ever_held_symbols.contains(&"AAPL".to_owned()));
    assert!(enriched.ever_held_symbols.contains(&"NVDA".to_owned()));
    let h1 = enriched.historical_holdings.get(&e_aapl_day1.id).unwrap();
    assert_eq!(h1.status, crate::journal::HistoricalHoldingStatus::Held);
    assert_eq!(h1.as_of, "2026-06-01");
    assert_eq!(h1.quantity, Some(150.0));
    let h2 = enriched.historical_holdings.get(&e_aapl_day2.id).unwrap();
    assert_eq!(h2.status, crate::journal::HistoricalHoldingStatus::Cleared);
    assert_eq!(h2.as_of, "2026-06-05");

    // Undoing day 2 removes day 2 history so day 2 falls back to day 1's held snapshot.
    let batch2 = day2["batchId"].as_str().unwrap();
    undo_batch(&wh, batch2).unwrap();
    let after_undo = crate::journal::enrich_bundle(store.journal_bundle().unwrap(), &wh);
    let h2_after = after_undo.historical_holdings.get(&e_aapl_day2.id).unwrap();
    assert_eq!(
        h2_after.status,
        crate::journal::HistoricalHoldingStatus::Held
    );
    assert_eq!(h2_after.as_of, "2026-06-01");
}

#[test]
fn legacy_uncaptured_snapshots_stay_unknown_and_multi_account_weights_normalize_by_nav() {
    let wh = Warehouse::open(std::path::Path::new(":memory:")).unwrap();
    let store = crate::store::open(std::path::Path::new(":memory:")).unwrap();

    // Insert a legacy pre-v8 snapshot row (no row in _portfolio_holdings_history_days).
    wh.with(|c| {
        c.execute(
            "INSERT INTO _portfolio_snapshots(
                account_key, as_of, broker, account_id, account_name, account_type,
                base_currency, net_liquidation, total_cash, market_value, unrealized_pnl,
                realized_pnl, day_pnl, buying_power, positions_count, source_provider,
                notes, batch_id, observed_at
             ) VALUES(
                'ibkr:acctA', '2026-05-01', 'ibkr', 'acctA', 'Account A', 'margin',
                'USD', 100000.0, 10000.0, 90000.0, 0.0, 0.0, 0.0, 10000.0, 2, 'legacy',
                '', 'legacy-batch', '2026-05-01T00:00:00Z'
             )",
            [],
        )
    })
    .unwrap();

    // Sync two equally sized $100k USD accounts on 2026-06-01:
    // Account A: $50k NVDA (50%) + $50k AAPL (50%)
    // Account B: $50k NVDA (50%) + $50k cash
    sync_batch(
        &wh,
        json!({
            "broker": "ibkr",
            "accountId": "acctA",
            "asOf": "2026-06-01",
            "baseCurrency": "USD",
            "netLiquidation": 100_000.0,
            "positions": [
                {"symbol": "NVDA", "quantity": 500.0, "marketPrice": 100.0, "marketValue": 50_000.0, "weightPct": 50.0},
                {"symbol": "AAPL", "quantity": 250.0, "marketPrice": 200.0, "marketValue": 50_000.0, "weightPct": 50.0}
            ]
        }),
        "codex",
    )
    .unwrap();
    sync_batch(
        &wh,
        json!({
            "broker": "futu",
            "accountId": "acctB",
            "asOf": "2026-06-01",
            "baseCurrency": "USD",
            "netLiquidation": 100_000.0,
            "totalCash": 50_000.0,
            "positions": [
                {"symbol": "NVDA", "quantity": 500.0, "marketPrice": 100.0, "marketValue": 50_000.0, "weightPct": 50.0}
            ]
        }),
        "codex",
    )
    .unwrap();
    // Sync a 100% cash (0 positions) update on 2026-06-05 for Account A (clears AAPL).
    sync_batch(
        &wh,
        json!({
            "broker": "ibkr",
            "accountId": "acctA",
            "asOf": "2026-06-05",
            "baseCurrency": "USD",
            "netLiquidation": 100_000.0,
            "totalCash": 100_000.0,
            "positions": []
        }),
        "codex",
    )
    .unwrap();
    // Sync a 3rd HKD account on 2026-06-10 to verify mixed-currency aggregation yields unknown weight.
    sync_batch(
        &wh,
        json!({
            "broker": "futu",
            "accountId": "acctHK",
            "asOf": "2026-06-10",
            "baseCurrency": "HKD",
            "netLiquidation": 500_000.0,
            "totalCash": 500_000.0,
            "positions": []
        }),
        "codex",
    )
    .unwrap();

    let mk = |sym: &str, date: &str| {
        store
            .save_journal_entry(
                crate::journal::JournalEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    revision: 0,
                    symbol: sym.into(),
                    company_name: String::new(),
                    session_date: date.into(),
                    stance: crate::journal::Stance::Watching,
                    previous_stance: None,
                    direction: None,
                    conviction: None,
                    anchor_price: Some(100.0),
                    anchor_observed_at: String::new(),
                    anchor_change_pct: None,
                    target_bear: None,
                    target_base: None,
                    target_bull: None,
                    target_horizon_days: None,
                    target_horizon_unit: crate::calendar::HorizonUnit::CalendarDays,
                    target_date: String::new(),
                    target_calendar_version: String::new(),
                    summary: format!("{sym} on {date}"),
                    analysis: String::new(),
                    invalidation: String::new(),
                    review_date: String::new(),
                    review_note: String::new(),
                    catalysts: vec![],
                    claims: vec![],
                    tags: vec![],
                    review_verdict: None,
                    source_quote: String::new(),
                    updated_at: String::new(),
                },
                false,
            )
            .unwrap()
            .unwrap()
    };

    let e_legacy = mk("NVDA", "2026-05-15");
    let e_nvda_multi = mk("NVDA", "2026-06-02");
    let e_aapl_single_acct = mk("AAPL", "2026-06-02");
    let e_aapl_cleared_cash = mk("AAPL", "2026-06-06");
    let e_nvda_mixed_ccy = mk("NVDA", "2026-06-11");

    let enriched = crate::journal::enrich_bundle(store.journal_bundle().unwrap(), &wh);

    // 1. Legacy uncaptured snapshot date stays unknown (absent from historical_holdings).
    assert!(!enriched.historical_holdings.contains_key(&e_legacy.id));

    // 2. Two $100k USD accounts holding $50k NVDA each -> 50.0% combined portfolio weight (not 100%).
    let nvda_h = enriched.historical_holdings.get(&e_nvda_multi.id).unwrap();
    assert_eq!(nvda_h.status, crate::journal::HistoricalHoldingStatus::Held);
    assert_eq!(nvda_h.quantity, Some(1000.0));
    assert_eq!(nvda_h.weight_pct, Some(50.0));

    // 3. AAPL held only in Account A ($50k / $200k combined NAV) -> 25.0% (not 50%).
    let aapl_h = enriched
        .historical_holdings
        .get(&e_aapl_single_acct.id)
        .unwrap();
    assert_eq!(aapl_h.status, crate::journal::HistoricalHoldingStatus::Held);
    assert_eq!(aapl_h.weight_pct, Some(25.0));

    // 4. Genuine 0-holding cash sync on 2026-06-05 accurately reports Cleared for AAPL.
    let aapl_c = enriched
        .historical_holdings
        .get(&e_aapl_cleared_cash.id)
        .unwrap();
    assert_eq!(
        aapl_c.status,
        crate::journal::HistoricalHoldingStatus::Cleared
    );

    // 5. Mixed USD + HKD active accounts cannot compute a combined portfolio weight -> None.
    let nvda_mix = enriched
        .historical_holdings
        .get(&e_nvda_mixed_ccy.id)
        .unwrap();
    assert_eq!(
        nvda_mix.status,
        crate::journal::HistoricalHoldingStatus::Held
    );
    assert_eq!(
        nvda_mix.coverage,
        crate::journal::HistoricalHoldingCoverage::Full
    );
    assert_eq!(nvda_mix.earliest_as_of, "2026-06-01");
    assert_eq!(nvda_mix.as_of, "2026-06-10");
    assert_eq!(nvda_mix.weight_pct, None);
}

#[test]
fn partial_account_coverage_legacy_undo_and_canonical_symbols() {
    let wh = Warehouse::open(std::path::Path::new(":memory:")).unwrap();
    let store = crate::store::open(std::path::Path::new(":memory:")).unwrap();

    // Account A has ONLY a legacy pre-v8 snapshot on 2026-06-01 (no _portfolio_holdings_history_days row).
    wh.with(|c| {
        c.execute(
            "INSERT INTO _portfolio_snapshots(
                account_key, as_of, broker, account_id, account_name, account_type,
                base_currency, net_liquidation, total_cash, market_value, unrealized_pnl,
                realized_pnl, day_pnl, buying_power, positions_count, source_provider,
                notes, batch_id, observed_at
             ) VALUES(
                'ibkr:acctA', '2026-06-01', 'ibkr', 'acctA', 'Account A', 'margin',
                'USD', 100000.0, 50000.0, 50000.0, 0.0, 0.0, 0.0, 50000.0, 1, 'legacy',
                '', 'legacy-batch', '2026-06-01T00:00:00Z'
             )",
            [],
        )
    })
    .unwrap();

    // Account B has a captured holdings sync on 2026-06-05 holding BRK.B + NVDA.
    let b1 = sync_batch(
        &wh,
        json!({
            "broker": "futu",
            "accountId": "acctB",
            "asOf": "2026-06-05",
            "baseCurrency": "USD",
            "netLiquidation": 100_000.0,
            "positions": [
                {"symbol": "NVDA", "quantity": 500.0, "marketPrice": 100.0, "marketValue": 50_000.0, "weightPct": 50.0},
                {"symbol": "BRK.B", "quantity": 100.0, "marketPrice": 400.0, "marketValue": 40_000.0, "weightPct": 40.0}
            ]
        }),
        "codex",
    )
    .unwrap();
    let _ = b1;

    let mk = |sym: &str, date: &str| {
        store
            .save_journal_entry(
                crate::journal::JournalEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    revision: 0,
                    symbol: sym.into(),
                    company_name: String::new(),
                    session_date: date.into(),
                    stance: crate::journal::Stance::Watching,
                    previous_stance: None,
                    direction: None,
                    conviction: None,
                    anchor_price: Some(100.0),
                    anchor_observed_at: String::new(),
                    anchor_change_pct: None,
                    target_bear: None,
                    target_base: None,
                    target_bull: None,
                    target_horizon_days: None,
                    target_horizon_unit: crate::calendar::HorizonUnit::CalendarDays,
                    target_date: String::new(),
                    target_calendar_version: String::new(),
                    summary: format!("{sym} on {date}"),
                    analysis: String::new(),
                    invalidation: String::new(),
                    review_date: String::new(),
                    review_note: String::new(),
                    catalysts: vec![],
                    claims: vec![],
                    tags: vec![],
                    review_verdict: None,
                    source_quote: String::new(),
                    updated_at: String::new(),
                },
                false,
            )
            .unwrap()
            .unwrap()
    };

    let e_aapl = mk("AAPL", "2026-06-06");
    let e_nvda = mk("NVDA", "2026-06-06");
    let enriched = crate::journal::enrich_bundle(store.journal_bundle().unwrap(), &wh);

    // 1. Account A is uncovered, so AAPL (absent from B) MUST stay unknown (never NotHeld/Cleared).
    assert!(!enriched.historical_holdings.contains_key(&e_aapl.id));

    // 2. NVDA IS held in B, so report Held with Partial coverage (1/2) and weight_pct = None.
    let nvda_h = enriched.historical_holdings.get(&e_nvda.id).unwrap();
    assert_eq!(nvda_h.status, crate::journal::HistoricalHoldingStatus::Held);
    assert_eq!(
        nvda_h.coverage,
        crate::journal::HistoricalHoldingCoverage::Partial
    );
    assert_eq!(nvda_h.covered_accounts, 1);
    assert_eq!(nvda_h.total_accounts, 2);
    assert_eq!(nvda_h.weight_pct, None);

    // 3. Current holdings summary normalizes BRK.B -> BRK-B to match canonical journal symbols.
    let current_summary = journal_holdings_summary(&wh).unwrap();
    assert!(current_summary.iter().any(|h| h.symbol == "BRK-B"));

    // 4. Undoing a legacy pre-v8 same-day overwrite batch (has_history_snapshot = false) restores day history.
    let b2 = sync_batch(
        &wh,
        json!({
            "broker": "futu",
            "accountId": "acctB",
            "asOf": "2026-06-05",
            "baseCurrency": "USD",
            "netLiquidation": 100_000.0,
            "positions": [
                {"symbol": "NVDA", "quantity": 600.0, "marketPrice": 100.0, "marketValue": 60_000.0, "weightPct": 60.0}
            ]
        }),
        "codex",
    )
    .unwrap();
    let b2_id = b2["batchId"].as_str().unwrap().to_owned();
    // Simulate a legacy pre-v8 batch snapshot JSON (missing `has_history_snapshot`, `prior_day_history`, `prior_day_captured`).
    wh.with(|c| {
        let raw: String = c.query_row(
            "SELECT snapshot FROM _portfolio_batches WHERE batch_id=?1",
            [&b2_id],
            |r| r.get(0),
        )?;
        let mut val: Value = serde_json::from_str(&raw).unwrap();
        let obj = val.as_object_mut().unwrap();
        obj.remove("has_history_snapshot");
        obj.remove("prior_day_history");
        obj.remove("prior_day_captured");
        c.execute(
            "UPDATE _portfolio_batches SET snapshot=?1 WHERE batch_id=?2",
            params![val.to_string(), &b2_id],
        )
    })
    .unwrap();

    undo_batch(&wh, &b2_id).unwrap();
    let after_undo = crate::journal::enrich_bundle(store.journal_bundle().unwrap(), &wh);
    let nvda_after = after_undo.historical_holdings.get(&e_nvda.id).unwrap();
    assert_eq!(nvda_after.quantity, Some(500.0));
}
