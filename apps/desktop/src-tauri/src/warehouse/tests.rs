use super::{dataset::Plan, *};
use crate::{
    sources::{Config, Endpoint, Sources},
    store,
    tools::Caller,
};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

fn stamp(n: i64) -> Stamp {
    Stamp {
        observed: format!("2026-01-{n:02}T12:00:00Z"),
        next_check: Utc::now().timestamp() + 3600,
        ..Default::default()
    }
}
fn table_id() -> String {
    format!("json_{}", uuid::Uuid::new_v4().simple())
}
fn reopen(path: &Path, config: Config) -> Sources {
    Sources::with_warehouse(
        true,
        config,
        Warehouse::open(path).unwrap(),
        path.parent().unwrap(),
    )
    .unwrap()
}
fn count(s: &Sources) -> usize {
    s.warehouse.requests.load(Ordering::Relaxed)
}
fn sql(statement: &str) -> Value {
    json!({"connection":"warehouse","sql":statement})
}

#[test]
fn warehouse_migrations_are_valid_and_idempotent() {
    crate::db_migrations::validate(WAREHOUSE_MIGRATIONS, WAREHOUSE_PRAGMAS);
    assert_eq!(WAREHOUSE_MIGRATIONS.last().unwrap().version, SCHEMA_VERSION);
}

#[test]
fn typed_history_is_atomic_and_independent_from_the_system_database() {
    let tmp = tempfile::tempdir().unwrap();
    let system = tmp.path().join("traday.sqlite");
    let path = tmp.path().join("datasets.sqlite");
    let app = store::open(&system).unwrap();
    assert!(Warehouse::open(&system).is_err());
    let dw = Warehouse::open(&path).unwrap();
    assert!(store::open(&path).is_err());
    let id = table_id();
    let first = json!({"ticker":"SECRET_VALUE","date":"2026-01-01","price":1.5,"flag":true});
    let mut second = json!({"ticker":"SECRET_VALUE","date":"2026-01-02","price":1.2,"flag":false});
    let rows = [first.clone(), second.clone()];
    let mut schema = Plan::infer(&rows);
    assert!(!schema.profile(&rows).to_string().contains("SECRET_VALUE"));
    schema.primary_key = vec!["ticker".into(), "date".into()];
    schema.time_column = "date".into();
    schema.indexes = vec!["date".into()];
    schema.history = true;
    dw.import(&id, &schema, &rows, &stamp(1)).unwrap();
    second["price"] = json!(3.4);
    dw.import(&id, &schema, &[second.clone()], &stamp(2))
        .unwrap();
    let mut bad = second.clone();
    bad["price"] = json!("not a number");
    assert!(dw.import(&id, &schema, &[bad], &stamp(3)).is_err());
    assert!(dw
        .import(&id, &schema, &[first.clone(), first.clone()], &stamp(3))
        .is_err());
    assert!(dw.import("settings", &schema, &rows, &stamp(3)).is_err());
    schema
        .indexes
        .push("invalid); DROP TABLE stock_daily".into());
    assert!(dw.import(&table_id(), &schema, &rows, &stamp(3)).is_err());
    drop(dw);
    let dw = Warehouse::open(&path).unwrap();
    assert_eq!(dw.stamp(&id).unwrap().observed, stamp(2).observed);
    let schema = dw.plan(&id).unwrap().unwrap();
    let out = dw.page(&id, &schema, 10, 0).unwrap();
    assert_eq!(out["rows"], json!([second, first]));
    let indexes: i64 = dw
        .with(|c| {
            c.query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type='index' AND tbl_name=?1",
                [&id],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(indexes, 2);
    dw.remove(&id).unwrap();
    assert!(dw.refresh(&id, &schema, &rows, &stamp(3)).is_err());
    dw.renew(&id, stamp(3).next_check).unwrap();
    assert!(!dw.stamp(&id).unwrap().fresh());
    assert!(dw.plan(&id).unwrap().is_none());
    assert!(dw.page(&id, &schema, 10, 0).is_err());
    drop(app);
    let n:u32=Connection::open(&system).unwrap().query_row("SELECT count(*) FROM sqlite_schema WHERE name IN ('stock_daily','_sync','_limits','_filings','_datasets')",[],|r|r.get(0)).unwrap();
    assert_eq!(n, 0);
}

#[test]
fn snapshots_replace_disappearing_keys_and_reject_duplicate_batches() {
    for keys in [vec![], vec!["key".into()]] {
        let w = Warehouse::temporary();
        let id = table_id();
        let rows = [json!({"key":"a","value":1}), json!({"key":"b","value":2})];
        let mut plan = Plan::infer(&rows);
        plan.primary_key = keys;
        w.import(&id, &plan, &rows, &stamp(1)).unwrap();
        w.import(&id, &plan, &rows[1..], &stamp(2)).unwrap();
        assert_eq!(w.page(&id, &plan, 10, 0).unwrap()["rows"], json!([rows[1]]));
    }
}

#[tokio::test]
async fn sql_is_bounded_read_only_and_scoped_to_current_connections() {
    let s = Sources::default();
    let db = store::open(Path::new(":memory:")).unwrap();
    s.warehouse
        .with(|c| {
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at) VALUES ('NFLX','2026-01-01',99,'2026-01-01T00:00:00Z')",
                [],
            )
        })
        .unwrap();
    let describe = json!({"connection":"warehouse"});
    let tables = s
        .run(Caller::Agent, "sqlite_tables", describe.clone(), "", 0)
        .await
        .unwrap();
    assert_eq!(tables["rows"].as_array().unwrap().len(), 16);
    let cf_schema = tables["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["table"] == "company_financials")
        .unwrap()["columns"]
        .as_str()
        .unwrap();
    assert!(!cf_schema.contains("batch_id"));
    assert!(s
        .run(Caller::Dashboard, "sqlite_tables", describe, "", 0)
        .await
        .is_err());
    let mut request=sql("WITH bars AS (SELECT * FROM stock_daily WHERE symbol=?) SELECT trade_date,close FROM bars;");
    request["params"] = json!(["NFLX"]);
    for caller in [Caller::Agent, Caller::Dashboard] {
        let out = s
            .run(caller, "sqlite_query", request.clone(), "", 0)
            .await
            .unwrap();
        assert_eq!(
            out["rows"],
            json!([{"trade_date":"2026-01-01","close":99.0}])
        );
        assert_eq!(out["columns"], json!(["trade_date", "close"]));
        let empty = s
            .run(
                caller,
                "sqlite_query",
                sql("SELECT close FROM stock_daily LIMIT 0"),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(empty["columns"], json!(["close"]));
        let rows = s
            .run(
                caller,
                "sqlite_query",
                sql("SELECT count(*) AS n FROM stock_daily"),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(rows["rows"][0]["n"], 1);
    }
    for statement in [
        "SELECT * FROM settings",
        "SELECT * FROM sqlite_schema",
        "SELECT * FROM _limits",
        "SELECT * FROM main._filings",
        "SELECT * FROM _sync",
        "SELECT * FROM _datasets",
        "SELECT * FROM stock_daily;DELETE FROM stock_daily",
        "SELECT * FROM stock_daily WHERE symbol=?",
        "DELETE FROM stock_daily RETURNING close",
        "PRAGMA database_list",
        "ATTACH DATABASE ':memory:' AS app",
        "SELECT load_extension('disabled') FROM stock_daily",
        "SELECT * FROM pragma_table_info('stock_daily')",
        "SELECT close,close FROM stock_daily",
        "SELECT close AS __proto__ FROM stock_daily",
        "SELECT 1",
        "EXPLAIN SELECT * FROM stock_daily",
        "WITH x AS (SELECT * FROM _limits) SELECT * FROM x",
    ] {
        assert!(
            s.run(Caller::Agent, "sqlite_query", sql(statement), "", 0)
                .await
                .is_err(),
            "{statement}"
        );
    }
    let script_input = json!({"name":"calc_sql_prices",
        "code":"const result=tool('sqlite_query',args);return {rows:result.rows};","args":request});
    let (script, trial) = crate::scripts::create(&s, script_input, "", 0)
        .await
        .unwrap();
    assert_eq!(trial["provider"], "Yahoo Finance / Stooq");
    assert_eq!(trial["rows"][0]["close"], 99.0);
    // Add a Stooq-sourced row in unified stock_daily to verify per-source isolation.
    s.warehouse
        .with(|c| {
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source) VALUES ('0700.HK','2026-01-01',420,'2026-01-01T00:00:00Z','stooq')",
                [],
            )
        })
        .unwrap();
    // Disabling Yahoo hides Yahoo rows immediately and blocks main.stock_daily bypass, while Stooq stays readable.
    s.set_source(&db, 0, "yahoo".to_string(), Some(false))
        .unwrap();
    let hidden = s
        .run(Caller::Agent, "sqlite_query", request.clone(), "", 1)
        .await
        .unwrap();
    assert_eq!(hidden["rows"], json!([]));
    assert!(s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT * FROM main.stock_daily"),
            "",
            1,
        )
        .await
        .is_err());
    let stooq_only = s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT symbol, close, source FROM stock_daily"),
            "",
            1,
        )
        .await
        .unwrap();
    assert_eq!(
        stooq_only["rows"],
        json!([{"symbol":"0700.HK","close":420.0,"source":"stooq"}])
    );
    // Disabling Stooq as well revokes stock_daily completely for all callers and scripts.
    s.set_source(&db, 1, "stooq".to_string(), Some(false))
        .unwrap();
    for caller in [Caller::Agent, Caller::Dashboard] {
        for rev in [0, 1, 2] {
            assert!(s
                .run(caller, "sqlite_query", request.clone(), "", rev)
                .await
                .is_err());
        }
    }
    let calculation = crate::tools::InterpreterRequest {
        name: script.name.clone(),
        arguments: request,
    };
    assert!(crate::scripts::query(&s, script, calculation, "", 2)
        .await
        .is_err());
    s.allow_market(false);
    assert!(s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT * FROM sec_filings"),
            "",
            3
        )
        .await
        .is_err());
    assert_eq!(count(&s), 0);
}

