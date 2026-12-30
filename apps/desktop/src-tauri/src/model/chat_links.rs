//! Unified persistent chat-link storage shared by CLI providers (Codex, Claude Code, Antigravity).
//! Only the local link and scope metadata live in Traday; each CLI owns its own remote transcript.
use super::Result;
use crate::{sources::Sources, store::Store, tools::Caller};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use uuid::Uuid;

const STORAGE: &str = "Failed to access local conversation links";
const UNAVAILABLE: &str =
    "Conversation not found in the active account; check sign-in or archive status";

#[derive(Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(rename = "RemoteScope")]
pub struct Scope {
    epoch: u64,
    date: String,
    use_methods: bool,
}

impl Scope {
    pub fn new(epoch: u64, date: String, use_methods: bool) -> Self {
        Self {
            epoch,
            date,
            use_methods,
        }
    }

    pub fn key(&self, sources: &Sources) -> Result<String> {
        // epoch is process-local. Compare the actual access set across restarts.
        let online = sources.access(self.epoch)?;
        let catalog = sources.connections(Caller::Agent, self.epoch)?;
        let mut ids: Vec<_> = catalog
            .as_array()
            .ok_or(STORAGE)?
            .iter()
            .map(|v| v["id"].as_str().unwrap_or_default())
            .collect();
        ids.sort_unstable();
        Ok(json!([online, ids, self.date, self.use_methods]).to_string())
    }
}

pub fn create_for(db: &Store, provider: &str, key: &str) -> Result<Uuid> {
    let id = Uuid::new_v4();
    db.conn()
        .map_err(|_| STORAGE)?
        .execute(
            "INSERT INTO provider_chats(chat_id, provider, scope) VALUES(?1,?2,?3)",
            params![id.to_string(), provider, key],
        )
        .map_err(|_| STORAGE)?;
    Ok(id)
}

pub fn lookup_remote(db: &Store, provider: &str, scope: &str, id: &str) -> Result<Option<String>> {
    db.conn()
        .map_err(|_| STORAGE)?
        .query_row(
            "SELECT remote_id FROM provider_chats WHERE chat_id=?1 AND provider=?2 AND scope=?3",
            params![id, provider, scope],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(|_| STORAGE)?
        .ok_or_else(|| "Conversation permission scope changed; reopen the chat".into())
}

pub fn bind_remote(
    db: &Store,
    provider: &str,
    scope: &str,
    id: &str,
    remote_id: &str,
    title: Option<&str>,
) -> Result<()> {
    let written = db
        .conn()
        .map_err(|_| STORAGE)?
        .execute(
            "UPDATE provider_chats SET remote_id=?1, title=COALESCE(NULLIF(title,''), ?2) WHERE chat_id=?3 AND provider=?4 AND scope=?5 AND remote_id IS NULL",
            params![remote_id, title, id, provider, scope],
        )
        .map_err(|_| STORAGE)?;
    if written != 1 {
        return Err("Conversation link changed; send aborted".into());
    }
    Ok(())
}

pub fn links_for(
    db: &Store,
    provider: &str,
    key: &str,
    id: Option<Uuid>,
) -> Result<HashMap<String, (String, String)>> {
    let conn = db.conn().map_err(|_| STORAGE)?;
    let mut statement = conn
        .prepare("SELECT remote_id, chat_id, COALESCE(title,'') FROM provider_chats WHERE provider=?1 AND scope=?2 AND remote_id IS NOT NULL AND (?3 IS NULL OR chat_id=?3)")
        .map_err(|_| STORAGE)?;
    let rows = statement
        .query_map(params![provider, key, id.map(|v| v.to_string())], |r| {
            Ok((r.get(0)?, (r.get(1)?, r.get(2)?)))
        })
        .map_err(|_| STORAGE)?;
    rows.collect::<rusqlite::Result<_>>()
        .map_err(|_| STORAGE.into())
}

pub fn forget_for(db: &Store, provider: &str, key: &str, id: Uuid) -> Result<()> {
    // Removing a local shortcut must not destroy a conversation in another app.
    db.conn()
        .map_err(|_| STORAGE)?
        .execute(
            "DELETE FROM provider_chats WHERE chat_id=?1 AND provider=?2 AND scope=?3",
            params![id.to_string(), provider, key],
        )
        .map_err(|_| STORAGE)?;
    Ok(())
}

pub fn rename_for(db: &Store, provider: &str, key: &str, id: Uuid, title: &str) -> Result<()> {
    let trimmed = title.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 120 {
        return Err("Chat title must be between 1 and 120 characters".into());
    }
    let updated = db
        .conn()
        .map_err(|_| STORAGE)?
        .execute(
            "UPDATE provider_chats SET title=?1 WHERE chat_id=?2 AND provider=?3 AND scope=?4",
            params![trimmed, id.to_string(), provider, key],
        )
        .map_err(|_| STORAGE)?;
    if updated != 1 {
        return Err(UNAVAILABLE.into());
    }
    Ok(())
}
