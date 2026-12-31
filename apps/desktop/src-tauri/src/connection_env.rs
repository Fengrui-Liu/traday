//! User-managed configuration. Never export file entries into the process environment.
use crate::{model::Result, news::NewsRuntime};
use serde_json::{json, Value};
use std::{collections::HashMap, path::Path};

pub const MCP_PREFIX: &str = "TRADAY_MCP_";
pub type Values = HashMap<String, String>;

fn format_env_value(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b':' | b'/' | b'.' | b'-' | b'_' | b'@' | b'+')
    }) {
        trimmed.to_owned()
    } else {
        format!("'{}'", trimmed.replace('\'', "'\\''"))
    }
}

/// Safely update or remove a single allowlisted data-source key in `connection.env`
/// while preserving all comments and unrelated keys with `0o600` private permissions.
pub fn upsert_key(dir: &Path, key_name: &str, value: Option<&str>) -> Result<()> {
    if !matches!(key_name, "FINNHUB_API_KEY" | "TRADAY_SEC_USER_AGENT") {
        return Err("error.unsupportedDataSource".into());
    }
    let clean = match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => {
            if key_name == "FINNHUB_API_KEY" {
                if !crate::news::valid_api_key(v) {
                    return Err("finnhub.invalidKey".into());
                }
            } else if v.len() > 256 || v.bytes().any(|b| !b.is_ascii_graphic() && b != b' ') {
                return Err("error.secClient".into());
            }
            Some(v)
        }
        None => None,
    };

    let path = dir.join("connection.env");
    if path.exists() && path.is_symlink() {
        return Err("error.file".into());
    }
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return Err("error.envFile".into()),
    };
    let mut lines: Vec<String> = existing
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            if trimmed.starts_with('#') {
                return true;
            }
            let k = trimmed
                .strip_prefix("export ")
                .unwrap_or(trimmed)
                .trim_start()
                .split('=')
                .next()
                .unwrap_or("")
                .trim();
            k != key_name
        })
        .map(str::to_owned)
        .collect();
    if let Some(v) = clean {
        lines.push(format!("{key_name}={}", format_env_value(v)));
    }
    let body = if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    };
    crate::model::cli::write_private_file(&path, body.as_bytes())
}

/// Return masked status for data-source keys without ever exposing raw secrets to WebView.
pub fn data_source_keys_status(dir: &Path, news: &NewsRuntime) -> Result<Value> {
    let finnhub = news.resolve_finnhub_key(dir);
    let file = read_file(dir)?;
    let env_sec = std::env::var("TRADAY_SEC_USER_AGENT")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let file_sec = file
        .get("TRADAY_SEC_USER_AGENT")
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let (sec_source, sec_value) = match (env_sec, file_sec) {
        (Some(v), _) => ("env", v),
        (None, Some(v)) => ("file", v),
        (None, None) => ("", String::new()),
    };
    Ok(json!({
        "finnhub": {
            "configured": finnhub.is_some(),
            "source": finnhub.as_ref().map(|(_, s, _)| s.as_str()).unwrap_or(""),
            "hint": finnhub.as_ref().map(|(_, _, h)| h.as_str()).unwrap_or(""),
        },
        "sec": {
            "configured": !sec_value.is_empty(),
            "source": sec_source,
            "value": sec_value,
        }
    }))
}

pub fn read_file(dir: &Path) -> Result<Values> {
    let path = dir.join("connection.env");
    if path.is_symlink() {
        return Err("error.file".into());
    }
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Values::new()),
        Err(_) => return Err("error.envFile".into()),
    };
    dotenvy::from_read_iter(file)
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| "error.envFile".into())
}

// Only inspect names in the app's namespace. WebView input never selects a variable.
pub fn mcp_names() -> impl Iterator<Item = String> {
    std::env::vars_os().filter_map(|(name, _)| {
        let name = name.into_string().ok()?;
        name.starts_with(MCP_PREFIX).then_some(name)
    })
}

pub fn mcp_token(dir: &Path, url: &reqwest::Url) -> Result<Option<String>> {
    let file = read_file(dir)?;
    let process = mcp_names()
        .filter_map(|key| std::env::var(&key).ok().map(|value| (key, value)))
        .collect();
    match_token(&file, &process, url)
}