#[tokio::test]
#[ignore = "real public Yahoo data"]
async fn warehouse_live_equities() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("datasets.sqlite");
    let s = reopen(&p, Config::default());
    let a = json!({"connection":"yahoo","symbol":"NFLX","days":"1y"});
    let query = json!({"connection":"warehouse","sql":"SELECT trade_date, close FROM stock_daily WHERE symbol=? ORDER BY trade_date DESC LIMIT 1","params":["NFLX"],"symbols":["NFLX"]});
    let (direct, shared) = tokio::join!(
        s.run(Caller::Agent, "price_history", a.clone(), "", 0),
        s.run(Caller::Dashboard, "sqlite_query", query.clone(), "", 0)
    );
    let history = direct.unwrap();
    let last = shared.unwrap()["rows"][0].clone();
    assert_eq!(history["asOf"], last["trade_date"]);
    assert_eq!(count(&s), 1);
    eprintln!(
        "NFLX concurrent chat+board: {} bars to {}, {} HTTP",
        history["rows"].as_array().unwrap().len(),
        history["asOf"],
        count(&s)
    );
    drop(s);
    let s = reopen(&p, Config::default());
    assert_eq!(
        s.run(Caller::Dashboard, "price_history", a.clone(), "", 0)
            .await
            .unwrap()["rows"],
        history["rows"]
    );
    assert_eq!(count(&s), 0);
    eprintln!("NFLX after reopen: {} HTTP", count(&s));
    // Rewind one real bar to simulate a new close. No generated prices.
    s.warehouse
        .with(|c| {
            c.execute(
                "DELETE FROM stock_daily WHERE symbol='NFLX' AND trade_date=?1",
                [last["trade_date"].as_str().unwrap()],
            )?;
            c.execute("UPDATE _sync SET next_check=0", [])
        })
        .unwrap();
    drop(s);
    let s = reopen(&p, Config::default());
    let latest = s
        .run(Caller::Agent, "sqlite_query", query, "", 0)
        .await
        .unwrap();
    assert_eq!(latest["rows"][0]["trade_date"], last["trade_date"]);
    assert_eq!(count(&s), 1);
    eprintln!(
        "NFLX after one missing close: {} HTTP, last {}",
        count(&s),
        last["trade_date"]
    );
}

