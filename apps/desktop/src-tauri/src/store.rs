use crate::db_migrations::Migration;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Clone)]
pub struct Store(pub Arc<Mutex<Connection>>);
type Result<T> = std::result::Result<T, String>;
fn db(err: rusqlite::Error) -> String {
    format!("本机看板数据库错误 · {err}")
}

const STORE_PRAGMAS: &str = "PRAGMA journal_mode = WAL;\nPRAGMA synchronous = FULL;\n";

const STORE_MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial_workspace_schema",
        run: |tx| {
            tx.execute_batch(include_str!("../sql/schema.sql"))?;
            migrate_legacy_chats(tx)?;
            backfill_board_revisions(tx)?;
            Ok(())
        },
    },
    Migration {
        version: 2,
        name: "add_journal_day_versions_and_entity_links",
        run: |tx| {
            tx.execute_batch(include_str!("../sql/schema.sql"))?;
            // Backfill legacy journal_days rows into journal_day_versions at revision 1.
            let mut stmt = tx.prepare("SELECT session_date, document FROM journal_days")?;
            let rows: Vec<(String, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (session_date, doc_raw) in rows {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM journal_day_versions WHERE session_date=?1)",
                    [&session_date],
                    |r| r.get(0),
                )?;
                if !exists {
                    let normalized = match serde_json::from_str::<Value>(&doc_raw) {
                        Ok(mut v) => {
                            if v.get("revision").and_then(Value::as_i64).unwrap_or(0) <= 0 {
                                v["revision"] = json!(1);
                            }
                            serde_json::to_string(&v).unwrap_or(doc_raw)
                        }
                        Err(_) => doc_raw,
                    };
                    tx.execute(
                        "INSERT INTO journal_day_versions(session_date,revision,document) VALUES(?1,1,?2)",
                        params![&session_date, &normalized],
                    )?;
                    tx.execute(
                        "UPDATE journal_days SET document=?2 WHERE session_date=?1",
                        params![&session_date, &normalized],
                    )?;
                }
            }
            Ok(())
        },
    },
    Migration {
        version: 3,
        name: "freeze_entry_and_method_versions",
        run: |tx| {
            tx.execute_batch(include_str!("../sql/schema.sql"))?;
            Ok(())
        },
    },
    Migration {
        version: 4,
        name: "add_research_protocol_config",
        run: |tx| {
            tx.execute_batch(include_str!("../sql/schema.sql"))?;
            Ok(())
        },
    },
];

pub fn open(path: &std::path::Path) -> Result<Store> {
    if path.is_symlink() {
        return Err("系统数据库路径无效".into());
    }
    let mut connection = Connection::open(path).map_err(db)?;
    let warehouse: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name IN ('_datasets','_sync','stock_daily','_filings'))",
        [], |r| r.get(0)
    ).map_err(db)?;
    if warehouse {
        return Err("数据仓库不能作为系统库".into());
    }
    connection.execute_batch(STORE_PRAGMAS).map_err(db)?;
    crate::db_migrations::apply(&mut connection, STORE_MIGRATIONS).map_err(db)?;
    Ok(Store(Arc::new(Mutex::new(connection))))
}

