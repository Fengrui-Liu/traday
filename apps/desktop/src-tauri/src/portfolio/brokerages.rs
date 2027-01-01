//! Read-only detection of brokerage / portfolio MCP servers and Connectors
//! configured in local AI CLIs (Codex, Claude Code, Antigravity).
//!
//! Security invariants:
//! - Strictly read-only: never modifies user CLI configs or triggers installs.
//! - Never reads, logs, or forwards tokens, API keys, env vars, or auth headers to WebView.
//! - Filters out non-brokerage MCP servers so only investment / portfolio integrations surface.
use crate::model::{antigravity, claude, cli, codex, Result};
use codex::executable as codex_executable;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::process::Command;

const PROBE_TIMEOUT: Duration = Duration::from_secs(12);
const CLAUDE_PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const LOOPBACK_TIMEOUT: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum BrokerageStatus {
    Connected,
    NeedsAuth,
    Configured,
    Error,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum BrokerageConnectionType {
    Mcp,
    Connector,
    Plugin,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum BrokerageDetailKind {
    ReadyTools,
    ConnectorAuthorized,
    ClaudeConnected,
    OauthRequired,
    ClaudeAuthRequired,
    ClaudeFailed,
    LoopbackOnline,
    LoopbackOffline,
    ConfigUnverified,
    UpstreamError,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct CliBrokeragesSnapshot {
    pub checked_at: u64,
    pub codex: CliBrokerageReport,
    pub claude: CliBrokerageReport,
    pub antigravity: CliBrokerageReport,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct CliBrokerageReport {
    pub installed: bool,
    pub source: &'static str,
    pub items: Vec<DetectedBrokerage>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields)]
pub struct DetectedBrokerage {
    pub broker_id: String,
    pub server_name: String,
    pub connection_type: BrokerageConnectionType,
    pub status: BrokerageStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_kind: Option<BrokerageDetailKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transport_hint: Option<String>,
    /// Raw upstream error text when detail_kind == Some(BrokerageDetailKind::UpstreamError).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_command: Option<String>,
}

impl DetectedBrokerage {
    fn new(
        broker_id: String,
        server_name: String,
        connection_type: BrokerageConnectionType,
        status: BrokerageStatus,
    ) -> Self {
        Self {
            broker_id,
            server_name,
            connection_type,
            status,
            tool_count: None,
            detail_kind: None,
            port: None,
            transport_hint: None,
            detail: None,
            auth_url: None,
            login_command: None,
        }
    }
}

#[derive(Debug, Clone)]
struct LocalMcpEntry {
    name: String,
    transport_hint: String,
    loopback_port: Option<u16>,
}

impl LocalMcpEntry {
    fn from_transport(name: String, url: Option<&str>, cmd: Option<&str>, args: &[String]) -> Self {
        let loopback_port = url.and_then(extract_loopback_port);
        let transport_hint = if let Some(u) = url {
            sanitize_url_display(u)
        } else if let Some(c) = cmd {
            sanitize_command_display(c, args)
        } else {
            String::new()
        };
        Self {
            name,
            transport_hint,
            loopback_port,
        }
    }
}

pub async fn detect_all() -> Result<Value> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let (codex_rep, claude_rep, agy_rep) = tokio::join!(
        detect_codex(home.as_deref()),
        detect_claude(home.as_deref()),
        detect_antigravity(home.as_deref()),
    );
    let checked_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Ok(json!(CliBrokeragesSnapshot {
        checked_at,
        codex: codex_rep,
        claude: claude_rep,
        antigravity: agy_rep,
    }))
}

pub fn classify_brokerage(name: &str, hint: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("traday") {
        return None;
    }
    let hay = format!(
        "{} {}",
        trimmed.to_ascii_lowercase(),
        hint.to_ascii_lowercase()
    );
    let known: &[(&str, &[&str])] = &[
        (
            "ibkr",
            &[
                "ibkr",
                "interactive-brokers",
                "interactive_brokers",
                "interactive brokers",
                "interactivebrokers",
                "ib-gateway",
                "ib_gateway",
                "ibgateway",
                "ib-mcp",
                "ib_mcp",
                "tws-mcp",
                "tws_mcp",
            ],
        ),
        (
            "futu",
            &["futu", "moomoo", "futunn", "opend-mcp", "opend_mcp"],
        ),
        ("robinhood", &["robinhood"]),
        ("longbridge", &["longbridge", "longport"]),
        ("alpaca", &["alpaca"]),
        ("schwab", &["schwab"]),
        (
            "tiger",
            &[
                "tiger-brokers",
                "tiger_brokers",
                "tigerbrokers",
                "tiger-open",
                "tiger_open",
                "tigeropen",
                "tigerfintech",
                "itiger",
            ],
        ),
        (
            "public",
            &[
                "public.com",
                "public-com",
                "public_com",
                "public-mcp",
                "public_mcp",
                "publicdotcom",
                "public_dot_com",
            ],
        ),
    ];
    for (id, needles) in known {
        if needles.iter().any(|n| hay.contains(n)) {
            return Some((*id).to_owned());
        }
    }
    let generic_broker_needles = [
        "webull",
        "fidelity",
        "etrade",
        "e-trade",
        "tradier",
        "tastytrade",
        "saxo",
        "degiro",
        "trading212",
        "trading-212",
        "xtquant",
        "qmt",
        "xueqiu",
        "eastmoney",
        "brokerage",
        "broker-mcp",
        "broker_mcp",
        "portfolio-mcp",
        "portfolio_mcp",
    ];
    if generic_broker_needles.iter().any(|n| hay.contains(n)) {
        return Some(format!("custom:{trimmed}"));
    }
    None
}

fn safe_https_url(raw: Option<&str>) -> Option<String> {
    let url = raw?.trim();
    if url.starts_with("https://") && url.len() <= 1024 {
        Some(url.to_owned())
    } else {
        None
    }
}

fn safe_cli_identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn extract_loopback_port(url: &str) -> Option<u16> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let host = parsed.host_str()?;
    if matches!(host, "127.0.0.1" | "localhost" | "::1") {
        parsed.port_or_known_default()
    } else {
        None
    }
}

fn sanitize_url_display(url: &str) -> String {
    if let Ok(parsed) = reqwest::Url::parse(url) {
        if let Some(host) = parsed.host_str() {
            return match parsed.port() {
                Some(p) => format!("{host}:{p}"),
                None => host.to_owned(),
            };
        }
    }
    "http".into()
}

fn sanitize_command_display(cmd: &str, args: &[String]) -> String {
    let bin = Path::new(cmd)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(cmd);
    let pkg = args
        .iter()
        .find(|a| !a.starts_with('-') && !a.contains('='))
        .map(String::as_str);
    match pkg {
        Some(p) => format!("{bin} {p}"),
        None => bin.to_owned(),
    }
}

#[derive(serde::Deserialize, Default)]
struct CodexTomlConfig {
    #[serde(default)]
    mcp_servers: BTreeMap<String, CodexTomlMcpServer>,
}

fn default_true() -> bool {
    true
}

#[derive(serde::Deserialize)]
struct CodexTomlMcpServer {
    url: Option<String>,
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default = "default_true")]
    enabled: bool,
}

