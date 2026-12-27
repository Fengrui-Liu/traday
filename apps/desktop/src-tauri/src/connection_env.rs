//! User-managed configuration. Never export file entries into the process environment.
use crate::model::Result;
use std::{collections::HashMap, path::Path};

pub const MCP_PREFIX: &str = "TRADAY_MCP_";
pub type Values = HashMap<String, String>;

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
}