fn migrate_legacy_chats(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    for (table, provider, col, has_title) in [
        ("codex_chats", "codex", "thread_id", false),
        ("agy_chats", "antigravity", "session_id", true),
    ] {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
            [table],
            |r| r.get(0),
        )?;
        if exists {
            let sql = if has_title {
                format!("INSERT OR IGNORE INTO provider_chats(chat_id,provider,scope,remote_id,title) SELECT chat_id,'{provider}',scope,{col},title FROM {table}")
            } else {
                format!("INSERT OR IGNORE INTO provider_chats(chat_id,provider,scope,remote_id,title) SELECT chat_id,'{provider}',scope,{col},NULL FROM {table}")
            };
            tx.execute(&sql, [])?;
        }
    }
    Ok(())
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    pub operation_id: String,
    pub base_revision: i64,
    pub document: Option<Value>, // None restores the previous version (global or scoped to board_id)
    #[serde(default)]
    pub board_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BoardProgram {
    library_id: String,
    library_version: String,
    #[serde(rename = "openUI")]
    open_ui: String,
    #[serde(default)]
    scripts: Option<Vec<crate::scripts::Script>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BoardDocument {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    auto_arrange: Option<bool>,
    #[serde(default)]
    #[allow(dead_code)]
    style: Option<Value>,
    program: BoardProgram,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorkspaceDocument {
    version: u8,
    boards: Vec<BoardDocument>,
}

fn validate(doc: &Value) -> Result<()> {
    if doc.to_string().len() > 2_000_000 {
        return Err("error.workspaceTooLarge".into());
    }
    let parsed: WorkspaceDocument =
        serde_json::from_value(doc.clone()).map_err(|_| "error.workspaceInvalidFormat")?;
    if parsed.version != 5 {
        return Err("看板格式版本无效".into());
    }
    if parsed.boards.is_empty() || parsed.boards.len() > 32 {
        return Err("error.workspaceTooLarge".into());
    }
    let mut ids = HashSet::new();
    for b in &parsed.boards {
        if Uuid::parse_str(&b.id).is_err()
            || !ids.insert(b.id.as_str())
            || b.title.trim().is_empty()
            || b.title.chars().count() > 80
        {
            return Err("请检查标识和标题".into());
        }
        if b.description
            .as_deref()
            .is_some_and(|s| s.chars().count() > 240)
        {
            return Err("请将看板说明限制在 240 字以内".into());
        }
        let mut script_names = Vec::new();
        if let Some(scripts) = &b.program.scripts {
            crate::scripts::validate_list(scripts)?;
            script_names.extend(scripts.iter().map(|s| s.name.clone()));
        }
        if b.program.library_id != "dashboard"
            || b.program.library_version != "1.2.0"
            || !b.program.open_ui.starts_with("root = Dashboard(")
            || b.program.open_ui.len() > 262144
        {
            return Err("请检查 OpenUI 看板定义和组件库版本".into());
        }
        crate::openui::validate_saved_dashboard(&b.program.open_ui, &script_names)?;
    }
    Ok(())
}

const MAX_HISTORY_REVISIONS: i64 = 120;

fn latest_board_revision_raw(
    conn: &Connection,
    board_id: &str,
) -> rusqlite::Result<Option<(i64, i64, String)>> {
    conn.query_row(
        "SELECT revision, parent, board FROM board_revisions WHERE board_id=?1 ORDER BY revision DESC LIMIT 1",
        [board_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
}

fn latest_board_revision(conn: &Connection, board_id: &str) -> Result<Option<(i64, i64, String)>> {
    latest_board_revision_raw(conn, board_id).map_err(db)
}

fn record_board_revisions_raw(conn: &Connection, rev: i64, doc: &Value) -> rusqlite::Result<()> {
    for board in doc["boards"].as_array().into_iter().flatten() {
        let Some(id) = board["id"].as_str() else {
            continue;
        };
        let text = board.to_string();
        match latest_board_revision_raw(conn, id)? {
            None => {
                conn.execute(
                    "INSERT INTO board_revisions(board_id,revision,parent,board) VALUES(?1,?2,0,?3)",
                    params![id, rev, text],
                )?;
            }
            Some((last_rev, _, last_text)) => {
                let same = serde_json::from_str::<Value>(&last_text)
                    .map(|prev| prev == *board)
                    .unwrap_or(false);
                if !same {
                    conn.execute(
                        "INSERT INTO board_revisions(board_id,revision,parent,board) VALUES(?1,?2,?3,?4)",
                        params![id, rev, last_rev, text],
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn record_board_revisions(conn: &Connection, rev: i64, doc: &Value) -> Result<()> {
    record_board_revisions_raw(conn, rev, doc).map_err(db)
}

fn sync_board_revisions_after_global_undo(conn: &Connection, rev: i64, doc: &Value) -> Result<()> {
    for board in doc["boards"].as_array().into_iter().flatten() {
        let Some(id) = board["id"].as_str() else {
            continue;
        };
        let text = board.to_string();
        let Some((last_rev, last_parent, last_text)) = latest_board_revision(conn, id)? else {
            conn.execute(
                "INSERT INTO board_revisions(board_id,revision,parent,board) VALUES(?1,?2,0,?3)",
                params![id, rev, text],
            )
            .map_err(db)?;
            continue;
        };
        let same = serde_json::from_str::<Value>(&last_text)
            .map(|prev| prev == *board)
            .unwrap_or(false);
        if same {
            continue;
        }
        // If global undo stepped back to this board's parent revision, inherit its grandparent
        // so repeated undos keep moving backwards instead of toggling.
        let next_parent = if last_parent > 0 {
            let parent_row: Option<(i64, String)> = conn
                .query_row(
                    "SELECT parent, board FROM board_revisions WHERE board_id=?1 AND revision=?2",
                    params![id, last_parent],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(db)?;
            if let Some((gp, p_text)) = parent_row {
                if serde_json::from_str::<Value>(&p_text)
                    .map(|v| v == *board)
                    .unwrap_or(false)
                {
                    gp
                } else {
                    last_rev
                }
            } else {
                last_rev
            }
        } else {
            last_rev
        };
        conn.execute(
            "INSERT INTO board_revisions(board_id,revision,parent,board) VALUES(?1,?2,?3,?4)",
            params![id, rev, next_parent, text],
        )
        .map_err(db)?;
    }
    Ok(())
}

fn backfill_board_revisions(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let has_rows: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM board_revisions)", [], |r| {
        r.get(0)
    })?;
    if has_rows {
        return Ok(());
    }
    let mut cursor: i64 = tx.query_row(
        "SELECT COALESCE(MAX(revision),0) FROM dashboard_revisions",
        [],
        |r| r.get(0),
    )?;
    if cursor == 0 {
        return Ok(());
    }
    let mut chain = Vec::new();
    let mut steps = 0;
    while cursor > 0 && steps < MAX_HISTORY_REVISIONS {
        steps += 1;
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT document, parent FROM dashboard_revisions WHERE revision=?1",
                [cursor],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((text, parent)) = row else { break };
        if let Ok(doc) = serde_json::from_str::<Value>(&text) {
            chain.push((cursor, doc));
        }
        cursor = parent;
    }
    chain.reverse();
    for (rev, doc) in chain {
        record_board_revisions_raw(tx, rev, &doc)?;
    }
    Ok(())
}

fn board_undo_flags(conn: &Connection, doc: &Value) -> Result<Value> {
    let mut flags = serde_json::Map::new();
    for board in doc["boards"].as_array().into_iter().flatten() {
        if let Some(id) = board["id"].as_str() {
            let can = latest_board_revision(conn, id)?.is_some_and(|(_, parent, _)| parent > 0);
            flags.insert(id.to_owned(), json!(can));
        }
    }
    Ok(Value::Object(flags))
}

fn board_ids(v: &Value) -> Vec<&str> {
    v["boards"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| b["id"].as_str())
        .collect()
}

fn structural_change(conn: &Connection, parent: i64, doc: &Value) -> Result<bool> {
    if parent <= 0 {
        return Ok(false);
    }
    let Some(prev_text): Option<String> = conn
        .query_row(
            "SELECT document FROM dashboard_revisions WHERE revision=?1",
            [parent],
            |r| r.get(0),
        )
        .optional()
        .map_err(db)?
    else {
        return Ok(false);
    };
    let Ok(prev_doc) = serde_json::from_str::<Value>(&prev_text) else {
        return Ok(false);
    };
    Ok(board_ids(doc) != board_ids(&prev_doc))
}

fn read(conn: &Connection, rev: i64) -> Result<Value> {
    if rev == 0 {
        return Ok(
            json!({"revision":0,"document":null,"canUndo":false,"boardUndo":{},"structuralUndo":false}),
        );
    }
    let (text, parent): (String, i64) = conn
        .query_row(
            "SELECT document,parent FROM dashboard_revisions WHERE revision=?1",
            [rev],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(db)?;
    let doc: Value = serde_json::from_str(&text).map_err(|_| "看板内容损坏，未覆盖原数据")?;
    validate(&doc)?;
    let board_undo = board_undo_flags(conn, &doc)?;
    let structural_undo = structural_change(conn, parent, &doc)?;
    Ok(json!({
        "revision": rev,
        "document": doc,
        "canUndo": parent > 0,
        "boardUndo": board_undo,
        "structuralUndo": structural_undo
    }))
}
fn head(conn: &Connection) -> Result<i64> {
    conn.query_row(
        "SELECT COALESCE(MAX(revision),0) FROM dashboard_revisions",
        [],
        |r| r.get(0),
    )
    .map_err(db)
}
impl Store {
    pub fn conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.0.lock().map_err(|_| "error.dbBusy".into())
    }

    pub fn data_plane(&self) -> Result<crate::sources::Config> {
        let value: Option<String> = self
            .conn()?
            .query_row("SELECT config FROM data_plane WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(db)?;
        let config: crate::sources::Config = value
            .map(|text| serde_json::from_str(&text).map_err(|_| "数据连接配置损坏".to_string()))
            .transpose()?
            .unwrap_or_default();
        Ok(config)
    }
    pub fn set_plane(&self, config: &crate::sources::Config) -> Result<()> {
        let value = serde_json::to_string(config).map_err(|_| "无法保存连接配置")?;
        self.conn()?.execute("INSERT INTO data_plane(id,config) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET config=excluded.config",[value]).map_err(db)?;
        Ok(())
    }
    #[cfg(test)]
    pub fn public_quotes(&self) -> Result<bool> {
        self.conn()?
            .query_row("SELECT public_quotes FROM settings WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()
            .map(|v| v.unwrap_or(true))
            .map_err(db)
    }
    #[cfg(test)]
    pub fn set_public_quotes(&self, allow: bool) -> Result<()> {
        self.conn()?.execute("INSERT INTO settings(id,public_quotes) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET public_quotes=excluded.public_quotes",[allow]).map_err(db)?;
        Ok(())
    }
    pub fn load(&self) -> Result<Value> {
        let conn = self.conn()?;
        read(&conn, head(&conn)?)
    }
    pub fn receipt(&self, id: &str) -> Result<Option<i64>> {
        self.conn()?
            .query_row(
                "SELECT revision FROM dashboard_revisions WHERE operation=?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db)
    }
    pub fn apply(&self, change: Change) -> Result<Value> {
        Uuid::parse_str(&change.operation_id).map_err(|_| "操作标识无效")?;
        let mut conn = self.conn()?;
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(db)?;
        let rev = head(&tx)?;
        let existing: Option<(i64, bool)> = tx
            .query_row(
                "SELECT revision,undone FROM dashboard_revisions WHERE operation=?1",
                [&change.operation_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(db)?;
        if let Some((written, undo)) = existing {
            let result = read(&tx, written)?;
            if change.base_revision != written - 1
                || undo != change.document.is_none()
                || change
                    .document
                    .as_ref()
                    .is_some_and(|v| *v != result["document"])
            {
                return Err("操作标识已用于其他变更".into());
            }
            return read(&tx, rev);
        }
        if rev != change.base_revision {
            return Err("看板已改变，请重新载入后再保存".into());
        }
        let undo = change.document.is_none();
        let next_rev = rev + 1;
        let (doc, parent) = if let Some(d) = change.document {
            validate(&d)?;
            record_board_revisions(&tx, next_rev, &d)?;
            (d.to_string(), rev)
        } else if let Some(board_id) = change.board_id.as_deref() {
            // Per-board undo: revert only the target board while preserving edits to other boards.
            let current_text: String = tx
                .query_row(
                    "SELECT document FROM dashboard_revisions WHERE revision=?1",
                    [rev],
                    |r| r.get(0),
                )
                .optional()
                .map_err(db)?
                .ok_or("没有可撤销的版本")?;
            let mut current_doc: Value =
                serde_json::from_str(&current_text).map_err(|_| "看板内容损坏")?;
            let (_, cur_parent, _) = latest_board_revision(&tx, board_id)?
                .filter(|(_, p, _)| *p > 0)
                .ok_or("当前看板没有可撤销的修改")?;
            let (prev_parent, prev_text): (i64, String) = tx
                .query_row(
                    "SELECT parent, board FROM board_revisions WHERE board_id=?1 AND revision=?2",
                    params![board_id, cur_parent],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(db)?
                .ok_or("当前看板没有可撤销的修改")?;
            let prev_board: Value =
                serde_json::from_str(&prev_text).map_err(|_| "历史看板内容损坏")?;
            let mut replaced = false;
            if let Some(boards) = current_doc["boards"].as_array_mut() {
                for b in boards.iter_mut() {
                    if b["id"].as_str() == Some(board_id) {
                        *b = prev_board.clone();
                        replaced = true;
                        break;
                    }
                }
            }
            if !replaced {
                return Err("找不到要撤销的看板".into());
            }
            validate(&current_doc)?;
            tx.execute(
                "INSERT INTO board_revisions(board_id,revision,parent,board) VALUES(?1,?2,?3,?4)",
                params![board_id, next_rev, prev_parent, prev_text],
            )
            .map_err(db)?;
            (current_doc.to_string(), rev)
        } else {
            let (restored, parent): (String, i64) = tx.query_row("SELECT p.document,p.parent FROM dashboard_revisions v JOIN dashboard_revisions p ON p.revision=v.parent WHERE v.revision=?1",[rev],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(db)?.ok_or("没有可撤销的版本")?;
            if let Ok(restored_doc) = serde_json::from_str::<Value>(&restored) {
                sync_board_revisions_after_global_undo(&tx, next_rev, &restored_doc)?;
            }
            (restored, parent)
        };
        tx.execute("INSERT INTO dashboard_revisions(revision,operation,parent,document,undone) VALUES(?1,?2,?3,?4,?5)",params![next_rev,change.operation_id,parent,doc,undo]).map_err(db)?;
        // Prune very old revisions outside the active window while preserving recent undo history.
        let cutoff = next_rev - MAX_HISTORY_REVISIONS;
        if cutoff > 0 {
            tx.execute(
                "DELETE FROM dashboard_revisions WHERE revision <= ?1 AND revision NOT IN (SELECT parent FROM dashboard_revisions WHERE revision > ?1)",
                [cutoff],
            )
            .map_err(db)?;
            tx.execute(
                "DELETE FROM board_revisions WHERE revision <= ?1 AND NOT EXISTS (SELECT 1 FROM board_revisions b2 WHERE b2.board_id = board_revisions.board_id AND b2.revision > ?1 AND b2.parent = board_revisions.revision)",
                [cutoff],
            )
            .map_err(db)?;
        }
        let result = read(&tx, next_rev)?;
        tx.commit().map_err(db)?;
        Ok(result)
    }

    pub fn research_protocol_stored(&self) -> Result<crate::model::StoredResearchProtocol> {
        let conn = self.0.lock().unwrap();
        let raw: Option<String> = conn
            .query_row("SELECT config FROM research_protocol WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()
            .map_err(db)?;
        match raw {
            Some(text) => {
                serde_json::from_str(&text).map_err(|_| "error.researchProtocolCorrupt".to_string())
            }
            None => Ok(crate::model::StoredResearchProtocol::default()),
        }
    }

    pub fn research_protocol(&self, locale: &str) -> Result<crate::model::ResearchProtocol> {
        let stored = self.research_protocol_stored()?;
        Ok(crate::model::resolve_research_protocol(&stored, locale))
    }

    pub fn save_research_protocol(
        &self,
        enabled: bool,
        custom_prompt: String,
        locale: &str,
    ) -> Result<crate::model::ResearchProtocol> {
        let cleaned = crate::model::validate_research_protocol_prompt(&custom_prompt)?;
        let stored = crate::model::StoredResearchProtocol {
            enabled,
            custom_prompt: cleaned,
            updated_at: chrono::Utc::now().to_rfc3339(),
        };
        let encoded = serde_json::to_string(&stored).map_err(|_| "error.methodSerialize")?;
        let conn = self.0.lock().unwrap();
        conn.execute(
            "INSERT INTO research_protocol(id,config) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET config=excluded.config",
            [encoded],
        )
        .map_err(db)?;
        Ok(crate::model::resolve_research_protocol(&stored, locale))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_migrations_are_valid_and_idempotent() {
        crate::db_migrations::validate(STORE_MIGRATIONS, STORE_PRAGMAS);
    }

    #[test]
    fn retry_conflict_undo_and_reopen() {
        let path = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let id = Uuid::new_v4().to_string();
        let change = |rev, title: &str, auto_arrange: bool, op: Uuid| Change {
            operation_id: op.to_string(),
            base_revision: rev,
            board_id: None,
            document: Some(
                json!({"version":5,"boards":[{"id":id,"title":title,"autoArrange":auto_arrange,"program":{"libraryId":"dashboard","libraryVersion":"1.2.0","openUI":"root = Dashboard([])"}}]}),
            ),
        };
        let s = open(&path).unwrap();
        assert!(s.public_quotes().unwrap());
        s.set_public_quotes(false).unwrap();
        let op = Uuid::new_v4();
        let mut invalid = change(0, "原版", false, Uuid::new_v4());
        invalid.document.as_mut().unwrap()["boards"][0]["autoArrange"] = json!("false");
        assert!(s.apply(invalid).is_err());
        s.apply(change(0, "原版", false, op)).unwrap();
        assert_eq!(
            s.apply(change(0, "原版", false, op)).unwrap()["revision"],
            1
        );
        assert!(s.apply(change(0, "错误", false, op)).is_err());
        assert!(s.apply(change(0, "错误", false, Uuid::new_v4())).is_err());
        s.apply(change(1, "新版", true, Uuid::new_v4())).unwrap();
        s.apply(Change {
            operation_id: Uuid::new_v4().to_string(),
            base_revision: 2,
            board_id: None,
            document: None,
        })
        .unwrap();
        drop(s);
        let s = open(&path).unwrap();
        assert!(!s.public_quotes().unwrap());
        let reloaded = s.load().unwrap();
        assert_eq!(reloaded["document"]["boards"][0]["title"], "原版");
        assert_eq!(reloaded["document"]["boards"][0]["autoArrange"], false);
        assert_eq!(reloaded["revision"], 3);

        // Store rejects invalid OpenUI syntax/components before persisting.
        let mut bad_openui = change(3, "非法组件", true, Uuid::new_v4());
        bad_openui.document.as_mut().unwrap()["boards"][0]["program"]["openUI"] =
            json!("root = Dashboard([HtmlView(\"<b>x</b>\")])");
        assert!(s.apply(bad_openui).is_err());

        // Per-board multi-step undo reverts only the targeted board while preserving other boards' edits.
        let id_b = Uuid::new_v4().to_string();
        let make_doc = |title_a: &str, title_b: &str| {
            json!({"version":5,"boards":[
                {"id":id,"title":title_a,"program":{"libraryId":"dashboard","libraryVersion":"1.2.0","openUI":"root = Dashboard([])"}},
                {"id":id_b,"title":title_b,"program":{"libraryId":"dashboard","libraryVersion":"1.2.0","openUI":"root = Dashboard([])"}}
            ]})
        };
        let r4 = s
            .apply(Change {
                operation_id: Uuid::new_v4().to_string(),
                base_revision: 3,
                board_id: None,
                document: Some(make_doc("A1", "B1")),
            })
            .unwrap();
        assert_eq!(r4["revision"], 4);
        let r5 = s
            .apply(Change {
                operation_id: Uuid::new_v4().to_string(),
                base_revision: 4,
                board_id: None,
                document: Some(make_doc("A2", "B1")),
            })
            .unwrap();
        assert_eq!(r5["boardUndo"][&id], true);
        assert_eq!(r5["boardUndo"][&id_b], false);
        let r6 = s
            .apply(Change {
                operation_id: Uuid::new_v4().to_string(),
                base_revision: 5,
                board_id: None,
                document: Some(make_doc("A2", "B2")),
            })
            .unwrap();
        assert_eq!(r6["boardUndo"][&id], true);
        assert_eq!(r6["boardUndo"][&id_b], true);
        let r7 = s
            .apply(Change {
                operation_id: Uuid::new_v4().to_string(),
                base_revision: 6,
                board_id: Some(id.clone()),
                document: None,
            })
            .unwrap();
        assert_eq!(r7["document"]["boards"][0]["title"], "A1");
        assert_eq!(r7["document"]["boards"][1]["title"], "B2");
        assert_eq!(r7["boardUndo"][&id], true);
        // Second undo on A steps back to "原版", never toggling back to "A2".
        let r8 = s
            .apply(Change {
                operation_id: Uuid::new_v4().to_string(),
                base_revision: 7,
                board_id: Some(id.clone()),
                document: None,
            })
            .unwrap();
        assert_eq!(r8["document"]["boards"][0]["title"], "原版");
        assert_eq!(r8["document"]["boards"][1]["title"], "B2");
        assert_eq!(r8["boardUndo"][&id], false);
        assert_eq!(r8["boardUndo"][&id_b], true);
        // Now undo B independently while A stays "原版".
        let r9 = s
            .apply(Change {
                operation_id: Uuid::new_v4().to_string(),
                base_revision: 8,
                board_id: Some(id_b.clone()),
                document: None,
            })
            .unwrap();
        assert_eq!(r9["document"]["boards"][0]["title"], "原版");
        assert_eq!(r9["document"]["boards"][1]["title"], "B1");
        assert_eq!(r9["boardUndo"][&id_b], false);
        std::fs::remove_file(path).unwrap()
    }
}
