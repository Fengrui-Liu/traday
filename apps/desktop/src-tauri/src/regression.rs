use super::*;
use model::Request;
use std::{
    fs,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[tokio::test]
#[ignore = "native Codex web search and public price queries, empty workspace"]
async fn live_codex_theme() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.test-output");
    let request = Request {
        provider: model::Provider::Codex,
        endpoint: None,
        research: Default::default(),
        journal: Default::default(),
        news: Default::default(),
        current: "test".into(),
        run_id: Uuid::new_v4().to_string(),
        workspace: json!({"boards":[{"id":"test","title":"市场观察","program":{"openUI":"root = Dashboard([])"}}]}),
        draft_board: None,
        question: "帮我把美股稀土相关主题的股票都画在一个卡片上，展示近期的股价".into(),
        images: Vec::new(),
        guide: String::new(),
        target: None,
        epoch: 0,
        date: String::new(),
        locale: String::new(),
        trust_client_permissions: false,
        history: "[]".into(),
    };
    let sources = sources::Sources::default();
    let approvals = model::approvals::ApprovalHub::deny_all(&request.run_id);
    let (_tx, mut stop) = watch::channel(false);
    let start = Instant::now();
    let calls = Mutex::new(Vec::new());
    let result = model::reply(&request, None, &sources, &approvals, &mut stop, |event| {
        if event["type"] == "TOOL_CALL_START" {
            eprintln!("{}s: {}", start.elapsed().as_secs(), event["toolCallName"]);
            calls.lock().unwrap().push(event["toolCallName"].clone());
        } else if event["type"] == "TOOL_CALL_RESULT" && event["isError"] == true {
            eprintln!("{}s: {}", start.elapsed().as_secs(), event["error"]);
        }
    })
    .await
    .unwrap();
    eprintln!(
        "{}s: {} {:?}",
        start.elapsed().as_secs(),
        result["action"],
        result["queried"]
    );
    fs::write(
        dir.join("native-theme-result.json"),
        serde_json::to_vec(&result).unwrap(),
    )
    .unwrap();
    assert!(calls
        .into_inner()
        .unwrap()
        .iter()
        .any(|v| v == "web_search"));
    assert!(result["queried"].as_array().is_some_and(|v| !v.is_empty()));
    assert!(matches!(
        result["action"].as_str(),
        Some("preview" | "patch")
    ));
}

