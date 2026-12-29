//! Shared helpers for local CLI AI providers (Codex, Claude Code, Antigravity):
//! executable discovery, Finder PATH / NO_PROXY sanitization, atomic 0o600 file writes,
//! and persistent chat link management backed by `provider_chats`.
use super::{
    codex::{bind_remote, create_for, forget_for, lookup_remote, rename_for, Scope},
    Request, Result,
};
use crate::{sources::Sources, store::Store};
use std::path::{Path, PathBuf};
use tokio::process::Command;
use uuid::Uuid;

pub fn find_executable(binary: &str, extra_candidates: &[PathBuf]) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let mut candidates = vec![
        home.join(".local/bin").join(binary),
        home.join(".npm-global/bin").join(binary),
        home.join(".bun/bin").join(binary),
        PathBuf::from("/opt/homebrew/bin").join(binary),
        PathBuf::from("/usr/local/bin").join(binary),
    ];
    candidates.extend(extra_candidates.iter().cloned());
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            candidates.push(dir.join(binary));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub fn remove_app_credentials(command: &mut Command) {
    command
        .env_remove("TRADAY_API_KEY")
        .env_remove("TRADAY_SEC_USER_AGENT")
        .env_remove("FINNHUB_API_KEY");
    for name in crate::connection_env::mcp_names() {
        command.env_remove(name);
    }
}

/// Applies common environment hygiene to spawned local CLI tools:
/// - Strips application API keys and CLAUDECODE
/// - Ensures standard macOS CLI bin directories are on `PATH` when launched from Finder
/// - Appends loopback hosts to `NO_PROXY` / `no_proxy` so local MCP bridges bypass proxies
pub fn apply_cli_env(command: &mut Command, cwd: &Path, extra_path_dirs: &[&str]) {
    remove_app_credentials(command);
    command
        .env_remove("CLAUDECODE")
        .current_dir(cwd)
        .kill_on_drop(true);

    let home = std::env::var("HOME").unwrap_or_default();
    let existing = std::env::var("PATH").unwrap_or_default();
    let mut parts: Vec<String> = existing
        .split(':')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let mut extras: Vec<String> = vec![
        format!("{home}/.local/bin"),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        "/usr/bin".into(),
        "/bin".into(),
    ];
    for rel in extra_path_dirs {
        if rel.starts_with('/') {
            extras.push((*rel).to_owned());
        } else if !home.is_empty() {
            extras.push(format!("{home}/{rel}"));
        }
    }
    for extra in extras {
        if extra.starts_with('/') && !parts.iter().any(|p| p == &extra) {
            parts.push(extra);
        }
    }
    command.env("PATH", parts.join(":"));

    let existing_no_proxy = std::env::var("NO_PROXY")
        .or_else(|_| std::env::var("no_proxy"))
        .unwrap_or_default();
    let mut no_proxy: Vec<String> = existing_no_proxy
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    for host in ["127.0.0.1", "localhost", "::1"] {
        if !no_proxy.iter().any(|h| h.eq_ignore_ascii_case(host)) {
            no_proxy.push(host.into());
        }
    }
    let merged = no_proxy.join(",");
    command.env("NO_PROXY", &merged).env("no_proxy", &merged);
}

/// Atomically writes sensitive files (`connection.env`, temporary `mcp.json`) with `0o600`
/// permissions on Unix, rejecting symlinks.
pub fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.exists() && path.is_symlink() {
        return Err("目标配置文件不能是符号链接".into());
    }
    let parent = path.parent().ok_or("无效的配置文件路径")?;
    let tmp = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("traday"),
        Uuid::new_v4()
    ));
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp).map_err(|_| "无法写入临时配置文件")?;
        file.write_all(bytes).map_err(|_| "写入配置文件失败")?;
        file.sync_all().ok();
    }
    std::fs::rename(&tmp, path).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        "保存配置文件失败".to_owned()
    })?;
    Ok(())
}

pub fn ensure_chat_dir(root: &Path, folder: &str) -> Result<PathBuf> {
    let cwd = root.join(folder);
    if cwd.is_symlink() {
        return Err(format!("{folder} 对话目录无效"));
    }
    if !cwd.is_dir() {
        std::fs::create_dir(&cwd).map_err(|_| format!("无法创建 {folder} 对话目录"))?;
    }
    Ok(cwd)
}

pub fn folder(provider: &str) -> Result<&'static str> {
    match provider {
        "claude" => Ok("Claude"),
        "antigravity" => Ok("Antigravity"),
        _ => Err("不支持的对话提供商".into()),
    }
}

/// Shared persistent chat binding handle for CLI providers (Antigravity, Claude Code).
pub struct CliChat {
    provider: &'static str,
    db: Store,
    scope: String,
    id: String,
    pub session: Option<String>,
    pub cwd: PathBuf,
}

impl CliChat {
    pub fn open(
        provider: &'static str,
        db: &Store,
        root: &Path,
        sources: &Sources,
        req: &Request,
        id: Uuid,
    ) -> Result<Self> {
        let scope = Scope::new(req.epoch, req.date.clone(), req.research.enabled()).key(sources)?;
        let id = id.to_string();
        let session = lookup_remote(db, provider, &scope, &id)?;
        let cwd = ensure_chat_dir(root, folder(provider)?)?;
        Ok(Self {
            provider,
            db: db.clone(),
            scope,
            id,
            session,
            cwd,
        })
    }

    pub fn provider(&self) -> &'static str {
        self.provider
    }

    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    pub fn bind(&self, session: &str, default_title: &str) -> Result<()> {
        if session.trim().is_empty() || session.len() > 128 {
            return Err("会话标识无效".into());
        }
        let title: String = default_title.chars().take(60).collect();
        bind_remote(
            &self.db,
            self.provider,
            &self.scope,
            &self.id,
            session,
            Some(&title),
        )
    }
}

pub fn create(provider: &str, db: &Store, key: &str) -> Result<Uuid> {
    create_for(db, provider, key)
}

pub fn forget(provider: &str, db: &Store, key: &str, id: Uuid) -> Result<()> {
    forget_for(db, provider, key, id)
}

pub fn rename(provider: &str, db: &Store, key: &str, id: Uuid, title: String) -> Result<()> {
    rename_for(db, provider, key, id, &title)
}