#[tokio::test]
#[ignore = "real public SEC data"]
async fn filings_other_issuer_live() {
    let dir = tempfile::tempdir().unwrap();
    let s = reopen(&dir.path().join("datasets.sqlite"), Config::default());
    let args = json!({"connection":"sec","quarters":"4", "symbols":["AAPL"]});
    let result = s.run(Caller::Agent, "reports", args, "", 0).await.unwrap();
    assert_eq!(result["rows"].as_array().unwrap().len(), 4);
    assert!(result["rows"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["AAPL"].is_number()));
}

#[tokio::test]
#[ignore = "real public SEC data"]
async fn warehouse_live_reports() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("datasets.sqlite");
    let s = reopen(&p, Config::default());
    let args = json!({"connection":"sec","quarters":"4"});
    let (a, d) = tokio::join!(
        s.run(Caller::Agent, "reports", args.clone(), "", 0),
        s.run(
            Caller::Dashboard,
            "sqlite_query",
            sql("SELECT symbol,count(*) AS n FROM sec_filings GROUP BY symbol"),
            "",
            0
        )
    );
    let original = a.unwrap();
    eprintln!("SEC {}: {} HTTP", d.unwrap()["rows"], count(&s));
    assert_eq!(count(&s), 3);
    drop(s);
    let s = reopen(&p, Config::default());
    let again = s
        .run(Caller::Dashboard, "reports", args.clone(), "", 0)
        .await
        .unwrap();
    assert_eq!(again["rows"], original["rows"]);
    assert_eq!(count(&s), 0);
    eprintln!("SEC after reopen: {} HTTP", count(&s));
    s.warehouse
        .with(|c| c.execute("UPDATE _sync SET next_check=0", []))
        .unwrap();
    drop(s);
    let s = reopen(&p, Config::default());
    let updated = s
        .run(Caller::Dashboard, "reports", args, "", 0)
        .await
        .unwrap();
    assert_eq!(updated["rows"], original["rows"]);
    eprintln!("SEC after TTL (including submissions): {} HTTP", count(&s));
}

#[tokio::test]
#[ignore = "real public FX data"]
async fn warehouse_live_json() {
    let dir = tempfile::tempdir().unwrap();
    let db = store::open(&dir.path().join("traday.sqlite")).unwrap();
    let p = dir.path().join("datasets.sqlite");
    let s = reopen(&p, Config::default());
    let cat = s
        .connect(
            &db,
            0,
            Endpoint {
                name: "Frankfurter".into(),
                url: "https://api.frankfurter.dev/v2/rates".into(),
                path: String::new(),
            },
        )
        .await
        .unwrap();
    let table = cat["available"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["type"] == "https_json")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let args = json!({"connection":table,"limit":5});
    let statement = sql(&format!("SELECT * FROM {table} ORDER BY _position LIMIT 5"));
    let rows = s.run(Caller::Agent, table, args, "", 1).await.unwrap()["rows"].clone();
    assert_eq!(count(&s), 1);
    drop(s);
    let s = reopen(&p, db.data_plane().unwrap());
    let result = s
        .run(Caller::Dashboard, "sqlite_query", statement.clone(), "", 0)
        .await
        .unwrap();
    assert_eq!(result["rows"][0]["rate"], rows[0]["rate"]);
    assert_eq!(count(&s), 0);
    eprintln!(
        "Frankfurter: 1 HTTP to connect, {} HTTP after reopen",
        count(&s)
    );
    s.set_source(&db, 0, table.into(), None).unwrap();
    assert!(s.warehouse.plan(table).unwrap().is_none());
    assert!(s
        .run(Caller::Agent, "sqlite_query", statement, "", 1)
        .await
        .is_err());
}

#[tokio::test]
#[ignore = "real Yahoo and SEC, warm a new warehouse with the same queries as a multi-card dashboard"]
async fn warehouse_live_board() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("datasets.sqlite");
    let s = reopen(&path, Config::default());
    let run = |tool, args| s.run(Caller::Dashboard, tool, args, "", 0);
    let prices = |symbol: &str| {
        run(
            "price_history",
            json!({"connection":"yahoo","symbol":symbol,"days":"20"}),
        )
    };
    let (_, _, _, _, _) = tokio::try_join!(
        run("market", json!({"connection":"yahoo","days":"20"})),
        run("reports", json!({"connection":"sec","quarters":"4"})),
        prices("SPY"),
        prices("ONEQ"),
        prices("DIA"),
    )
    .unwrap();
    // Four market symbols and two extra ETFs, plus the SEC directory and two companies. SPY is shared.
    assert_eq!(count(&s), 9);
    drop(s);
    let s = reopen(&path, Config::default());
    for (table, key) in [("stock_daily", "trade_date"), ("sec_filings", "filed")] {
        let result = s
            .run(
                Caller::Agent,
                "sqlite_query",
                sql(&format!(
                    "SELECT symbol,count(*) AS n,max({key}) AS latest FROM {table} GROUP BY symbol"
                )),
                "",
                0,
            )
            .await
            .unwrap();
        eprintln!("{table} after restart: {}", result["rows"]);
    }
    assert_eq!(count(&s), 0);
    drop(s);
    if std::env::var("TRADAY_KEEP_TEST_WAREHOUSE").as_deref() == Ok("1") {
        eprintln!(
            "verified warehouse = {}",
            dir.keep().join("datasets.sqlite").display()
        );
    }
}

