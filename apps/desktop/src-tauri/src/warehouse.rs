//! Separate, host-owned data store. Never accepts a database path or DDL from a tool.
pub mod dataset;
pub mod query;
pub mod transport;
use crate::model::Result;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, Semaphore};

pub fn db(e: rusqlite::Error) -> String {
    format!("本地数据仓库错误 · {e}")
}
#[derive(Default, Clone, Debug)]
pub struct Stamp {
    pub observed: String,
    pub next_check: i64,
    pub etag: Option<String>,
    pub modified: Option<String>,
}
impl Stamp {
    pub fn fresh(&self) -> bool {
        self.next_check > Utc::now().timestamp()
    }
    pub fn save(&self, c: &Connection, id: &str) -> rusqlite::Result<()> {
        c.execute("INSERT INTO _sync VALUES(?1,?2,?3,?4,?5) ON CONFLICT(resource) DO UPDATE SET
          observed=excluded.observed, next_check=excluded.next_check, etag=excluded.etag, modified=excluded.modified",
          params![id,self.observed,self.next_check,self.etag,self.modified])?;
        Ok(())
    }
}

pub struct Warehouse {
    path: PathBuf,
    writer: Mutex<Connection>,
    locks: Mutex<HashMap<String, Weak<AsyncMutex<()>>>>,
    downloads: Semaphore,
    queries: Arc<Semaphore>,
    #[cfg(test)]
    _dir: Option<tempfile::TempDir>,
    #[cfg(test)]
    pub requests: std::sync::atomic::AtomicUsize,
}
impl Warehouse {
    pub fn open(path: &Path) -> Result<Self> {
        if path.is_symlink() {
            return Err("数据仓库路径无效".into());
        }
        let c = Connection::open(path).map_err(db)?;
        // Fail closed if the path has been pointed at a system database.
        if c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name IN ('versions','dashboard_revisions','settings','data_plane','method_versions'))",[],|r|r.get::<_,bool>(0)).map_err(db)?{
            return Err("系统库不能作为数据仓库".into())
        }
        c.execute_batch(include_str!("../sql/datasets.sql"))
            .map_err(db)?;
        Ok(Self {
            path: path.into(),
            writer: Mutex::new(c),
            locks: Mutex::default(),
            downloads: Semaphore::new(4),
            queries: Arc::new(Semaphore::new(3)),
            #[cfg(test)]
            _dir: None,
            #[cfg(test)]
            requests: Default::default(),
        })
    }
    #[cfg(test)]
    pub fn test_directory(&self) -> &Path {
        self.path.parent().unwrap()
    }
    #[cfg(test)]
    pub fn temporary() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut storage = Self::open(&dir.path().join("datasets.sqlite")).unwrap();
        storage._dir = Some(dir);
        storage
    }
    pub fn with<T>(
        &self,
        action: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> Result<T> {
        let mut c = self.writer.lock().map_err(|_| "数据仓库不可用")?;
        action(&mut c).map_err(db)
    }
    pub fn stamp(&self, id: &str) -> Result<Stamp> {
        self.with(|c| {
            Ok(c.query_row(
                "SELECT observed,next_check,etag,modified FROM _sync WHERE resource=?1",
                [id],
                |r| {
                    Ok(Stamp {
                        observed: r.get(0)?,
                        next_check: r.get(1)?,
                        etag: r.get(2)?,
                        modified: r.get(3)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
        })
    }
    // Join a download by resource, not by caller, card, date window or script.
    // Waiters check the committed cursor after obtaining the lock.
    pub async fn lock(&self, key: &str) -> OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self.locks.lock().unwrap();
            locks.retain(|_, l| l.strong_count() > 0);
            match locks.get(key).and_then(Weak::upgrade) {
                Some(lock) => lock,
                None => {
                    let lock = Arc::new(AsyncMutex::new(()));
                    locks.insert(key.to_owned(), Arc::downgrade(&lock));
                    lock
                }
            }
        };
        lock.lock_owned().await
    }
}
#[cfg(test)]
mod tests;