/// Parses `[mcp_servers.<name>]` tables from `~/.codex/config.toml` via the `toml` crate.
/// Secret sub-tables (`env`, `http_headers`, `bearer_token_env_var`) are intentionally omitted
/// from the schema so secret values are discarded during deserialization.
fn parse_codex_toml_mcp_servers(raw: &str) -> Vec<LocalMcpEntry> {
    let Ok(cfg) = toml::from_str::<CodexTomlConfig>(raw) else {
        return Vec::new();
    };
    cfg.mcp_servers
        .into_iter()
        .filter(|(_, srv)| srv.enabled)
        .map(|(name, srv)| {
            LocalMcpEntry::from_transport(
                name,
                srv.url.as_deref(),
                srv.command.as_deref(),
                &srv.args,
            )
        })
        .collect()
}

fn extract_tool_names(tools: &Value) -> Vec<String> {
    if let Some(map) = tools.as_object() {
        map.keys().cloned().collect()
    } else if let Some(arr) = tools.as_array() {
        arr.iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect()
    } else {
        Vec::new()
    }
}

fn classify_rpc_status(
    auth_lower: &str,
    upstream_err: Option<&str>,
    tool_count: Option<usize>,
    always_connected_when_no_error: bool,
) -> (BrokerageStatus, Option<BrokerageDetailKind>, Option<String>) {
    use BrokerageDetailKind::*;
    use BrokerageStatus::*;
    let needs_auth = auth_lower.contains("not_logged_in")
        || auth_lower.contains("notloggedin")
        || auth_lower.contains("needs_auth")
        || auth_lower.contains("unauthenticated");
    if needs_auth {
        return (NeedsAuth, Some(OauthRequired), None);
    }
    if let Some(err) = upstream_err {
        return (
            Error,
            Some(UpstreamError),
            Some(err.chars().take(120).collect()),
        );
    }
    let has_tools = tool_count.is_some_and(|c| c > 0);
    if always_connected_when_no_error {
        return (
            Connected,
            Some(if has_tools {
                ReadyTools
            } else {
                ConnectorAuthorized
            }),
            None,
        );
    }
    if has_tools
        || matches!(
            auth_lower,
            "oauth" | "bearertoken" | "bearer_token" | "unsupported"
        )
    {
        return (Connected, has_tools.then_some(ReadyTools), None);
    }
    (Configured, Some(ConfigUnverified), None)
}