#[tokio::test]
async fn warehouse_limits_large_results_and_interrupts_expensive_joins() {
    let s = Sources::default();
    s.warehouse.with(|db|db.execute(
        "WITH RECURSIVE days(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM days WHERE i<4100)
         INSERT INTO stock_daily(symbol,trade_date,close,observed_at) SELECT 'TEST',date('2000-01-01','+'||i||' days'),i,'2000-01-01T00:00:00Z' FROM days",[])).unwrap();
    for (caller, limit) in [(Caller::Agent, 250), (Caller::Dashboard, 4096)] {
        let out = s
            .run(
                caller,
                "sqlite_query",
                sql("SELECT close FROM stock_daily"),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(out["rows"].as_array().unwrap().len(), limit);
        assert_eq!(out["truncated"], true);
    }
    let expensive =
        sql("SELECT SUM(a.close*b.close) AS value FROM stock_daily a CROSS JOIN stock_daily b");
    assert!(s
        .run(Caller::Agent, "sqlite_query", expensive, "", 0)
        .await
        .unwrap_err()
        .contains("中断"));
    let out = s
        .run(
            Caller::Dashboard,
            "sqlite_query",
            sql("SELECT count(*) AS n FROM stock_daily"),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(out["rows"][0]["n"], 4100);
    assert_eq!(count(&s), 0);
}

#[test]
fn legacy_four_column_stock_daily_migrates_cleanly_to_ohlcv() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("datasets.sqlite");
    {
        let c = Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE stock_daily(
                symbol TEXT NOT NULL,
                trade_date TEXT NOT NULL,
                close REAL NOT NULL,
                observed_at TEXT NOT NULL,
                PRIMARY KEY(symbol, trade_date)
             ) WITHOUT ROWID;
             INSERT INTO stock_daily VALUES('AAPL','2026-01-02',250.5,'2026-01-02T22:00:00Z');
             CREATE TABLE global_daily(
                symbol TEXT NOT NULL,
                trade_date TEXT NOT NULL,
                open REAL, high REAL, low REAL,
                close REAL NOT NULL,
                volume INTEGER,
                observed_at TEXT NOT NULL,
                PRIMARY KEY(symbol, trade_date)
             ) WITHOUT ROWID;
             INSERT INTO global_daily VALUES('0700.HK','2026-01-02',410,425,408,420,9000000,'2026-01-02T10:00:00Z');
             CREATE TABLE finnhub_metrics(
                symbol TEXT PRIMARY KEY,
                as_of TEXT NOT NULL,
                pe_ttm REAL,
                observed_at TEXT NOT NULL
             ) WITHOUT ROWID;",
        )
        .unwrap();
    }
    let dw = Warehouse::open(&path).unwrap();
    type LegacyRow = (
        f64,
        Option<f64>,
        Option<f64>,
        Option<f64>,
        Option<i64>,
        String,
    );
    let (close, open, high, low, volume, source): LegacyRow = dw
        .with(|c| {
            c.query_row(
                "SELECT close, open, high, low, volume, source FROM stock_daily WHERE symbol='AAPL'",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
        })
        .unwrap();
    assert_eq!(close, 250.5);
    assert_eq!(source, "yahoo");
    assert!(open.is_none() && high.is_none() && low.is_none() && volume.is_none());

    // Legacy global_daily row migrated into unified stock_daily and legacy table dropped.
    let (hk_close, hk_source, has_global, version): (f64, String, bool, i64) = dw
        .with(|c| {
            let (hc, hs): (f64, String) = c.query_row(
                "SELECT close, source FROM stock_daily WHERE symbol='0700.HK'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let hg: bool = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='global_daily')",
                [],
                |r| r.get(0),
            )?;
            let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            Ok((hc, hs, hg, v))
        })
        .unwrap();
    assert_eq!(hk_close, 420.0);
    assert_eq!(hk_source, "stooq");
    assert!(!has_global);
    assert_eq!(version, SCHEMA_VERSION);

    // Legacy redundant as_of removed from finnhub_metrics.
    let has_as_of: bool = dw
        .with(|c| Ok(table_columns(c, "finnhub_metrics")?.contains("as_of")))
        .unwrap();
    assert!(!has_as_of);

    // Reopening a second time stays idempotent.
    drop(dw);
    let _dw2 = Warehouse::open(&path).unwrap();
}

#[tokio::test]
async fn pit_views_filter_financials_and_protect_private_tables() {
    let s = Sources::default();
    let db = store::open(Path::new(":memory:")).unwrap();
    crate::financials::save_batch(
        &s.warehouse,
        json!({
            "records": [{
                "symbol": "NVDA",
                "fiscalYear": 2026,
                "fiscalPeriod": "Q2",
                "periodEnd": "2025-07-27",
                "filedDate": "2025-08-27",
                "amountUnit": "millions",
                "revenue": 35082,
                "grossProfit": 26156,
                "sourceType": "sec_filing",
                "notes": "Q2 10-Q",
                "extraMetrics": [
                    {"key": "data_center_revenue", "label": "Data Center", "value": 30771, "unit": "millions USD"}
                ]
            }]
        }),
        "codex",
    )
    .unwrap();
    s.warehouse
        .with(|c| {
            c.execute(
                "INSERT INTO _sec_submissions VALUES('NVDA','0001045810-25-000100','10-Q','2025-08-27','2025-07-27','nvda.htm','','10-Q','https://www.sec.gov/','2025-08-27T00:00:00Z')",
                [],
            )?;
            c.execute(
                "INSERT INTO _sec_insiders VALUES('NVDA','0001045810-25-000101',0,'2025-08-28','2025-08-26','Jensen Huang','CEO',1,1,'S',10000.0,120.5,'D',1000000.0,'2025-08-28T00:00:00Z')",
                [],
            )
        })
        .unwrap();

    // Point-in-time filtering hides rows filed after cutoff
    for (table, cutoff_before, cutoff_on) in [
        ("company_financials", "2025-08-26", "2025-08-27"),
        ("company_financial_metrics", "2025-08-26", "2025-08-27"),
        ("sec_submissions", "2025-08-26", "2025-08-27"),
        ("sec_insiders", "2025-08-27", "2025-08-28"),
    ] {
        let q = sql(&format!("SELECT count(*) AS n FROM {table}"));
        let before = s
            .run(Caller::Agent, "sqlite_query", q.clone(), cutoff_before, 0)
            .await
            .unwrap();
        assert_eq!(before["rows"][0]["n"], 0, "{table} before cutoff");
        let on = s
            .run(Caller::Agent, "sqlite_query", q, cutoff_on, 0)
            .await
            .unwrap();
        assert_eq!(on["rows"][0]["n"], 1, "{table} on cutoff");
    }

    // Saving an amended filing on a later filedDate preserves the original disclosure
    // for historical cutoffs while returning only the amended version on/after the amendment date.
    crate::financials::save_batch(
        &s.warehouse,
        json!({
            "records": [{
                "symbol": "NVDA",
                "fiscalYear": 2026,
                "fiscalPeriod": "Q2",
                "periodEnd": "2025-07-27",
                "filedDate": "2025-11-15",
                "amountUnit": "millions",
                "revenue": 36000,
                "grossProfit": 27000,
                "form": "10-Q/A",
                "sourceType": "sec_filing",
                "notes": "Amended Q2 10-Q/A",
                "extraMetrics": [
                    {"key": "data_center_revenue", "label": "Data Center", "value": 31500, "unit": "millions USD"}
                ]
            }]
        }),
        "codex",
    )
    .unwrap();

    let mid = s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT filed_date, revenue FROM company_financials WHERE symbol='NVDA'"),
            "2025-09-15",
            0,
        )
        .await
        .unwrap();
    assert_eq!(
        mid["rows"],
        json!([{"filed_date": "2025-08-27", "revenue": 35_082_000_000.0}])
    );
    let mid_metric = s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT filed_date, value FROM company_financial_metrics WHERE symbol='NVDA' AND metric_key='data_center_revenue'"),
            "2025-09-15",
            0,
        )
        .await
        .unwrap();
    assert_eq!(
        mid_metric["rows"],
        json!([{"filed_date": "2025-08-27", "value": 30771.0}])
    );

    let after_amend = s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT filed_date, revenue FROM company_financials WHERE symbol='NVDA'"),
            "2025-11-15",
            0,
        )
        .await
        .unwrap();
    assert_eq!(
        after_amend["rows"],
        json!([{"filed_date": "2025-11-15", "revenue": 36_000_000_000.0}])
    );
    let after_metric = s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT filed_date, value FROM company_financial_metrics WHERE symbol='NVDA' AND metric_key='data_center_revenue'"),
            "2025-11-15",
            0,
        )
        .await
        .unwrap();
    assert_eq!(
        after_metric["rows"],
        json!([{"filed_date": "2025-11-15", "value": 31500.0}])
    );

    // Raw private backing tables remain blocked by authorizer
    for raw in [
        "_company_financials",
        "_company_financial_metrics",
        "_sec_submissions",
        "_sec_insiders",
        "_financial_batches",
        "_portfolio_holdings",
        "_portfolio_cash",
        "_portfolio_snapshots",
        "_portfolio_batches",
    ] {
        assert!(
            s.run(
                Caller::Agent,
                "sqlite_query",
                sql(&format!("SELECT * FROM {raw}")),
                "",
                0,
            )
            .await
            .is_err(),
            "private table {raw} must be blocked"
        );
    }

    // Internal batch_id column is hidden from public company_financials views.
    assert!(s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT batch_id FROM company_financials"),
            "",
            0,
        )
        .await
        .is_err());

    // Disabling financials source revokes its SQL tables
    s.set_source(&db, 0, "financials".into(), Some(false))
        .unwrap();
    assert!(s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT * FROM company_financials"),
            "",
            1,
        )
        .await
        .is_err());
    assert!(s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT * FROM company_financial_metrics"),
            "",
            1,
        )
        .await
        .is_err());

    // Portfolio views hide batch_id, are unaffected by SEC filing cutoff date, and revoke on source disable.
    crate::portfolio::sync_batch(
        &s.warehouse,
        json!({
            "broker": "ibkr",
            "accountId": "U***9999",
            "baseCurrency": "USD",
            "asOf": "2026-03-15",
            "netLiquidation": 100000,
            "totalCash": 25000,
            "positions": [
                {"symbol": "NVDA", "quantity": 500, "avgCost": 130.0, "marketPrice": 150.0}
            ]
        }),
        "codex",
    )
    .unwrap();
    let portfolio_rows = s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT symbol, quantity, market_value FROM portfolio_holdings"),
            "2025-01-01",
            1,
        )
        .await
        .unwrap();
    assert_eq!(portfolio_rows["rows"].as_array().unwrap().len(), 1);
    assert!(s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT batch_id FROM portfolio_holdings"),
            "",
            1,
        )
        .await
        .is_err());
    s.set_source(&db, 1, "portfolio".into(), Some(false))
        .unwrap();
    for table in [
        "portfolio_holdings",
        "portfolio_cash",
        "portfolio_snapshots",
        "portfolio_plans",
    ] {
        assert!(
            s.run(
                Caller::Agent,
                "sqlite_query",
                sql(&format!("SELECT * FROM {table}")),
                "",
                2,
            )
            .await
            .is_err(),
            "{table} must be revoked when portfolio source is disabled"
        );
    }
}

