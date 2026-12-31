//! Shared helpers for local CLI AI providers (Codex, Claude Code, Antigravity):
//! executable discovery, Finder PATH / NO_PROXY sanitization, atomic 0o600 file writes,
//! and persistent chat link management backed by `provider_chats`.
use super::{
    chat_links::{bind_remote, create_for, forget_for, lookup_remote, rename_for, Scope},
    Provider, Request, Result,
};
use crate::{sources::Sources, store::Store};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, ChildStderr, ChildStdin, Command},
};
use uuid::Uuid;

/// Shared per-turn idle timeout across local CLI and streaming HTTP providers.
pub const TURN_IDLE: Duration = Duration::from_secs(180);

pub fn i18n_err(key: &str, params: Value) -> String {
    json!({"key": key, "params": params}).to_string()
}

pub fn cli_unavailable_err(cli: &str) -> String {
    i18n_err("error.cliConversationUnavailable", json!({"cli": cli}))
}

pub fn cli_not_installed_err(cli: &str, cmd: &str) -> String {
    i18n_err("error.cliInstallLogin", json!({"cli": cli, "cmd": cmd}))
}

pub fn cli_login_hint_err(cmd: &str) -> String {
    i18n_err("error.cliLoginHint", json!({"cmd": cmd}))
}

pub fn cli_exited_err(cli: &str, stderr_tail: &StderrTail) -> String {
    match stderr_tail.hint() {
        Some(detail) => i18n_err(
            "error.cliExitedDetail",
            json!({"cli": cli, "detail": detail}),
        ),
        None => i18n_err("error.cliExited", json!({"cli": cli})),
    }
}

pub fn cli_rpc_timeout_err(cli: &str, method: &str, stderr_tail: &StderrTail) -> String {
    match stderr_tail.hint() {
        Some(detail) => i18n_err(
            "error.cliRpcTimeoutDetail",
            json!({"cli": cli, "method": method, "detail": detail}),
        ),
        None => i18n_err("error.cliRpcTimeout", json!({"cli": cli, "method": method})),
    }
}

/// Lifecycle RPCs (session/thread start, resume, load) may cold-start local MCP servers
/// or scan large CLI state databases, so they get a wider 120s window than metadata RPCs.
pub fn rpc_timeout(method: &str) -> Duration {
    match method {
        "thread/start" | "thread/resume" | "turn/start" | "session/new" | "session/resume"
        | "session/load" => Duration::from_secs(120),
        _ => Duration::from_secs(60),
    }
}

/// Rolling tail of a child CLI process's `stderr` for actionable timeout diagnostics.
#[derive(Clone, Default)]
pub struct StderrTail(Arc<Mutex<VecDeque<String>>>);

impl StderrTail {
    pub fn spawn(stderr: Option<ChildStderr>) -> Self {
        let tail = Arc::new(Mutex::new(VecDeque::with_capacity(8)));
        if let Some(stderr) = stderr {
            let store = tail.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let mut buf = store.lock().unwrap();
                    if buf.len() >= 8 {
                        buf.pop_front();
                    }
                    buf.push_back(trimmed.chars().take(240).collect());
                }
            });
        }
        Self(tail)
    }

    #[cfg(test)]
    pub fn from_lines<I, S>(lines: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut buf = VecDeque::with_capacity(8);
        for line in lines {
            let s = line.into();
            let trimmed = s.trim();
            if trimmed.is_empty() {
                continue;
            }
            if buf.len() >= 8 {
                buf.pop_front();
            }
            buf.push_back(trimmed.chars().take(240).collect());
        }
        Self(Arc::new(Mutex::new(buf)))
    }

    /// Returns the most recent diagnostic line, skipping noisy loopback MCP reconnect errors
    /// when another real error line exists.
    pub fn hint(&self) -> Option<String> {
        let buf = self.0.lock().ok()?;
        buf.iter()
            .rev()
            .find(|line| !line.contains("http://127.0.0.1:") && !line.contains("http://localhost:"))
            .or_else(|| buf.back())
            .cloned()
    }
}

/// Closes a CLI child's stdin cleanly so it can flush state and relinquish locks before exit.
pub async fn finish_child(stdin: ChildStdin, mut child: Child) {
    drop(stdin);
    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
}

/// Resolves a persisted chat's remote CLI session/thread ID for `read`/`rename`:
/// - `Ok(Some(id))` -> bound remote conversation
/// - `Ok(None)` -> unbound local draft in the same scope (e.g. cancelled before first turn finished)
/// - `Err(unavailable)` -> deleted chat or mismatched scope
pub fn resolve_remote_for_read(
    db: &Store,
    provider: &str,
    key: &str,
    id: Uuid,
    unavailable: &str,
) -> Result<Option<String>> {
    lookup_remote(db, provider, key, &id.to_string()).map_err(|_| unavailable.into())
}