fn parse_codex_rpc_brokerages(
    mcp_list: Option<&Value>,
    app_list: Option<&Value>,
) -> Vec<DetectedBrokerage> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Some(data) =
        mcp_list.and_then(|v| v["data"].as_array().or_else(|| v["servers"].as_array()))
    {
        for srv in data {
            let Some(name) = srv["name"].as_str() else {
                continue;
            };
            let tool_list = extract_tool_names(&srv["tools"]);
            let auth_lower = srv["authStatus"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let upstream_err = srv["error"].as_str().filter(|s| !s.trim().is_empty());
            let auth_url = safe_https_url(srv["authUrl"].as_str());

            // Codex aggregates all connected ChatGPT/Codex Connectors inside the built-in
            // `codex_apps` MCP server using `<connector_slug>.<tool_name>` keys (e.g.
            // `interactive_brokers_ibkr.get_account_positions`). Split by connector namespace
            // so every connected brokerage Connector surfaces cleanly in ~2s without hitting
            // the slow full App Store `app/list` directory endpoint.
            if name == "codex_apps" {
                let mut by_namespace: BTreeMap<String, usize> = BTreeMap::new();
                for tool_name in &tool_list {
                    if let Some((ns, _)) = tool_name.split_once('.') {
                        if !ns.is_empty() {
                            *by_namespace.entry(ns.to_owned()).or_insert(0) += 1;
                        }
                    }
                }
                for (ns, count) in by_namespace {
                    let Some(broker_id) = classify_brokerage(&ns, "") else {
                        continue;
                    };
                    if !seen.insert((broker_id.clone(), ns.clone())) {
                        continue;
                    }
                    let tool_count = (count > 0).then_some(count);
                    let (status, detail_kind, detail) =
                        classify_rpc_status(&auth_lower, upstream_err, tool_count, true);
                    let mut item = DetectedBrokerage::new(
                        broker_id,
                        ns,
                        BrokerageConnectionType::Connector,
                        status,
                    );
                    item.tool_count = tool_count;
                    item.detail_kind = detail_kind;
                    item.detail = detail;
                    item.auth_url = auth_url.clone();
                    out.push(item);
                }
                continue;
            }

            let tool_names = tool_list.join(" ");
            let Some(broker_id) = classify_brokerage(name, &tool_names) else {
                continue;
            };
            let tool_count = (!tool_list.is_empty()).then_some(tool_list.len());
            let (status, detail_kind, detail) =
                classify_rpc_status(&auth_lower, upstream_err, tool_count, false);
            seen.insert((broker_id.clone(), name.to_owned()));
            let mut item = DetectedBrokerage::new(
                broker_id,
                name.to_owned(),
                BrokerageConnectionType::Mcp,
                status,
            );
            item.tool_count = tool_count;
            item.detail_kind = detail_kind;
            item.detail = detail;
            item.auth_url = auth_url;
            out.push(item);
        }
    }

    if let Some(apps) = app_list.and_then(|v| v["data"].as_array().or_else(|| v["apps"].as_array()))
    {
        for app in apps {
            // Note: Codex's App Store directory marks unconnected catalog apps with
            // `isEnabled: true, isAccessible: false`. Only treat `isAccessible: true`
            // as actually connected in the user's account.
            if !app["isAccessible"].as_bool().unwrap_or(false) {
                continue;
            }
            let name = app["name"]
                .as_str()
                .or_else(|| app["title"].as_str())
                .or_else(|| app["id"].as_str())
                .unwrap_or_default();
            let desc = app["description"].as_str().unwrap_or_default();
            let id_str = app["id"].as_str().unwrap_or_default();
            let Some(broker_id) = classify_brokerage(name, &format!("{id_str} {desc}")) else {
                continue;
            };
            if out.iter().any(|i| i.broker_id == broker_id)
                || !seen.insert((broker_id.clone(), name.to_owned()))
            {
                continue;
            }
            let mut item = DetectedBrokerage::new(
                broker_id,
                name.to_owned(),
                BrokerageConnectionType::Connector,
                BrokerageStatus::Connected,
            );
            item.detail_kind = Some(BrokerageDetailKind::ConnectorAuthorized);
            item.auth_url = safe_https_url(
                app["installUrl"]
                    .as_str()
                    .or_else(|| app["authUrl"].as_str()),
            );
            out.push(item);
        }
    }
    out
}