#[tokio::test]
async fn schema_contract_matches_datasets_sql_and_pit_views() {
    use std::collections::BTreeSet;

    let s = Sources::default();
    let authorized = s.authorized(0).unwrap();

    // 1. Every PIT view must match its backing table in datasets.sql with 100% column parity.
    for v in query::PIT_VIEWS {
        let actual_col_order: Vec<String> = s
            .warehouse
            .with(|c| {
                let mut stmt = c.prepare(&format!("PRAGMA table_info({})", v.internal))?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, String>(1))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .unwrap();
        let actual_cols: BTreeSet<String> = actual_col_order.iter().cloned().collect();
        assert!(
            !actual_cols.is_empty(),
            "PIT backing table {} missing from datasets.sql",
            v.internal
        );
        if let Some(date_col) = v.date_col {
            assert!(
                actual_cols.contains(date_col),
                "PIT date_col {} missing from {}",
                date_col,
                v.internal
            );
        }
        let hidden: BTreeSet<String> = v.hidden.iter().map(|c| (*c).to_owned()).collect();
        for h in &hidden {
            assert!(
                actual_cols.contains(h),
                "hidden column {h} missing from {}",
                v.internal
            );
        }
        if let Some(cols) = v.columns {
            let mut public_set = BTreeSet::new();
            for &col in cols {
                assert!(
                    public_set.insert(col.to_owned()),
                    "duplicate public column {col} in {}",
                    v.public
                );
                assert!(
                    !hidden.contains(col),
                    "column {col} listed in both public and hidden for {}",
                    v.public
                );
            }
            let combined: BTreeSet<String> = public_set.union(&hidden).cloned().collect();
            assert_eq!(
                combined, actual_cols,
                "column drift detected between datasets.sql({}) and PIT_VIEWS({})",
                v.internal, v.public
            );
            let expected_order: Vec<&str> = actual_col_order
                .iter()
                .map(String::as_str)
                .filter(|col| !hidden.contains(*col))
                .collect();
            assert_eq!(
                cols,
                expected_order.as_slice(),
                "public column order drift between datasets.sql({}) and PIT_VIEWS({})",
                v.internal,
                v.public
            );
        }
    }

    // 2. Every authorized table is discoverable via sqlite_tables and queryable via sqlite_query.
    let described = s
        .run(
            Caller::Agent,
            "sqlite_tables",
            json!({"connection":"warehouse"}),
            "",
            0,
        )
        .await
        .unwrap();
    let described_rows = described["rows"].as_array().unwrap();
    assert_eq!(described_rows.len(), authorized.len());
    for table in authorized.keys() {
        let entry = described_rows
            .iter()
            .find(|r| r["table"] == table.as_str())
            .unwrap_or_else(|| panic!("authorized table {table} missing from sqlite_tables"));
        assert!(
            !entry["primaryKey"].as_str().unwrap_or("").is_empty(),
            "table {table} must declare a primary key"
        );
        let empty = s
            .run(
                Caller::Agent,
                "sqlite_query",
                sql(&format!("SELECT * FROM \"{table}\" LIMIT 0")),
                "",
                0,
            )
            .await
            .unwrap_or_else(|e| panic!("SELECT * FROM {table} failed: {e}"));
        let query_cols: Vec<&str> = empty["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(
            !query_cols.is_empty(),
            "table {table} returned zero columns"
        );
        let desc_col_count = entry["columns"].as_str().unwrap().split(", ").count();
        assert_eq!(
            query_cols.len(),
            desc_col_count,
            "sqlite_tables and sqlite_query column count mismatch for {table}"
        );
    }

    // 3. Database-level CHECK constraints guard against corrupt writes even outside Rust validators.
    for bad_sql in [
        "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source) VALUES('NVDA','2026-01-01',100,'2026-01-01T00:00:00Z','invalid')",
        "INSERT INTO _company_financials(symbol,fiscal_year,fiscal_period,basis,period_end,filed_date,currency,form,accession,source_url,source_type,reported_by,verification,notes,batch_id,observed_at) VALUES('NVDA',2026,'Q9','GAAP','2026-01-31','2026-02-28','USD','10-Q','','','sec_filing','test','ai_extracted','','b1','2026-02-28T00:00:00Z')",
        "INSERT INTO _company_financials(symbol,fiscal_year,fiscal_period,basis,period_end,filed_date,currency,form,accession,source_url,source_type,reported_by,verification,notes,batch_id,observed_at) VALUES('NVDA',2026,'Q1','BAD','2026-01-31','2026-02-28','USD','10-Q','','','sec_filing','test','ai_extracted','','b1','2026-02-28T00:00:00Z')",
        "INSERT INTO _company_financials(symbol,fiscal_year,fiscal_period,basis,period_end,filed_date,currency,form,accession,source_url,source_type,reported_by,verification,notes,batch_id,observed_at) VALUES('NVDA',2026,'Q1','GAAP','2026-03-31','2026-02-28','USD','10-Q','','','sec_filing','test','ai_extracted','','b1','2026-02-28T00:00:00Z')",
        "INSERT INTO _company_financials(symbol,fiscal_year,fiscal_period,basis,period_end,filed_date,currency,form,accession,source_url,source_type,reported_by,verification,notes,batch_id,observed_at) VALUES('NVDA',2026,'Q1','GAAP','2026-01-31','2026-02-28','USD','10-Q','','','other','test','ai_extracted','','b1','2026-02-28T00:00:00Z')",
    ] {
        assert!(
            s.warehouse.with(|c| c.execute(bad_sql, [])).is_err(),
            "CHECK constraint should reject: {bad_sql}"
        );
    }
}

#[test]
fn legacy_v2_company_financials_source_type_check_migrates_to_v3() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("datasets.sqlite");
    {
        let c = Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE _company_financials (
               symbol TEXT NOT NULL,
               fiscal_year INTEGER NOT NULL CHECK(fiscal_year BETWEEN 1990 AND 2100),
               fiscal_period TEXT NOT NULL CHECK(fiscal_period IN ('Q1','Q2','Q3','Q4','FY')),
               basis TEXT NOT NULL CHECK(basis IN ('GAAP','Non-GAAP','IFRS')),
               period_start TEXT,
               period_end TEXT NOT NULL,
               filed_date TEXT NOT NULL,
               currency TEXT NOT NULL,
               form TEXT NOT NULL,
               revenue REAL,
               cost_of_revenue REAL,
               gross_profit REAL,
               r_and_d REAL,
               sga REAL,
               operating_income REAL,
               ebitda REAL,
               net_income REAL,
               eps_basic REAL,
               eps_diluted REAL,
               sbc REAL,
               operating_cash_flow REAL,
               capex REAL,
               free_cash_flow REAL,
               share_buybacks REAL,
               dividends_paid REAL,
               cash_and_short_term_investments REAL,
               total_debt REAL,
               accounts_receivable REAL,
               inventory REAL,
               deferred_revenue REAL,
               total_assets REAL,
               total_liabilities REAL,
               stockholders_equity REAL,
               shares_diluted REAL,
               gross_margin_pct REAL,
               operating_margin_pct REAL,
               net_margin_pct REAL,
               fcf_margin_pct REAL,
               guidance_revenue_low REAL,
               guidance_revenue_high REAL,
               guidance_eps_low REAL,
               guidance_eps_high REAL,
               accession TEXT NOT NULL,
               source_url TEXT NOT NULL,
               source_type TEXT NOT NULL CHECK(source_type IN ('sec_filing','earnings_release','non_us_filing','transcript','other')),
               reported_by TEXT NOT NULL,
               verification TEXT NOT NULL CHECK(verification IN ('sec_matched','ai_extracted')),
               notes TEXT NOT NULL,
               batch_id TEXT NOT NULL,
               observed_at TEXT NOT NULL,
               CHECK(filed_date >= period_end),
               PRIMARY KEY(symbol, fiscal_year, fiscal_period, basis)
             ) STRICT, WITHOUT ROWID;
             INSERT INTO _company_financials(symbol,fiscal_year,fiscal_period,basis,period_end,filed_date,currency,form,revenue,accession,source_url,source_type,reported_by,verification,notes,batch_id,observed_at)
             VALUES('NVDA',2026,'Q1','GAAP','2025-04-27','2025-05-28','USD','10-Q',44062000000,'','https://sec.gov','sec_filing','codex','ai_extracted','Q1','b1','2025-05-28T00:00:00Z');
             INSERT INTO _company_financials(symbol,fiscal_year,fiscal_period,basis,period_end,filed_date,currency,form,revenue,accession,source_url,source_type,reported_by,verification,notes,batch_id,observed_at)
             VALUES('NVDA',2026,'Q2','Non-GAAP','2025-07-27','2025-08-27','USD','8-K',46743000000,'','https://ir.nvidia.com','transcript','codex','ai_extracted','call','b2','2025-08-27T00:00:00Z');
             PRAGMA user_version = 2;",
        )
        .unwrap();
    }

    let w = Warehouse::open(&path).unwrap();
    let version: i64 = w
        .with(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);

    let (st_q1, st_q2): (String, String) = w
        .with(|c| {
            let a: String = c.query_row(
                "SELECT source_type FROM _company_financials WHERE symbol='NVDA' AND fiscal_period='Q1'",
                [],
                |r| r.get(0),
            )?;
            let b: String = c.query_row(
                "SELECT source_type FROM _company_financials WHERE symbol='NVDA' AND fiscal_period='Q2'",
                [],
                |r| r.get(0),
            )?;
            Ok((a, b))
        })
        .unwrap();
    assert_eq!(st_q1, "sec_filing");
    assert_eq!(st_q2, "web_verified");

    // Migrated schema accepts all Rust SourceType variants and preserves multi-version PIT disclosures.
    let saved = crate::financials::save_batch(
        &w,
        json!({
            "records": [{
                "symbol": "NVDA",
                "fiscalYear": 2026,
                "fiscalPeriod": "Q3",
                "periodEnd": "2025-10-26",
                "filedDate": "2025-11-20",
                "amountUnit": "millions",
                "revenue": 50000,
                "sourceType": "sec_xbrl",
                "notes": "xbrl verified"
            }]
        }),
        "codex",
    )
    .unwrap();
    assert_eq!(saved["saved"], true);
    let amended = crate::financials::save_batch(
        &w,
        json!({
            "records": [{
                "symbol": "NVDA",
                "fiscalYear": 2026,
                "fiscalPeriod": "Q3",
                "periodEnd": "2025-10-26",
                "filedDate": "2025-12-10",
                "amountUnit": "millions",
                "revenue": 50500,
                "sourceType": "sec_filing",
                "notes": "amended Q3"
            }]
        }),
        "codex",
    )
    .unwrap();
    assert_eq!(amended["inserted"], 1);
}

