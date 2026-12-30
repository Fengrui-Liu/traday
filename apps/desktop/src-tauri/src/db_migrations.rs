//! Declarative `PRAGMA user_version` SQLite migration runner shared by the
//! workspace store (`store.rs`) and analytical warehouse (`warehouse.rs`).
use rusqlite::{Connection, Transaction};

pub struct Migration {
    pub version: i64,
    #[cfg_attr(not(test), allow(dead_code))]
    pub name: &'static str,
    pub run: fn(&Transaction<'_>) -> rusqlite::Result<()>,
}

/// Applies all migrations whose `version` exceeds the database's current
/// `PRAGMA user_version`. Each pending migration runs atomically inside its
/// own transaction and advances `PRAGMA user_version` before committing.
pub fn apply(conn: &mut Connection, migrations: &[Migration]) -> rusqlite::Result<()> {
    let mut current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for m in migrations {
        if current >= m.version {
            continue;
        }
        let tx = conn.transaction()?;
        (m.run)(&tx)?;
        tx.pragma_update(None, "user_version", m.version)?;
        tx.commit()?;
        current = m.version;
    }
    Ok(())
}

/// Validates strictly increasing migration versions, applies them to a fresh
/// in-memory database, asserts the resulting `user_version`, and verifies that
/// a second pass is an idempotent no-op.
#[cfg(test)]
pub fn validate(migrations: &[Migration], init_pragmas: &str) {
    assert!(!migrations.is_empty(), "migrations list must not be empty");
    let mut prev = 0;
    for m in migrations {
        assert!(
            m.version > prev,
            "migration '{}' has non-monotonic version {} <= {}",
            m.name,
            m.version,
            prev
        );
        prev = m.version;
    }
    let mut conn = Connection::open_in_memory().unwrap();
    if !init_pragmas.is_empty() {
        conn.execute_batch(init_pragmas).unwrap();
    }
    apply(&mut conn, migrations).unwrap();
    let ver: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ver, prev);
    apply(&mut conn, migrations).unwrap();
    let ver2: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ver2, prev);
}