async fn merge_config_entries(
    items: &mut Vec<DetectedBrokerage>,
    entries: Vec<(LocalMcpEntry, BrokerageConnectionType)>,
) {
    for (entry, connection_type) in entries {
        let Some(broker_id) = classify_brokerage(&entry.name, &entry.transport_hint) else {
            continue;
        };
        if items
            .iter()
            .any(|i| i.broker_id == broker_id || i.server_name == entry.name)
        {
            continue;
        }
        let (status, detail_kind, port, transport_hint) =
            probe_loopback_or_configured(&entry).await;
        let mut item = DetectedBrokerage::new(broker_id, entry.name, connection_type, status);
        item.detail_kind = detail_kind;
        item.port = port;
        item.transport_hint = transport_hint;
        items.push(item);
    }
}

async fn detect_codex(home: Option<&Path>) -> CliBrokerageReport {
    let installed = codex_executable().is_some();
    let config_entries = home
        .map(|h| h.join(".codex/config.toml"))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|raw| parse_codex_toml_mcp_servers(&raw))
        .unwrap_or_default();

    let mut items = Vec::new();
    let mut used_rpc = false;
    if installed {
        let probe = async {
            let mut rpc = codex::Rpc::open().await?;
            let mut all_servers: Vec<Value> = Vec::new();
            let mut cursor: Option<String> = None;
            let mut got_page = false;
            for _ in 0..4 {
                let mut params = json!({"detail": "toolsAndAuthOnly", "limit": 100});
                if let Some(ref c) = cursor {
                    params["cursor"] = Value::String(c.clone());
                }
                let Ok(resp) = rpc.request("mcpServerStatus/list", params).await else {
                    break;
                };
                got_page = true;
                if let Some(arr) = resp["data"]
                    .as_array()
                    .or_else(|| resp["servers"].as_array())
                {
                    all_servers.extend(arr.iter().cloned());
                }
                cursor = resp["nextCursor"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                if cursor.is_none() {
                    break;
                }
            }
            rpc.finish().await;
            Ok::<_, String>((got_page, json!({"data": all_servers})))
        };
        if let Ok(Ok((got_page, mcp_list))) = tokio::time::timeout(PROBE_TIMEOUT, probe).await {
            used_rpc = got_page;
            items = parse_codex_rpc_brokerages(Some(&mcp_list), None);
        }
    }

    merge_config_entries(
        &mut items,
        config_entries
            .into_iter()
            .map(|e| (e, BrokerageConnectionType::Mcp))
            .collect(),
    )
    .await;

    CliBrokerageReport {
        installed,
        source: if !installed {
            "not_installed"
        } else if used_rpc {
            "rpc+config"
        } else {
            "config"
        },
        items,
    }
}