#[tokio::test]
async fn yahoo_disabled_stooq_enabled_routes_us_symbols_without_contacting_yahoo() {
    let db = store::open(Path::new(":memory:")).unwrap();
    let s = Sources::default();
    let older = (Utc::now().date_naive() - chrono::Days::new(3)).to_string();
    let recent = (Utc::now().date_naive() - chrono::Days::new(2)).to_string();

    // Seed NVDA only under Stooq (with a fresh stooq/NVDA sync stamp and NO yahoo/NVDA stamp).
    s.warehouse
        .with(|c| {
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source)
                 VALUES('NVDA',?1,140.0,'2026-09-01T00:00:00Z','stooq'),
                       ('NVDA',?2,142.5,'2026-09-01T00:00:00Z','stooq')",
                [&older, &recent],
            )?;
            stamp(1).save(c, "stooq/NVDA")
        })
        .unwrap();

    // Disable Yahoo while keeping Stooq enabled (epoch becomes 1).
    s.set_source(&db, 0, "yahoo".into(), Some(false)).unwrap();

    // Unified price_history remains registered under `stooq` and serves NVDA without Yahoo.
    let ph = s
        .run(
            Caller::Agent,
            "price_history",
            json!({"connection": "stooq", "symbol": "NVDA", "days": 2}),
            "",
            1,
        )
        .await
        .unwrap();
    assert_eq!(ph["provider"], "Stooq");
    assert_eq!(ph["rows"].as_array().unwrap().len(), 2);
    assert_eq!(count(&s), 0);

    // Syncing a US symbol via sqlite_query must route directly to Stooq and NEVER contact Yahoo.
    let res = s
        .run(
            Caller::Agent,
            "sqlite_query",
            json!({
                "connection": "warehouse",
                "sql": "SELECT symbol, close, source FROM stock_daily WHERE symbol = ? ORDER BY trade_date DESC LIMIT 1",
                "params": ["NVDA"],
                "symbols": ["NVDA"]
            }),
            "",
            1,
        )
        .await
        .unwrap();
    assert_eq!(
        res["rows"],
        json!([{"symbol":"NVDA","close":142.5,"source":"stooq"}])
    );
    assert_eq!(count(&s), 0);

    // Yahoo-only indices (no Stooq fallback symbol) fail immediately without contacting Yahoo.
    let vix_err = s
        .run(
            Caller::Agent,
            "sqlite_query",
            json!({
                "connection": "warehouse",
                "sql": "SELECT symbol, close FROM stock_daily WHERE symbol = ?",
                "params": ["^VIX"],
                "symbols": ["^VIX"]
            }),
            "",
            1,
        )
        .await
        .unwrap_err();
    assert!(vix_err.contains("Yahoo Finance 数据源未启用"), "{vix_err}");
    assert_eq!(count(&s), 0);

    // Disabling Stooq as well blocks direct history() calls with zero network requests.
    s.set_source(&db, 1, "stooq".into(), Some(false)).unwrap();
    let both_off = s.history("NVDA", 2).await.unwrap_err();
    assert!(both_off.contains("均未启用"), "{both_off}");
    assert_eq!(count(&s), 0);
}

