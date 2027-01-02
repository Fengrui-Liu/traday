use super::*;
use crate::tools::{
    market::{price_tools, Period, SingleStockArgs},
    SHARED,
};
use chrono::{Days, NaiveDate};

#[tokio::test]
async fn caller_and_network_permissions_are_enforced_in_the_registry() {
    let mut s = Sources::default();
    let name = uuid::Uuid::new_v4().simple().to_string();
    s.session.get_mut().unwrap().registry = Arc::new(Registry::new(vec![
        yahoo_finance(price_tools()),
        crate::tools::sec::source(),
        fixture(name.clone()),
    ]));
    assert_eq!(
        s.run(
            Caller::Dashboard,
            &name,
            json!({"connection":"fixture"}),
            "",
            0
        )
        .await
        .unwrap()["rows"][0]["value"],
        "样本 173"
    );
    assert!(s
        .run(Caller::Agent, &name, json!({"connection":"fixture"}), "", 0)
        .await
        .is_err());
    assert!(s
        .run(Caller::Dashboard, "list_connections", json!({}), "", 0)
        .await
        .is_err());
    let agent = s.descriptors(Caller::Agent, 0).unwrap();
    let board = s.catalog()["tools"].clone();
    assert!(!agent.to_string().contains(&name));
    let connections = s
        .run(Caller::Agent, "list_connections", json!({}), "", 0)
        .await
        .unwrap();
    assert_eq!(connections.as_array().unwrap().len(), 2);
    assert!(!connections.to_string().contains("fixture"));
    for name in ["reports", "market", "price_history"] {
        let find = |list: &Value| {
            list.as_array()
                .unwrap()
                .iter()
                .find(|d| d["name"] == name)
                .unwrap()
                .clone()
        };
        let d = find(&agent);
        assert_eq!(d, find(&board));
        assert_eq!(d["external"], true);
        assert!(d.get("execute").is_none());
        assert_eq!(d["parameters"]["additionalProperties"], false);
        assert_eq!(
            d["parameters"]["properties"]["connection"]["enum"][0],
            d["connection"]
        );
        if name == "price_history" {
            let p = &d["parameters"];
            assert_eq!(p["required"], json!(["symbol", "connection"]));
            assert_eq!(p["properties"]["days"]["anyOf"][0]["maximum"], 252.0);
            assert!(p["properties"]["days"]["anyOf"][1]["pattern"].is_string());
        }
    }
    for caller in SHARED {
        for args in [
            json!({"connection":"sec","quarters":"4","caller":"agent"}),
            json!({"connection":"yahoo","quarters":"4"}),
            json!({"connection":"sec","quarters":"4","date":"2026-01-01"}),
            json!({"quarters":"4"}),
            json!({"connection":"sec","quarters":4}),
            json!({"connection":"sec","quarters":"4","userId":"other"}),
            json!({"connection":"sec","quarters":"4","epoch":0}),
        ] {
            assert!(s.run(*caller, "reports", args, "", 0).await.is_err());
        }
        assert!(s
            .run(
                *caller,
                "reports",
                json!({"connection":"sec","quarters":"4"}),
                "invalid",
                0
            )
            .await
            .is_err());
        assert!(s
            .run(
                *caller,
                "watch",
                json!({"connection":"sample","days":"5"}),
                "",
                0
            )
            .await
            .is_err());
    }
    assert_eq!(
        s.warehouse
            .requests
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    let offline = s.allow_market(false);
    assert!(s.descriptors(Caller::Agent, 0).is_err());
    assert_eq!(offline["connections"].as_array().unwrap().len(), 1);
    for caller in SHARED {
        for epoch in [0, 1] {
            assert!(s
                .run(
                    *caller,
                    "reports",
                    json!({"connection":"sec","quarters":"4"}),
                    "",
                    epoch
                )
                .await
                .is_err());
            assert!(s
                .run(
                    *caller,
                    "market",
                    json!({"connection":"yahoo","days":"5"}),
                    "",
                    epoch
                )
                .await
                .is_err());
        }
    }
    let s = Sources::new(false);
    assert_eq!(s.catalog()["tools"], json!([]));
    assert_eq!(
        s.run(Caller::Agent, "list_connections", json!({}), "", 0)
            .await
            .unwrap(),
        json!([])
    );
    assert!(s.session.lock().unwrap().prices.is_empty());
    assert_eq!(
        s.warehouse
            .requests
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}
fn fixture(name: String) -> ConnectionSource {
    ConnectionSource {
        id: "fixture".into(),
        name: "测试来源".into(),
        kind: "fixture",
        probe: Value::Null,
        summary: "",
        external: false,
        tools: vec![SourceTool::new(
            name,
            "仅供看板验证动态来源。",
            &[Caller::Dashboard],
            json!({"rows":[{"value":""}]}),
            |_, _: crate::tools::NoArgs| {
                Box::pin(async { Ok(json!({"rows":[{"value":"样本 173"}],"asOf":""})) })
            },
        )],
    }
}

fn sample(index: usize) -> History {
    let start = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
    (0..84)
        .map(|i| {
            let day = start + Days::new(i / 5 * 7 + i % 5);
            let (t, k) = (i as f64, index as f64);
            let price = 90.
                + t * [0.36, 0.17, -0.14, 0.09][index]
                + (t * 0.32 + k * 2.).sin() * (4. - k)
                + (t * 1.78 + k * 2.3).cos() * 1.1;
            (
                day.to_string(),
                Bar {
                    open: Some(price - 0.5),
                    high: Some(price + 1.0),
                    low: Some(price - 1.0),
                    close: price,
                    volume: Some(1_000_000 + i as i64 * 1000),
                },
            )
        })
        .collect()
}
#[tokio::test]
async fn same_history_in_memory_for_agent_and_dashboard() {
    let s = Sources::default();
    let h = sample(0);
    let cell = Arc::new(OnceCell::new_with(Some(Ok(h))));
    s.session
        .lock()
        .unwrap()
        .prices
        .insert("ABC".into(), (Instant::now(), cell.clone()));
    let a = s
        .run(
            Caller::Agent,
            "price_history",
            json!({"connection":"yahoo","symbol":"abc"}),
            "",
            0,
        )
        .await
        .unwrap();
    let b = s
        .run(
            Caller::Dashboard,
            "price_history",
            json!({"connection":"yahoo","symbol":"ABC","days":"60"}),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(a, b);
    assert_eq!(a["quote"]["count"], 60);
    let c = s
        .run(
            Caller::Dashboard,
            "price_history",
            json!({"connection":"yahoo","symbol":"ABC","days":20}),
            "",
            0,
        )
        .await
        .unwrap();
    assert_eq!(a["rows"][40], c["rows"][0]);
    assert_eq!(c["quote"]["count"], 20);
    assert!(Arc::ptr_eq(
        &s.session.lock().unwrap().prices["ABC"].1,
        &cell
    ));
    s.allow_market(false);
    assert!(s.session.lock().unwrap().prices.is_empty());
}

#[test]
fn single_stock_prices_are_not_rebased() {
    let mut h = History::new();
    for i in 1..=20 {
        let close = 100. + i as f64;
        h.insert(
            format!("2026-02-{i:02}"),
            Bar {
                open: Some(close - 0.5),
                high: Some(close + 1.0),
                low: Some(close - 1.0),
                close,
                volume: Some(500_000),
            },
        );
    }
    let r = price_window("TEST", &h, Some(2)).unwrap();
    assert_eq!(r["rows"][0]["close"], 119.0);
    assert_eq!(r["rows"][0]["open"], 118.5);
    assert_eq!(r["rows"][0]["high"], 120.0);
    assert_eq!(r["rows"][0]["low"], 118.0);
    assert_eq!(r["rows"][0]["volume"], 500_000);
    assert_eq!(r["rows"][0]["ma5"], 117.0);
    assert_eq!(r["rows"][1]["ma20"], 110.5);
    assert!(r["rows"][0]["ma20"].is_null());
    assert_eq!(r["quote"]["count"], 2);
    assert_eq!(r["asOf"], "2026-02-20");
    assert_eq!(r["quote"]["changePct"], 0.8403);
}
#[test]
fn excludes_in_progress_and_unrelated_quotes() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-03-20T18:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let t = now.timestamp();
    let data = json!({"chart":{"result":[{"meta":{"symbol":"XYZ","currency":"USD","instrumentType":"EQUITY","currentTradingPeriod":{"regular":{"end":t+3600}}},"timestamp":[t-172800,t-86400,t-3000],"indicators":{"quote":[{"open":[null,53.,54.],"high":[null,55.,56.],"low":[null,52.,53.],"close":[null,54.,55.],"volume":[null,123456,234567]}]}}]}});
    let h = parse_yahoo("XYZ", &data, now).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h["2026-03-19"].close, 54.);
    assert_eq!(h["2026-03-19"].open, Some(53.));
    assert_eq!(h["2026-03-19"].volume, Some(123_456));
    assert!(parse_yahoo("OTHER", &data, now).is_err());

    // Yahoo market index support (^VIX)
    let vix = json!({"chart":{"result":[{"meta":{"symbol":"^VIX","instrumentType":"INDEX","currentTradingPeriod":{"regular":{"end":t+3600}}},"timestamp":[t-86400],"indicators":{"quote":[{"open":[18.1],"high":[19.5],"low":[17.8],"close":[18.9],"volume":[0]}]}}]}});
    let vh = parse_yahoo("^VIX", &vix, now).unwrap();
    assert_eq!(vh.len(), 1);
    assert_eq!(vh["2026-03-19"].close, 18.9);
    assert_eq!(Sources::validated_symbol("^vix".into()).unwrap(), "^VIX");
    assert!(Sources::validated_equity_symbol("^VIX".into()).is_err());
}
#[tokio::test]
async fn public_quotes_obey_scope() {
    let s = Sources::default();
    assert!(s.catalog()["online"] == true);
    for args in [
        json!({"connection":"yahoo","symbol":"foo?x=1"}),
        json!({"connection":"yahoo","symbol":"./NFLX"}),
        json!({"connection":"yahoo","symbol":"NFLX","days":0}),
        json!({"connection":"yahoo","symbol":"NFLX","url":"foo"}),
    ] {
        assert!(s
            .run(Caller::Dashboard, "price_history", args, "", 0)
            .await
            .is_err())
    }
    let symbol = SingleStockArgs {
        symbol: "brk-b".into(),
        days: Period::Count(60),
    }
    .parameters()
    .unwrap();
    assert_eq!(symbol, ("BRK-B".into(), Some(60)));
    assert!(s.session.lock().unwrap().prices.is_empty());
    s.allow_market(false);
    assert!(!s.catalog().to_string().contains("price_history"));
    for epoch in [0, 1] {
        assert!(s
            .run(
                Caller::Dashboard,
                "price_history",
                json!({"connection":"yahoo","symbol":"NFLX"}),
                "",
                epoch
            )
            .await
            .is_err());
    }
}
#[tokio::test]
#[ignore = "Yahoo Finance public data"]
async fn single_market() {
    let s = Sources::default();
    for days in ["20", "60", "120", "1y"] {
        let r = s
            .run(
                Caller::Dashboard,
                "price_history",
                json!({"connection":"yahoo","symbol":"nflx","days":days}),
                "",
                0,
            )
            .await
            .unwrap();
        assert_eq!(r["provider"], "Yahoo Finance");
        assert_eq!(r["quote"]["symbol"], "NFLX");
        assert_eq!(
            r["rows"].as_array().unwrap().last().unwrap()["close"],
            r["quote"]["close"]
        );
        if days != "1y" {
            assert_eq!(r["quote"]["count"], days.parse::<i32>().unwrap());
        }
        eprintln!("as_of={} {}", r["asOf"], r["quote"]);
    }
    assert_eq!(s.session.lock().unwrap().prices.len(), 1);
    s.allow_market(false);
    assert!(s.session.lock().unwrap().prices.is_empty());
}
#[tokio::test]
#[ignore = "real public data, no broker account"]
async fn market() {
    let s = Sources::default();
    for d in ["5", "60"] {
        let r = s
            .run(
                Caller::Dashboard,
                "market",
                json!({"connection":"yahoo","days":d}),
                "",
                0,
            )
            .await
            .unwrap();
        eprintln!(
            "Yahoo {} rows, through {}",
            r["rows"].as_array().unwrap().len(),
            r["asOf"]
        );
    }
    assert_eq!(s.session.lock().unwrap().prices.len(), 4);
}

#[tokio::test]
async fn dynamic_comparison_and_per_connection_revocation() {
    let db = crate::store::open(std::path::Path::new(":memory:")).unwrap();
    let s = Sources::default();
    for (i, name) in ["NFLX", "SPY"].into_iter().enumerate() {
        s.session.lock().unwrap().prices.insert(
            name.into(),
            (
                Instant::now(),
                Arc::new(OnceCell::new_with(Some(Ok(sample(i))))),
            ),
        );
    }
    let args = json!({"connection":"yahoo","symbols":["nflx","SPY"],"days":"20"});
    let run = |caller, args| s.run(caller, "market", args, "", 0);
    let data = run(Caller::Agent, args.clone()).await.unwrap();
    assert_eq!(data, run(Caller::Dashboard, args.clone()).await.unwrap());
    assert_eq!(data["rows"][0]["NFLX"], 100.0);
    assert!(data["rows"][0].get("MU").is_none());
    for symbols in [json!(["SPY"]), json!(["SPY", "spy"]), json!(["SPY", "a/b"])] {
        assert!(run(
            Caller::Agent,
            json!({"connection":"yahoo","symbols":symbols,"days":"5"})
        )
        .await
        .is_err());
    }
    let before_tools = s.catalog()["tools"].as_array().unwrap().len();
    let next = s.set_source(&db, 0, "yahoo".into(), Some(false)).unwrap();
    // Disabling Yahoo while Stooq stays enabled revokes `connection: "yahoo"`
    // while keeping unified `price_history`/`market` registered under `stooq`.
    assert_eq!(next["tools"].as_array().unwrap().len(), before_tools);
    let ph_conn = next["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "price_history")
        .and_then(|t| t["connection"].as_str());
    assert_eq!(ph_conn, Some("stooq"));
    assert!(run(Caller::Dashboard, args.clone()).await.is_err());
    assert!(s
        .run(Caller::Agent, "market", args.clone(), "", 1)
        .await
        .is_err());
    assert!(s.session.lock().unwrap().prices.is_empty());
    let opened = Sources::configured(true, db.data_plane().unwrap());
    assert_eq!(opened.catalog()["tools"], next["tools"]);
    assert_eq!(opened.catalog()["connections"][0]["id"], "sec");
    assert!(s.set_source(&db, 0, "yahoo".into(), Some(true)).is_err());

    // Disabling Stooq as well removes all three unified price tools completely
    // (`price_history`, `market`, and `stock_indicators`).
    let no_prices = s.set_source(&db, 1, "stooq".into(), Some(false)).unwrap();
    assert_eq!(
        no_prices["tools"].as_array().unwrap().len(),
        before_tools - 3
    );
    assert!(!no_prices["tools"].to_string().contains("\"price_history\""));
    assert!(!no_prices["tools"]
        .to_string()
        .contains("\"stock_indicators\""));
    assert!(s
        .run(
            Caller::Agent,
            "market",
            json!({"connection":"stooq","symbols":["nflx","SPY"],"days":"20"}),
            "",
            2,
        )
        .await
        .is_err());
}
#[tokio::test]
#[ignore = "real user-authorized public JSON HTTPS feed, isolated in-memory config"]
async fn public_json_integration() {
    let db = crate::store::open(std::path::Path::new(":memory:")).unwrap();
    let s = Sources::default();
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
    let t = cat["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"].as_str().unwrap().starts_with("json_"))
        .unwrap();
    let name = t["name"].as_str().unwrap();
    assert!(name.starts_with("json_"));
    let args = json!({"connection":t["connection"],"limit":3});
    let a = s
        .run(Caller::Agent, name, args.clone(), "", 1)
        .await
        .unwrap();
    let d = s
        .run(Caller::Dashboard, name, args.clone(), "", 1)
        .await
        .unwrap();
    assert_eq!(a, d);
    assert_eq!(a["rows"].as_array().unwrap().len(), 3);
    assert!(a["rows"][0]["rate"].is_number());
    assert_eq!(a["truncated"], true);
    eprintln!(
        "real public table: columns {} total {} received {}",
        a["columns"], a["total"], a["asOf"]
    );
    assert!(!s
        .descriptors(Caller::Agent, 1)
        .unwrap()
        .to_string()
        .contains("frankfurter.dev"));
    assert!(s
        .run(
            Caller::Agent,
            name,
            json!({"connection":name,"url":"https://other.org"}),
            "",
            1
        )
        .await
        .is_err());
    let opened = Sources::configured(true, db.data_plane().unwrap());
    assert_eq!(opened.catalog()["tools"], cat["tools"]);
    s.set_source(&db, 1, name.into(), None).unwrap();
    assert!(s.run(Caller::Dashboard, name, args, "", 2).await.is_err());
    assert!(db.data_plane().unwrap().feeds.is_empty());
}

#[tokio::test]
async fn local_script_uses_shared_history_and_rechecks_permissions() {
    use crate::{scripts, tools::InterpreterRequest};
    let s = Sources::default();
    s.session.lock().unwrap().prices.insert(
        "ABC".into(),
        (
            Instant::now(),
            Arc::new(OnceCell::new_with(Some(Ok(sample(0))))),
        ),
    );
    let code = r#"
        if (typeof process !== "undefined" || typeof fetch !== "undefined" || typeof require !== "undefined" || typeof std !== "undefined" || typeof os !== "undefined" || typeof window !== "undefined") throw Error("ambient authority");
        const data=tool("price_history",args);
        return {rows:data.rows.slice(-2),n:data.rows.length,token:Math.random()}
    "#;
    let args = json!({"symbol":"abc","days":"20"});
    let (script, trial) = scripts::create(
        &s,
        json!({"name":"calc_tail","code":code,"args":args}),
        "",
        0,
    )
    .await
    .unwrap();
    assert_eq!(trial["n"], 20);
    assert_eq!(trial["provider"], "Yahoo Finance");
    assert_eq!(script.tools, BTreeSet::from(["price_history".to_owned()]));
    let run = |script, days, epoch| {
        scripts::query(
            &s,
            script,
            InterpreterRequest {
                name: "calc_tail".into(),
                arguments: json!({"symbol":"ABC","days":days}),
            },
            "",
            epoch,
        )
    };
    let (x, y) = tokio::join!(run(script.clone(), 20, 0), run(script.clone(), 20, 0));
    assert_eq!(x.as_ref().unwrap(), y.as_ref().unwrap());
    let other = run(script.clone(), 60, 0).await.unwrap();
    assert_eq!(other["n"], 60);
    let mut changed = script.clone();
    changed.code = changed.code.replace("slice(-2)", "slice(-1)");
    assert_eq!(
        run(changed, 20, 0).await.unwrap()["rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    s.allow_market(false);
    assert!(run(script.clone(), 20, 0).await.is_err());
    assert!(run(script, 20, 1).await.is_err());
}

#[tokio::test]
async fn worker_is_bounded_and_no_arbitrary_tools() {
    let sources = Sources::default();
    for (code, why) in [
        ("return {rows:[]}", "真实数据"),
        ("return tool('list_connections',{})", "已授权"),
        ("return tool('calc_recursive',{})", "已授权"),
        (
            "return tool('price_history',{symbol:'ABC',connection:'sec'})",
            "error.toolConnectionMismatch",
        ),
        ("throw Error('trial failure')", "trial failure"),
        ("while(true){}", "超时"),
        ("return new ArrayBuffer(100000000)", "计算"),
    ] {
        let result = crate::scripts::create(
            &sources,
            json!({"name":"calc_test","code":code,"args":{}}),
            "",
            0,
        )
        .await;
        let message = result.err().unwrap();
        assert!(message.contains(why), "{message}");
    }
}

#[test]
fn mcp_config_ignores_old_secrets_and_reloads_only_matching_env_tokens() {
    let db = crate::store::open(std::path::Path::new(":memory:")).unwrap();
    let original = json!({
        "disabled": [], "feeds": [], "mcps": [{
            "id":"id", "name":"demo", "url":"https://example.org/mcp", "external":true,
            "authHeader":"Authorization", "authValue":"Bearer example", "credential":"old-ref", "tools":[]
        }]
    });
    db.0.lock()
        .unwrap()
        .execute(
            "INSERT INTO data_plane(id,config) VALUES(1,?1)",
            [original.to_string()],
        )
        .unwrap();
    let config = db.data_plane().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connection.env");
    let source = &config.mcps[0];
    let url = reqwest::Url::parse(&source.url).unwrap();
    assert_eq!(
        source.credential(dir.path(), &url).unwrap_err(),
        "error.mcpEnv"
    );
    for token in ["first", "rotated"] {
        std::fs::write(
            &path,
            format!("TRADAY_MCP_QUOTES_URL={url}\nTRADAY_MCP_QUOTES_TOKEN={token}\n"),
        )
        .unwrap();
        assert_eq!(
            source.credential(dir.path(), &url).unwrap(),
            format!("Bearer {token}")
        );
    }
    db.set_plane(&config).unwrap();
    let stored: String =
        db.0.lock()
            .unwrap()
            .query_row("SELECT config FROM data_plane WHERE id=1", [], |row| {
                row.get(0)
            })
            .unwrap();
    for marker in [
        "authValue",
        "Bearer example",
        "old-ref",
        "rotated",
        "credential",
    ] {
        assert!(!stored.contains(marker));
    }
}

#[tokio::test]
async fn journal_quotes_cached_only_never_hits_network() {
    let s = Sources::default();
    let d1 = (Utc::now().date_naive() - chrono::Days::new(2)).to_string();
    let d2 = (Utc::now().date_naive() - chrono::Days::new(1)).to_string();
    s.warehouse
        .with(|c| {
            c.execute(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source)
                 VALUES('NVDA',?1,120.0,'2026-10-01T00:00:00Z','yahoo'),
                       ('NVDA',?2,126.0,'2026-10-02T00:00:00Z','yahoo')",
                rusqlite::params![d1, d2],
            )?;
            // Explicitly stale _sync cursor — cached_only must still not hit the network.
            c.execute(
                "INSERT INTO _sync(resource,observed,next_check) VALUES('yahoo/NVDA','2026-10-02T00:00:00Z',0)",
                [],
            )
        })
        .unwrap();
    let quotes = s
        .journal_quotes(vec!["NVDA".into()], 0, true)
        .await
        .unwrap();
    assert_eq!(quotes["NVDA"]["close"], 126.0);
    assert_eq!(quotes["NVDA"]["changePct"], 5.0);
    assert_eq!(
        s.warehouse
            .requests
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}

#[tokio::test]
async fn closes_for_risk_checks_freshness_even_with_130_cached_bars_and_falls_back() {
    let wh = Warehouse::temporary();
    let dir = wh.test_directory().to_owned();
    let today = Utc::now().date_naive();
    // Seed 135 OHLCV bars up to today + a stale _sync cursor (next_check=0).
    // Even though 135 >= 130, closes_for_risk must still enter history() to verify freshness;
    // because the latest bar is already today, sync_yahoo_history refreshes next_check locally
    // without performing an HTTP call.
    wh.with(|c| {
        let mut stmt = c.prepare(
            "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,open,high,low,volume,source)
             VALUES('NVDA',?1,120.0,'2026-10-01T00:00:00Z',119.0,121.0,118.0,1000,'yahoo')",
        )?;
        for offset in (0..135u64).rev() {
            let d = (today - chrono::Days::new(offset)).to_string();
            stmt.execute([d])?;
        }
        c.execute(
            "INSERT INTO _sync(resource,observed,next_check) VALUES('yahoo/NVDA','2026-10-01T00:00:00Z',0)",
            [],
        )?;
        Ok(())
    })
    .unwrap();

    let online = Sources::with_warehouse(true, Config::default(), wh, &dir).unwrap();
    let closes = online.closes_for_risk(&["NVDA".into()], 0).await;
    assert_eq!(closes["NVDA"].len(), 135);
    let updated_next_check: i64 = online
        .warehouse
        .with(|c| {
            c.query_row(
                "SELECT next_check FROM _sync WHERE resource='yahoo/NVDA'",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert!(
        updated_next_check > 0,
        "stale _sync cursor must be revalidated even when >=130 cached bars exist"
    );

    // When an enabled provider hits a transient sync failure (e.g. host cooldown), closes_for_risk
    // retains cached local bars from authorized providers as fallback.
    let db = crate::store::open(std::path::Path::new(":memory:")).unwrap();
    online
        .set_source(&db, 0, "stooq".into(), Some(false))
        .unwrap();
    let far_future_ms = (Utc::now() + chrono::TimeDelta::hours(1)).timestamp_millis();
    online
        .warehouse
        .with(|c| {
            c.execute(
                "INSERT OR REPLACE INTO _limits(host,next_ms,retry_ms,failures,day,requests)
                 VALUES('query1.finance.yahoo.com',?1,?1,3,?2,100)",
                rusqlite::params![far_future_ms, today.to_string()],
            )?;
            c.execute(
                "UPDATE _sync SET next_check=0 WHERE resource='yahoo/NVDA'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    online.session.lock().unwrap().prices.clear();
    let fallback = online.closes_for_risk(&["NVDA".into()], 1).await;
    assert_eq!(fallback["NVDA"].len(), 135);

    // Every accepted symbol (> 40) must be loaded rather than silently truncated at 40.
    let many_syms: Vec<String> = (1..=45).map(|i| format!("SYM{i:02}")).collect();
    online
        .warehouse
        .with(|c| {
            let mut stmt = c.prepare(
                "INSERT INTO stock_daily(symbol,trade_date,close,observed_at,source)
                 VALUES(?1,?2,100.0,'2026-10-01T00:00:00Z','yahoo')",
            )?;
            let day = today.to_string();
            for sym in &many_syms {
                stmt.execute(rusqlite::params![sym, day])?;
            }
            Ok(())
        })
        .unwrap();
    let all_closes = online.closes_for_risk(&many_syms, 1).await;
    assert_eq!(all_closes.len(), 45);

    // When all quote providers (both yahoo and stooq) are explicitly disabled, closes_for_risk
    // must NOT read cached stock_daily rows from those disabled providers.
    online
        .set_source(&db, 1, "yahoo".into(), Some(false))
        .unwrap();
    online.session.lock().unwrap().prices.clear();
    let denied = online.closes_for_risk(&["NVDA".into()], 2).await;
    assert!(
        denied.is_empty(),
        "disabled yahoo/stooq must not leak cached stock_daily closes"
    );
}