fn collect_json_mcp_servers(obj: &Value, out: &mut Vec<LocalMcpEntry>) {
    let Some(map) = obj.as_object() else {
        return;
    };
    for (name, cfg) in map {
        if cfg["disabled"].as_bool() == Some(true) || cfg["enabled"].as_bool() == Some(false) {
            continue;
        }
        let url = cfg["url"]
            .as_str()
            .or_else(|| cfg["serverUrl"].as_str())
            .or_else(|| cfg["httpUrl"].as_str());
        let cmd = cfg["command"].as_str();
        let args: Vec<String> = cfg["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        out.push(LocalMcpEntry::from_transport(name.clone(), url, cmd, &args));
    }
}

fn read_claude_config_entries(home: Option<&Path>) -> Vec<LocalMcpEntry> {
    let Some(h) = home else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(h.join(".claude.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            collect_json_mcp_servers(&v["mcpServers"], &mut entries);
            if let Some(projects) = v["projects"].as_object() {
                for proj in projects.values() {
                    collect_json_mcp_servers(&proj["mcpServers"], &mut entries);
                }
            }
        }
    }
    if let Ok(raw) = std::fs::read_to_string(h.join(".claude/settings.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            collect_json_mcp_servers(&v["mcpServers"], &mut entries);
        }
    }
    entries
}

/// Parses `claude mcp list` output lines such as:
/// `ibkr-mcp: uvx ibkr-mcp-server - ✓ Connected`
/// `longbridge: https://... - ! Needs authentication`
/// `futu: http://127.0.0.1:8000/mcp - ✗ Failed to connect`
fn parse_claude_mcp_list(stdout: &str) -> Vec<DetectedBrokerage> {
    let mut out = Vec::new();
    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with("Checking")
            || line.starts_with("No MCP")
            || !line.contains(':')
        {
            continue;
        }
        let Some((name_part, rest)) = line.split_once(':') else {
            continue;
        };
        let server_name = name_part.trim();
        if server_name.is_empty() || server_name.contains(' ') {
            continue;
        }
        let (target_part, status_part) = rest
            .rsplit_once(" - ")
            .map(|(l, r)| (l.trim(), r.trim()))
            .unwrap_or((rest.trim(), ""));
        let Some(broker_id) = classify_brokerage(server_name, target_part) else {
            continue;
        };
        use BrokerageDetailKind::*;
        use BrokerageStatus::*;
        let lower_status = status_part.to_ascii_lowercase();
        let (status, detail_kind, login_command) = if lower_status.contains("need")
            && lower_status.contains("auth")
            || lower_status.contains("login")
            || lower_status.contains("unauthorized")
        {
            let cmd =
                safe_cli_identifier(server_name).then(|| format!("claude mcp login {server_name}"));
            (NeedsAuth, Some(ClaudeAuthRequired), cmd)
        } else if lower_status.contains("connected") || status_part.contains('✓') {
            (Connected, Some(ClaudeConnected), None)
        } else if lower_status.contains("fail")
            || lower_status.contains("error")
            || status_part.contains('✗')
        {
            (Error, Some(ClaudeFailed), None)
        } else {
            (Configured, Some(ConfigUnverified), None)
        };
        let mut item = DetectedBrokerage::new(
            broker_id,
            server_name.to_owned(),
            BrokerageConnectionType::Mcp,
            status,
        );
        item.detail_kind = detail_kind;
        item.login_command = login_command;
        out.push(item);
    }
    out
}

async fn detect_claude(home: Option<&Path>) -> CliBrokerageReport {
    let exe = claude::executable();
    let installed = exe.is_some();
    let config_entries = read_claude_config_entries(home);

    let mut items = Vec::new();
    let mut used_cli = false;
    if let Some(exe) = exe {
        let cwd = std::env::temp_dir();
        let mut cmd = Command::new(&exe);
        cli::apply_cli_env(&mut cmd, &cwd, &[".claude/local"]);
        cmd.arg("mcp")
            .arg("list")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Ok(Ok(output)) = tokio::time::timeout(CLAUDE_PROBE_TIMEOUT, cmd.output()).await {
            if output.status.success() {
                used_cli = true;
                let text = String::from_utf8_lossy(&output.stdout);
                items = parse_claude_mcp_list(&text);
            }
        }
    }

    merge_config_entries(
        &mut items,
        config_entries
            .into_iter()
            .map(|e| (e, BrokerageConnectionType::Mcp))
            .collect(),
    )
    .await;

    CliBrokerageReport {
        installed,
        source: if !installed {
            "not_installed"
        } else if used_cli {
            "cli+config"
        } else {
            "config"
        },
        items,
    }
}