#[tokio::test]
async fn macro_series_filters_rows_by_enabled_source_and_blocks_main_bypass() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::store::open(&dir.path().join("traday.sqlite")).unwrap();
    let s = reopen(&dir.path().join("datasets.sqlite"), Config::default());
    s.warehouse
        .with(|c| {
            c.execute(
                "INSERT INTO macro_series(series_id,obs_date,value,observed_at,source)
                 VALUES('DGS10','2026-03-01',4.25,'2026-03-01T00:00:00Z','fred'),
                       ('CNN_FEAR_GREED','2026-03-01',62.5,'2026-03-01T00:00:00Z','macro_pulse')",
                [],
            )
        })
        .unwrap();

    let sql = |q: &str| json!({"connection": "warehouse", "sql": q});

    // Both FRED and Macro Pulse enabled -> both rows visible.
    let both = s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT series_id, source FROM macro_series ORDER BY series_id"),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(
        both["rows"],
        json!([
            {"series_id": "CNN_FEAR_GREED", "source": "macro_pulse"},
            {"series_id": "DGS10", "source": "fred"}
        ])
    );

    // Disable FRED while Macro Pulse remains enabled -> FRED rows hidden, main.macro_series blocked.
    s.set_source(&db, 0, "fred".to_string(), Some(false))
        .unwrap();
    let pulse_only = s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT series_id, source FROM macro_series ORDER BY series_id"),
            "",
            1,
        )
        .await
        .unwrap();
    assert_eq!(
        pulse_only["rows"],
        json!([{"series_id": "CNN_FEAR_GREED", "source": "macro_pulse"}])
    );
    assert!(s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT * FROM main.macro_series"),
            "",
            1,
        )
        .await
        .is_err());

    // Re-enable FRED and disable Macro Pulse -> Macro Pulse rows hidden, main.macro_series blocked.
    s.set_source(&db, 1, "fred".to_string(), Some(true))
        .unwrap();
    s.set_source(&db, 2, "macro_pulse".to_string(), Some(false))
        .unwrap();
    let fred_only = s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT series_id, source FROM macro_series ORDER BY series_id"),
            "",
            3,
        )
        .await
        .unwrap();
    assert_eq!(
        fred_only["rows"],
        json!([{"series_id": "DGS10", "source": "fred"}])
    );
    assert!(s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT * FROM main.macro_series"),
            "",
            3,
        )
        .await
        .is_err());

    // Disable both -> macro_series completely denied.
    s.set_source(&db, 3, "fred".to_string(), Some(false))
        .unwrap();
    assert!(s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT * FROM macro_series"),
            "",
            4,
        )
        .await
        .is_err());
}

