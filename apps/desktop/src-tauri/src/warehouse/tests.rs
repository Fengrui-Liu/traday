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
                "INSERT INTO stock_daily VALUES ('NFLX','2026-01-01',99,'2026-01-01T00:00:00Z')",
                [],
            )
        })
        .unwrap();
    let describe = json!({"connection":"warehouse"});
    let tables = s
        .run(Caller::Agent, "sqlite_tables", describe.clone(), "", 0)
        .await
        .unwrap();
    assert_eq!(tables["rows"].as_array().unwrap().len(), 2);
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
    assert_eq!(trial["provider"], "Yahoo Finance");
    assert_eq!(trial["rows"][0]["close"], 99.0);
    s.set_source(&db, 0, "yahoo".to_string(), Some(false))
        .unwrap();
    for caller in [Caller::Agent, Caller::Dashboard] {
        for rev in [0, 1] {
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
    assert!(crate::scripts::query(&s, script, calculation, "", 1)
        .await
        .is_err());
    s.allow_market(false);
    assert!(s
        .run(
            Caller::Agent,
            "sqlite_query",
            sql("SELECT * FROM sec_filings"),
            "",
            2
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
    let table = cat["available"][2]["id"].as_str().unwrap();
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
         INSERT INTO stock_daily SELECT 'TEST',date('2000-01-01','+'||i||' days'),i,'2000-01-01T00:00:00Z' FROM days",[])).unwrap();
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