fn read_antigravity_config_entries(
    home: Option<&Path>,
) -> Vec<(LocalMcpEntry, BrokerageConnectionType)> {
    let Some(h) = home else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut direct = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(h.join(".gemini/antigravity/mcp_config.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            collect_json_mcp_servers(&v["mcpServers"], &mut direct);
        }
    }
    for e in direct {
        out.push((e, BrokerageConnectionType::Mcp));
    }

    let plugins_dir = h.join(".gemini/config/plugins");
    if let Ok(entries) = std::fs::read_dir(&plugins_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let mcp_file = p.join(".mcp.json");
            let alt_file = p.join("mcp.json");
            let raw =
                std::fs::read_to_string(&mcp_file).or_else(|_| std::fs::read_to_string(&alt_file));
            if let Ok(text) = raw {
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    let mut plugin_mcps = Vec::new();
                    collect_json_mcp_servers(&v["mcpServers"], &mut plugin_mcps);
                    for e in plugin_mcps {
                        out.push((e, BrokerageConnectionType::Plugin));
                    }
                }
            }
        }
    }
    out
}

async fn probe_loopback_or_configured(
    entry: &LocalMcpEntry,
) -> (
    BrokerageStatus,
    Option<BrokerageDetailKind>,
    Option<u16>,
    Option<String>,
) {
    use BrokerageDetailKind::*;
    use BrokerageStatus::*;
    let hint = (!entry.transport_hint.is_empty()).then(|| entry.transport_hint.clone());
    if let Some(port) = entry.loopback_port {
        let addr = format!("127.0.0.1:{port}");
        return match tokio::time::timeout(LOOPBACK_TIMEOUT, tokio::net::TcpStream::connect(&addr))
            .await
        {
            Ok(Ok(_)) => (Connected, Some(LoopbackOnline), Some(port), hint),
            _ => (Error, Some(LoopbackOffline), Some(port), hint),
        };
    }
    (Configured, Some(ConfigUnverified), None, hint)
}