#[tokio::test]
#[ignore = "explicit opt-in to send synthetic prompts to a real model"]
async fn scenarios() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.test-output");
    let provider: model::Provider = std::env::var("PROVIDER")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(model::Provider::Codex);
    let fixtures: Vec<Value> = serde_json::from_str(include_str!(
        "../tests/fixtures/openui-board-scenarios.json"
    ))
    .unwrap();
    let mut cases = vec![
        json!({"id":"00-watch","question":"新建一个看板，对比 MU、NVDA、AMD 和基准 SPY 的走势，能切换周期"}),
        json!({"id":"00-edit","question":"给这张图加一个均线开关"}),
    ];
    cases.extend(fixtures);
    let sources = sources::Sources::default();
    let (_tx, mut stop) = watch::channel(false);
    let mut program = json!("root = Dashboard([])");
    let mut failed = 0;
    let filter = std::env::var("CASES").unwrap_or_default();
    for case in cases {
        let id = case["id"].as_str().unwrap();
        if !filter.is_empty() && !filter.split(',').any(|v| id.starts_with(v)) {
            continue;
        }
        let target = (id == "00-edit").then(|| json!({"dashboard":"test"}));
        let request = Request {
            endpoint: model::Endpoint::read(&dir).ok(),
            research: Default::default(),
            journal: Default::default(),
            news: Default::default(),
            workspace: json!({"boards":[{"id":"test","title":"市场观察","program":{"openUI":program}}]}),
            draft_board: None,
            locale: String::new(),
            trust_client_permissions: false,
            current: "test".into(),
            run_id: Uuid::new_v4().to_string(),
            provider,
            question: case["question"].as_str().unwrap().into(),
            images: Vec::new(),
            history: String::new(),
            guide: String::new(),
            target,
            epoch: 0,
            date: String::new(),
        };
        let approvals = model::approvals::ApprovalHub::deny_all(&request.run_id);
        let start = Instant::now();
        let result = tokio::time::timeout(
            Duration::from_secs(160),
            model::reply(&request, None, &sources, &approvals, &mut stop, |event| {
                if event["type"] == "TOOL_CALL_START" {
                    eprintln!(
                        "  {id} {}s tool: {}",
                        start.elapsed().as_secs(),
                        event["toolCallName"]
                    );
                } else if event["type"] == "TOOL_CALL_RESULT" && event["isError"] == true {
                    eprintln!(
                        "  {id} {}s err: {}",
                        start.elapsed().as_secs(),
                        event["error"]
                    );
                }
            }),
        )
        .await
        .unwrap_or(Err("timeout".into()));
        eprintln!(
            "{id} {}ms {:?}",
            start.elapsed().as_millis(),
            result.as_ref().map(|v| (
                &v["library"],
                &v["action"],
                v["source"].as_str().map(str::len)
            ))
        );
        if let ("00-watch", Ok(response)) = (id, &result) {
            program = response["source"].clone();
        }
        if result.is_err() {
            failed += 1
        }
        fs::write(
            dir.join(format!(
                "{}-{id}.json",
                std::env::var("RESULT_TAG").unwrap_or_else(|_| provider.as_str().to_owned())
            )),
            serde_json::to_vec(&json!({"ms":start.elapsed().as_millis(),"response":result}))
                .unwrap(),
        )
        .unwrap();
        if failed >= 2 {
            break;
        }
    }
    assert_eq!(failed, 0);
}

#[tokio::test]
#[ignore = "real model + public NFLX daily closes, no accounts"]
async fn live_agent_reads_before_answering() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.test-output");
    let request = Request {
        endpoint:model::Endpoint::read(&dir).ok(),
        research: Default::default(),
        journal: Default::default(),
        news: Default::default(),
        workspace:json!({"boards":[]}),
        draft_board: None,
        locale: String::new(),
        trust_client_permissions: false,
        current:"test".into(),run_id: Uuid::new_v4().to_string(),
        provider: std::env::var("PROVIDER")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(model::Provider::Codex),
        question: "请先调用工具查询 Netflix 最近 60 个交易日真实日线。只用一句话告诉我最后一个已收盘日期（YYYY-MM-DD）、美元收盘价（保留两位小数）和区间涨跌百分比（保留两位小数），不要画图。".into(),
        images: Vec::new(),
        history: String::new(),
        guide: String::new(),
        target: None, epoch: 0, date: String::new(),
    };
    let sources = sources::Sources::default();
    let approvals = model::approvals::ApprovalHub::deny_all(&request.run_id);
    let (_tx, mut stop) = watch::channel(false);
    let events = Mutex::new(Vec::new());
    let response = tokio::time::timeout(
        Duration::from_secs(160),
        model::reply(&request, None, &sources, &approvals, &mut stop, |event| {
            if event["type"] == "TOOL_CALL_RESULT" && event["isError"] == false {
                events.lock().unwrap().push(event);
            }
        }),
    )
    .await
    .unwrap()
    .unwrap();
    eprintln!("answer {}", response["text"]);
    assert!(!events.lock().unwrap().is_empty());
    assert_eq!(response["action"], "answer");
    let data = sources
        .run(
            Caller::Dashboard,
            "price_history",
            json!({"connection":"yahoo","symbol":"NFLX","days":"60"}),
            "",
            0,
        )
        .await
        .unwrap();
    let answer = response["text"].as_str().unwrap();
    assert!(answer.contains(data["asOf"].as_str().unwrap()));
    for key in ["close", "changePct"] {
        let number = data["quote"][key].as_f64().unwrap().abs();
        assert!(
            answer.contains(&format!("{number:.2}")),
            "answer disagrees with {key} {number}"
        );
    }
}