#[test]
fn v9_migration_upgrades_v7_and_early_v8_without_misclassifying_blsx() {
    for start_version in [7i64, 8i64] {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("datasets.sqlite");
        {
            let c = rusqlite::Connection::open(&db_path).unwrap();
            c.execute_batch(
                "CREATE TABLE macro_series (
                   series_id TEXT NOT NULL,
                   obs_date TEXT NOT NULL,
                   value REAL NOT NULL,
                   observed_at TEXT NOT NULL,
                   PRIMARY KEY(series_id, obs_date)
                 ) STRICT, WITHOUT ROWID;
                 CREATE TABLE _portfolio_holdings (
                   account_key TEXT NOT NULL, position_key TEXT NOT NULL, broker TEXT NOT NULL,
                   account_id TEXT NOT NULL, symbol TEXT NOT NULL, underlying TEXT NOT NULL DEFAULT '',
                   name TEXT NOT NULL DEFAULT '', asset_class TEXT NOT NULL DEFAULT 'equity',
                   market TEXT NOT NULL DEFAULT 'US', currency TEXT NOT NULL DEFAULT 'USD',
                   quantity REAL NOT NULL, avg_cost REAL, market_price REAL, cost_basis REAL,
                   market_value REAL, weight_pct REAL, unrealized_pnl REAL, unrealized_pnl_pct REAL,
                   expiry TEXT NOT NULL DEFAULT '', strike REAL, put_call TEXT NOT NULL DEFAULT '',
                   as_of TEXT NOT NULL, batch_id TEXT NOT NULL, observed_at TEXT NOT NULL,
                   PRIMARY KEY(account_key, position_key)
                 ) STRICT, WITHOUT ROWID;
                 CREATE TABLE _portfolio_snapshots (
                   account_key TEXT NOT NULL, as_of TEXT NOT NULL, broker TEXT NOT NULL,
                   account_id TEXT NOT NULL, account_name TEXT NOT NULL DEFAULT '',
                   account_type TEXT NOT NULL DEFAULT 'unknown', base_currency TEXT NOT NULL DEFAULT 'USD',
                   net_liquidation REAL, total_cash REAL, market_value REAL, unrealized_pnl REAL,
                   realized_pnl REAL, day_pnl REAL, buying_power REAL, twr_pct REAL,
                   positions_count INTEGER NOT NULL DEFAULT 0, source_provider TEXT NOT NULL DEFAULT '',
                   notes TEXT NOT NULL DEFAULT '', batch_id TEXT NOT NULL, observed_at TEXT NOT NULL,
                   PRIMARY KEY(account_key, as_of)
                 ) STRICT, WITHOUT ROWID;
                 INSERT INTO macro_series(series_id, obs_date, value, observed_at) VALUES
                   ('DGS10', '2026-03-01', 4.2, '2026-03-01T00:00:00Z'),
                   ('BLSX', '2026-03-01', 1.5, '2026-03-01T00:00:00Z'),
                   ('CNN_FEAR_GREED', '2026-03-01', 55.0, '2026-03-01T00:00:00Z');",
            )
            .unwrap();
            c.pragma_update(None, "user_version", start_version)
                .unwrap();
        }

        let wh = Warehouse::open(&db_path).unwrap();
        wh.with(|c| {
            let ver: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            assert_eq!(ver, SCHEMA_VERSION);
            let blsx_src: String = c.query_row(
                "SELECT source FROM macro_series WHERE series_id='BLSX'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(blsx_src, "fred");
            let cnn_src: String = c.query_row(
                "SELECT source FROM macro_series WHERE series_id='CNN_FEAR_GREED'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(cnn_src, "macro_pulse");
            // Same (series_id, obs_date) can now coexist under distinct sources without clobbering.
            c.execute(
                "INSERT INTO macro_series(series_id, obs_date, value, observed_at, source)
                 VALUES('DGS10', '2026-03-01', 4.9, '2026-03-02T00:00:00Z', 'macro_pulse')",
                [],
            )?;
            let count: i64 = c.query_row(
                "SELECT COUNT(*) FROM macro_series WHERE series_id='DGS10'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(count, 2);
            Ok(())
        })
        .unwrap();
    }
}