async fn detect_antigravity(home: Option<&Path>) -> CliBrokerageReport {
    let installed = antigravity::executable().is_some();
    let entries = read_antigravity_config_entries(home);
    let mut items = Vec::new();
    merge_config_entries(&mut items, entries).await;

    CliBrokerageReport {
        installed,
        source: if installed { "config" } else { "not_installed" },
        items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brokerage_classifier_filters_coding_mcps_and_matches_brokers() {
        assert_eq!(classify_brokerage("ibkr", ""), Some("ibkr".into()));
        assert_eq!(
            classify_brokerage("my-server", "uvx futu-opend-mcp"),
            Some("futu".into())
        );
        assert_eq!(
            classify_brokerage("Robinhood", ""),
            Some("robinhood".into())
        );
        assert_eq!(
            classify_brokerage("longport-mcp", ""),
            Some("longbridge".into())
        );
        assert_eq!(
            classify_brokerage("alpaca-mcp-server", ""),
            Some("alpaca".into())
        );
        assert_eq!(classify_brokerage("schwab", ""), Some("schwab".into()));
        assert_eq!(classify_brokerage("tiger-open", ""), Some("tiger".into()));
        assert_eq!(
            classify_brokerage("public-mcp", "https://api.public.com/mcp"),
            Some("public".into())
        );
        // Generic brokerage catch-all
        assert_eq!(
            classify_brokerage("webull-holdings", ""),
            Some("custom:webull-holdings".into())
        );
        // Non-brokerage MCPs must be excluded
        assert_eq!(classify_brokerage("github", ""), None);
        assert_eq!(classify_brokerage("notion", ""), None);
        assert_eq!(classify_brokerage("playwright", ""), None);
        assert_eq!(classify_brokerage("traday", ""), None);
        // Plain "public" without brokerage domain/qualifier must NOT false-positive
        assert_eq!(classify_brokerage("public-docs", ""), None);
    }

    #[test]
    fn codex_toml_parser_extracts_mcps_and_ignores_secret_subtables() {
        let raw = r#"
model = "gpt-5"

[mcp_servers.ibkr]
command = "uvx"
args = [
  "--from",
  "ibkr-mcp-server", # inline comment
  "ibkr-mcp",
]

[mcp_servers.ibkr.env]
IBKR_PASSWORD = "super-secret-value"

[mcp_servers."futu-opend"]
url = "http://127.0.0.1:8787/mcp" # loopback MCP

[mcp_servers.disabled_broker]
url = "https://alpaca.markets/mcp"
enabled = false

[mcp_servers.github]
url = "https://api.githubcopilot.com/mcp/"
"#;
        let entries = parse_codex_toml_mcp_servers(raw);
        assert_eq!(entries.len(), 3);
        let ibkr = entries.iter().find(|e| e.name == "ibkr").unwrap();
        assert_eq!(ibkr.transport_hint, "uvx ibkr-mcp-server");
        assert!(!ibkr.transport_hint.contains("super-secret"));
        let futu = entries.iter().find(|e| e.name == "futu-opend").unwrap();
        assert_eq!(futu.loopback_port, Some(8787));
        assert!(entries.iter().all(|e| e.name != "disabled_broker"));
    }

    #[test]
    fn codex_rpc_parser_maps_codex_apps_connectors_mcps_and_ignores_directory_apps() {
        let mcp = json!({
            "data": [
                {
                    "name": "codex_apps",
                    "authStatus": "bearerToken",
                    "tools": {
                        "interactive_brokers_ibkr.get_account_positions": {},
                        "interactive_brokers_ibkr.get_account_balances": {},
                        "interactive_brokers_ibkr.get_account_summary": {},
                        "github.list_prs": {},
                        "apple_music.search": {},
                        "finances.get_linked_accounts": {}
                    }
                },
                {"name": "futu", "authStatus": "oAuth", "tools": {"get_positions": {}, "get_cash": {}}},
                {"name": "github", "authStatus": "oAuth", "tools": {"list_prs": {}}}
            ]
        });
        let apps = json!({
            "data": [
                // Unconnected App Store directory entries have isEnabled=true, isAccessible=false
                {"id": "connector_robinhood", "name": "Robinhood", "isEnabled": true, "isAccessible": false, "installUrl": "https://chatgpt.com/apps/robinhood"},
                {"id": "connector_alpaca", "name": "Alpaca", "isEnabled": true, "isAccessible": true, "installUrl": "https://chatgpt.com/apps/alpaca"},
                {"id": "connector_notion", "name": "Notion", "isEnabled": true, "isAccessible": true}
            ]
        });
        let items = parse_codex_rpc_brokerages(Some(&mcp), Some(&apps));
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].broker_id, "ibkr");
        assert_eq!(items[0].server_name, "interactive_brokers_ibkr");
        assert_eq!(items[0].connection_type, BrokerageConnectionType::Connector);
        assert_eq!(items[0].status, BrokerageStatus::Connected);
        assert_eq!(items[0].tool_count, Some(3));
        assert_eq!(items[0].detail_kind, Some(BrokerageDetailKind::ReadyTools));

        assert_eq!(items[1].broker_id, "futu");
        assert_eq!(items[1].connection_type, BrokerageConnectionType::Mcp);
        assert_eq!(items[1].status, BrokerageStatus::Connected);
        assert_eq!(items[1].tool_count, Some(2));

        assert_eq!(items[2].broker_id, "alpaca");
        assert_eq!(items[2].connection_type, BrokerageConnectionType::Connector);
        assert_eq!(items[2].status, BrokerageStatus::Connected);
        assert_eq!(
            items[2].auth_url.as_deref(),
            Some("https://chatgpt.com/apps/alpaca")
        );
    }

    #[test]
    fn claude_mcp_list_parser_handles_connected_needs_auth_and_errors() {
        let sample = "\
Checking MCP server health...\n\
ibkr: uvx ibkr-mcp-server - ✓ Connected\n\
longbridge: https://mcp.longbridge.com/mcp - ! Needs authentication\n\
futu: http://127.0.0.1:8787/mcp - ✗ Failed to connect\n\
github: https://api.githubcopilot.com/mcp/ - ✓ Connected\n";
        let items = parse_claude_mcp_list(sample);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].broker_id, "ibkr");
        assert_eq!(items[0].status, BrokerageStatus::Connected);
        assert_eq!(items[1].broker_id, "longbridge");
        assert_eq!(items[1].status, BrokerageStatus::NeedsAuth);
        assert_eq!(
            items[1].login_command.as_deref(),
            Some("claude mcp login longbridge")
        );
        assert_eq!(items[2].broker_id, "futu");
        assert_eq!(items[2].status, BrokerageStatus::Error);
    }

    #[tokio::test]
    #[ignore = "live local CLI brokerage detection smoke check"]
    async fn live_detect_all_prints_snapshot() {
        let snap = detect_all().await.expect("detect_all should succeed");
        println!("{}", serde_json::to_string_pretty(&snap).unwrap());
    }
}