fn match_token(file: &Values, process: &Values, url: &reqwest::Url) -> Result<Option<String>> {
    let mut found = None;
    for (key, address) in process
        .iter()
        .chain(file.iter().filter(|(k, _)| !process.contains_key(*k)))
    {
        let Some(name) = key
            .strip_prefix(MCP_PREFIX)
            .and_then(|s| s.strip_suffix("_URL"))
        else {
            continue;
        };
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            || reqwest::Url::parse(address.trim()).as_ref().ok() != Some(url)
        {
            continue;
        }
        let token = format!("{MCP_PREFIX}{name}_TOKEN");
        // A process URL must never redirect the token belonging to a file URL.
        let value = process
            .get(&token)
            .or_else(|| {
                if process.contains_key(key) {
                    None
                } else {
                    file.get(&token)
                }
            })
            .filter(|v| !v.trim().is_empty())
            .ok_or("error.mcpEnv")?;
        if found.is_some() {
            return Err("error.mcpDuplicateEnv".into());
        }
        found = Some(value.clone());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mcp_config_matches_full_url_and_keeps_credential_sources_separate() {
        let url = reqwest::Url::parse("https://example.com/quotes").unwrap();
        let other = reqwest::Url::parse("https://example.com/orders").unwrap();
        let file = Values::from([
            ("TRADAY_MCP_A_URL".into(), url.to_string()),
            ("TRADAY_MCP_A_TOKEN".into(), "original".into()),
            ("TRADAY_API_KEY".into(), "unrelated".into()),
        ]);
        let mut process = Values::new();
        assert_eq!(
            match_token(&file, &process, &url).unwrap().as_deref(),
            Some("original")
        );
        assert!(match_token(&file, &process, &other).unwrap().is_none());
        process.insert("TRADAY_MCP_A_URL".into(), other.to_string());
        assert!(match_token(&file, &process, &other).is_err());
        assert!(match_token(&file, &process, &url).unwrap().is_none());
        process.insert("TRADAY_MCP_A_TOKEN".into(), "override".into());
        assert_eq!(
            match_token(&file, &process, &other).unwrap().as_deref(),
            Some("override")
        );
        process.insert("TRADAY_MCP_B_URL".into(), other.to_string());
        process.insert("TRADAY_MCP_B_TOKEN".into(), "another".into());
        assert_eq!(
            match_token(&file, &process, &other).unwrap_err(),
            "error.mcpDuplicateEnv"
        );
    }

    #[test]
    fn upsert_key_persists_privately_preserves_other_entries_and_masks_secret() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("connection.env"),
            "# keep comment\nTRADAY_API_KEY=sk-keep-me\n",
        )
        .unwrap();

        // Reject unknown keys and newline injection
        assert!(upsert_key(dir.path(), "TRADAY_API_KEY", Some("evil")).is_err());
        assert!(upsert_key(dir.path(), "FINNHUB_API_KEY", Some("bad\nEVIL=1")).is_err());

        // Save Finnhub key and SEC contact
        upsert_key(dir.path(), "FINNHUB_API_KEY", Some("fh_secret_9876")).unwrap();
        upsert_key(dir.path(), "TRADAY_SEC_USER_AGENT", Some("me@example.org")).unwrap();
        let text = std::fs::read_to_string(dir.path().join("connection.env")).unwrap();
        assert!(text.contains("# keep comment"));
        assert!(text.contains("TRADAY_API_KEY=sk-keep-me"));
        assert!(text.contains("FINNHUB_API_KEY=fh_secret_9876"));
        assert!(text.contains("TRADAY_SEC_USER_AGENT=me@example.org"));

        // Status response never leaks raw Finnhub key
        let news = NewsRuntime::default();
        let status = data_source_keys_status(dir.path(), &news).unwrap();
        assert!(!status.to_string().contains("fh_secret_9876"));
        if std::env::var("FINNHUB_API_KEY").is_err() {
            assert_eq!(status["finnhub"]["configured"], true);
            assert_eq!(status["finnhub"]["source"], "file");
            assert!(status["finnhub"]["hint"].as_str().unwrap().contains("9876"));
        }
        if std::env::var("TRADAY_SEC_USER_AGENT").is_err() {
            assert_eq!(status["sec"]["configured"], true);
            assert_eq!(status["sec"]["value"], "me@example.org");
        }

        // Clearing removes only that key and preserves the rest
        upsert_key(dir.path(), "FINNHUB_API_KEY", None).unwrap();
        let after = std::fs::read_to_string(dir.path().join("connection.env")).unwrap();
        assert!(!after.contains("FINNHUB_API_KEY"));
        assert!(after.contains("TRADAY_API_KEY=sk-keep-me"));
        assert!(after.contains("TRADAY_SEC_USER_AGENT=me@example.org"));
    }
}