const CLI_SYS_DIRS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];

pub fn find_executable(binary: &str, extra_candidates: &[PathBuf]) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let mut candidates = vec![
        home.join(".local/bin").join(binary),
        home.join(".npm-global/bin").join(binary),
        home.join(".bun/bin").join(binary),
    ];
    for dir in CLI_SYS_DIRS {
        candidates.push(PathBuf::from(dir).join(binary));
    }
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
    let mut extras: Vec<String> = vec![format!("{home}/.local/bin")];
    extras.extend(CLI_SYS_DIRS.iter().map(|&d| d.to_owned()));
    extras.extend(["/usr/bin".to_owned(), "/bin".to_owned()]);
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
        return Err("error.configSymlink".into());
    }
    let parent = path.parent().ok_or("error.configPathInvalid")?;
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
        let mut file = opts.open(&tmp).map_err(|_| "error.configWriteFailed")?;
        file.write_all(bytes)
            .map_err(|_| "error.configWriteFailed")?;
        file.sync_all().ok();
    }
    std::fs::rename(&tmp, path).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        "error.configWriteFailed".to_owned()
    })?;
    Ok(())
}

pub fn ensure_chat_dir(root: &Path, folder: &str) -> Result<PathBuf> {
    let cwd = root.join(folder);
    if cwd.is_symlink() {
        return Err(i18n_err(
            "error.cliChatDirInvalid",
            json!({"folder": folder}),
        ));
    }
    if !cwd.is_dir() {
        std::fs::create_dir(&cwd)
            .map_err(|_| i18n_err("error.cliChatDirCreateFailed", json!({"folder": folder})))?;
    }
    Ok(cwd)
}

pub fn folder(provider: Provider) -> Result<&'static str> {
    match provider {
        Provider::Claude => Ok("Claude"),
        Provider::Antigravity => Ok("Antigravity"),
        Provider::Codex | Provider::Http => Err("error.unsupportedCliProvider".into()),
    }
}

/// Shared persistent chat binding handle for CLI providers (Antigravity, Claude Code).
pub struct CliChat {
    provider: Provider,
    db: Store,
    scope: String,
    id: String,
    pub session: Option<String>,
    pub cwd: PathBuf,
}

impl CliChat {
    pub fn open(
        provider: Provider,
        db: &Store,
        root: &Path,
        sources: &Sources,
        req: &Request,
        id: Uuid,
    ) -> Result<Self> {
        let scope = Scope::new(req.epoch, req.date.clone(), req.research.enabled()).key(sources)?;
        let id = id.to_string();
        let session = lookup_remote(db, provider.as_str(), &scope, &id)?;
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

    pub fn provider(&self) -> Provider {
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
            return Err("error.cliInvalidSessionId".into());
        }
        let title: String = default_title.chars().take(60).collect();
        bind_remote(
            &self.db,
            self.provider.as_str(),
            &self.scope,
            &self.id,
            session,
            Some(&title),
        )
    }

    /// Binds `session` once after the first turn completes cleanly, normalizing whitespace for the title.
    pub fn bind_if_unbound(&self, session: &str, question: &str) -> Result<()> {
        if self.session.is_some() {
            return Ok(());
        }
        let title = question.split_whitespace().collect::<Vec<_>>().join(" ");
        self.bind(session, &title)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stderr_tail_filters_localhost_noise_and_caps_buffer() {
        let tail = StderrTail::from_lines([
            "sqlite lock timeout on state_5.sqlite",
            "ERROR rmcp: error sending request for url (http://127.0.0.1:23120/mcp)",
        ]);
        assert_eq!(
            tail.hint().as_deref(),
            Some("sqlite lock timeout on state_5.sqlite")
        );

        let only_local = StderrTail::from_lines(["failed http://localhost:9999/mcp"]);
        assert_eq!(
            only_local.hint().as_deref(),
            Some("failed http://localhost:9999/mcp")
        );

        let many = StderrTail::from_lines((0..12).map(|i| format!("line-{i}")));
        assert_eq!(many.hint().as_deref(), Some("line-11"));
    }

    #[test]
    fn rpc_timeout_widens_lifecycle_methods() {
        for method in [
            "thread/start",
            "thread/resume",
            "turn/start",
            "session/new",
            "session/resume",
            "session/load",
        ] {
            assert_eq!(rpc_timeout(method), Duration::from_secs(120));
        }
        assert_eq!(rpc_timeout("initialize"), Duration::from_secs(60));
        assert_eq!(rpc_timeout("thread/list"), Duration::from_secs(60));
    }
}
