//! Separate, host-owned data store. Never accepts a database path or DDL from a tool.
pub mod dataset;
pub(crate) mod mapped;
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
    pub fn permanent(observed: String) -> Self {
        Self {
            observed,
            next_check: i64::MAX / 2,
            ..Default::default()
        }
    }
    pub fn retry_at(observed: String, next_check: i64) -> Self {
        Self {
            observed,
            next_check,
            ..Default::default()
        }
    }
    pub fn fresh(&self) -> bool {
        self.next_check > Utc::now().timestamp()
    }
    pub fn renewed(&self, now: chrono::DateTime<Utc>, ttl: i64) -> Self {
        Self {
            observed: if self.observed.is_empty() {
                now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
            } else {
                self.observed.clone()
            },
            next_check: now.timestamp() + ttl,
            etag: self.etag.clone(),
            modified: self.modified.clone(),
        }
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
    host_slots: Mutex<HashMap<String, Arc<Semaphore>>>,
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
        let mut c = Connection::open(path).map_err(db)?;
        // Fail closed if the path has been pointed at a system database.
        if c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name IN ('versions','dashboard_revisions','settings','data_plane','method_versions'))",[],|r|r.get::<_,bool>(0)).map_err(db)?{
            return Err("系统库不能作为数据仓库".into())
        }
        c.execute_batch(WAREHOUSE_PRAGMAS).map_err(db)?;
        crate::db_migrations::apply(&mut c, WAREHOUSE_MIGRATIONS).map_err(db)?;
        Ok(Self {
            path: path.into(),
            writer: Mutex::new(c),
            locks: Mutex::default(),
            host_slots: Mutex::default(),
            downloads: Semaphore::new(8),
            queries: Arc::new(Semaphore::new(6)),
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
    pub async fn with_blocking<T: Send + 'static>(
        self: &Arc<Self>,
        action: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T> {
        let warehouse = self.clone();
        tokio::task::spawn_blocking(move || warehouse.with(action))
            .await
            .map_err(|_| "数据仓库写入已中断".to_owned())?
    }
    pub(crate) fn host_semaphore(&self, host: &str, max_concurrent: usize) -> Arc<Semaphore> {
        let mut slots = self.host_slots.lock().unwrap();
        slots
            .entry(host.to_owned())
            .or_insert_with(|| Arc::new(Semaphore::new(max_concurrent.max(1))))
            .clone()
    }
    pub(crate) fn in_backoff(&self, host: &str) -> bool {
        let now = Utc::now().timestamp_millis();
        self.with(|c| {
            let retry: Option<i64> = c
                .query_row("SELECT retry_ms FROM _limits WHERE host=?1", [host], |r| {
                    r.get(0)
                })
                .optional()?;
            Ok(retry.is_some_and(|ms| ms > now))
        })
        .unwrap_or(false)
    }
    pub fn renew_stamp(&self, id: &str, stamp: &Stamp, ttl: i64) -> Result<()> {
        let renewed = stamp.renewed(Utc::now(), ttl);
        self.with(|c| renewed.save(c, id))
    }
    /// Atomically commits downloaded rows with the updated sync stamp, or saves only
    /// the stamp when the remote returned 304 / no payload.
    pub async fn commit_sync<P: Send + 'static>(
        self: &Arc<Self>,
        key: &str,
        updated: &Stamp,
        payload: Option<P>,
        write: impl FnOnce(&rusqlite::Transaction<'_>, P, &str) -> rusqlite::Result<()> + Send + 'static,
    ) -> Result<()> {
        let key_owned = key.to_owned();
        let stamp = updated.clone();
        match payload {
            Some(data) => {
                self.with_blocking(move |c| {
                    let tx = c.transaction()?;
                    write(&tx, data, &stamp.observed)?;
                    stamp.save(&tx, &key_owned)?;
                    tx.commit()
                })
                .await
            }
            None => self.with(|c| stamp.save(c, &key_owned)),
        }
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

const WAREHOUSE_PRAGMAS: &str = "\
PRAGMA journal_mode=WAL;
PRAGMA synchronous=NORMAL;
PRAGMA busy_timeout=5000;
PRAGMA trusted_schema=OFF;
";

#[cfg(test)]
const SCHEMA_VERSION: i64 = 9;

fn table_columns(
    c: &Connection,
    table: &str,
) -> rusqlite::Result<std::collections::HashSet<String>> {
    let mut stmt = c.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(cols)
}

const WAREHOUSE_MIGRATIONS: &[crate::db_migrations::Migration] = &[
    crate::db_migrations::Migration {
        version: 1,
        name: "initial_datasets_schema",
        run: |tx| tx.execute_batch(include_str!("../sql/datasets.sql")),
    },
    crate::db_migrations::Migration {
        version: 2,
        name: "stock_daily_ohlcv_and_finnhub_cleanup",
        run: |tx| {
            let cols = table_columns(tx, "stock_daily")?;
            for (name, ddl) in [
                (
                    "open",
                    "ALTER TABLE stock_daily ADD COLUMN open REAL CHECK(open IS NULL OR open > 0)",
                ),
                (
                    "high",
                    "ALTER TABLE stock_daily ADD COLUMN high REAL CHECK(high IS NULL OR high > 0)",
                ),
                (
                    "low",
                    "ALTER TABLE stock_daily ADD COLUMN low REAL CHECK(low IS NULL OR low > 0)",
                ),
                (
                    "volume",
                    "ALTER TABLE stock_daily ADD COLUMN volume INTEGER CHECK(volume IS NULL OR volume >= 0)",
                ),
                (
                    "source",
                    "ALTER TABLE stock_daily ADD COLUMN source TEXT NOT NULL DEFAULT 'yahoo' CHECK(source IN ('yahoo', 'stooq'))",
                ),
            ] {
                if !cols.contains(name) {
                    tx.execute(ddl, [])?;
                }
            }
            tx.execute(
                "CREATE INDEX IF NOT EXISTS stock_daily_source ON stock_daily(source, symbol, trade_date)",
                [],
            )?;

            // Migrate any rows from early global_daily table into unified stock_daily, then drop it.
            let has_global: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='global_daily')",
                [],
                |r| r.get(0),
            )?;
            if has_global {
                tx.execute_batch(
                    "INSERT OR IGNORE INTO stock_daily(symbol,trade_date,close,observed_at,open,high,low,volume,source)
                     SELECT symbol,trade_date,close,observed_at,open,high,low,volume,'stooq' FROM global_daily;
                     DROP TABLE global_daily;",
                )?;
            }

            // Remove redundant as_of column from early finnhub_metrics cache table if present.
            let fh_cols = table_columns(tx, "finnhub_metrics")?;
            if fh_cols.contains("as_of") {
                tx.execute_batch(
                    "DROP TABLE finnhub_metrics;
                     CREATE TABLE finnhub_metrics (
                       symbol TEXT PRIMARY KEY,
                       market_cap_m REAL,
                       pe_ttm REAL,
                       ps_ttm REAL,
                       pb_quarterly REAL,
                       beta REAL,
                       week52_high REAL,
                       week52_low REAL,
                       dividend_yield_pct REAL,
                       revenue_growth_ttm_yoy REAL,
                       eps_growth_ttm_yoy REAL,
                       gross_margin_ttm REAL,
                       operating_margin_ttm REAL,
                       net_margin_ttm REAL,
                       roe_ttm REAL,
                       roa_ttm REAL,
                       observed_at TEXT NOT NULL
                     ) STRICT, WITHOUT ROWID;
                     DELETE FROM _sync WHERE resource LIKE 'finnhub/metrics/%';",
                )?;
            }
            Ok(())
        },
    },
    crate::db_migrations::Migration {
        version: 4,
        name: "pit_company_financials_and_metrics",
        run: |tx| {
            // Ensure tables introduced alongside v3/v4 exist on legacy v2 databases.
            tx.execute_batch(include_str!("../sql/datasets.sql"))?;

            // Align legacy _company_financials source_type CHECK constraint and include filed_date in
            // primary keys so amended filings preserve prior Point-in-Time disclosure versions.
            let ddl: Option<String> = tx
                .query_row(
                    "SELECT sql FROM sqlite_schema WHERE type='table' AND name='_company_financials'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if ddl.as_deref().is_some_and(|sql| {
                !sql.contains("'sec_xbrl'") || !sql.contains("basis, filed_date")
            }) {
                tx.execute_batch(
                    "CREATE TABLE _company_financials_v4 (
                       symbol TEXT NOT NULL,
                       fiscal_year INTEGER NOT NULL CHECK(fiscal_year BETWEEN 1990 AND 2100),
                       fiscal_period TEXT NOT NULL CHECK(fiscal_period IN ('Q1','Q2','Q3','Q4','FY')),
                       basis TEXT NOT NULL CHECK(basis IN ('GAAP','Non-GAAP','IFRS')),
                       period_start TEXT,
                       period_end TEXT NOT NULL,
                       filed_date TEXT NOT NULL,
                       currency TEXT NOT NULL,
                       form TEXT NOT NULL,
                       revenue REAL,
                       cost_of_revenue REAL,
                       gross_profit REAL,
                       r_and_d REAL,
                       sga REAL,
                       operating_income REAL,
                       ebitda REAL,
                       net_income REAL,
                       eps_basic REAL,
                       eps_diluted REAL,
                       sbc REAL,
                       operating_cash_flow REAL,
                       capex REAL,
                       free_cash_flow REAL,
                       share_buybacks REAL,
                       dividends_paid REAL,
                       cash_and_short_term_investments REAL,
                       total_debt REAL,
                       accounts_receivable REAL,
                       inventory REAL,
                       deferred_revenue REAL,
                       total_assets REAL,
                       total_liabilities REAL,
                       stockholders_equity REAL,
                       shares_diluted REAL,
                       gross_margin_pct REAL,
                       operating_margin_pct REAL,
                       net_margin_pct REAL,
                       fcf_margin_pct REAL,
                       guidance_revenue_low REAL,
                       guidance_revenue_high REAL,
                       guidance_eps_low REAL,
                       guidance_eps_high REAL,
                       accession TEXT NOT NULL,
                       source_url TEXT NOT NULL,
                       source_type TEXT NOT NULL CHECK(source_type IN ('sec_xbrl','sec_filing','earnings_release','investor_presentation','web_verified')),
                       reported_by TEXT NOT NULL,
                       verification TEXT NOT NULL CHECK(verification IN ('sec_matched','ai_extracted')),
                       notes TEXT NOT NULL,
                       batch_id TEXT NOT NULL,
                       observed_at TEXT NOT NULL,
                       CHECK(filed_date >= period_end),
                       PRIMARY KEY(symbol, fiscal_year, fiscal_period, basis, filed_date)
                     ) STRICT, WITHOUT ROWID;
                     INSERT INTO _company_financials_v4(
                       symbol,fiscal_year,fiscal_period,basis,period_start,period_end,filed_date,currency,form,
                       revenue,cost_of_revenue,gross_profit,r_and_d,sga,operating_income,ebitda,net_income,
                       eps_basic,eps_diluted,sbc,operating_cash_flow,capex,free_cash_flow,share_buybacks,
                       dividends_paid,cash_and_short_term_investments,total_debt,accounts_receivable,
                       inventory,deferred_revenue,total_assets,total_liabilities,stockholders_equity,
                       shares_diluted,gross_margin_pct,operating_margin_pct,net_margin_pct,fcf_margin_pct,
                       guidance_revenue_low,guidance_revenue_high,guidance_eps_low,guidance_eps_high,
                       accession,source_url,source_type,reported_by,verification,notes,batch_id,observed_at
                     )
                     SELECT
                       symbol,fiscal_year,fiscal_period,basis,period_start,period_end,filed_date,currency,form,
                       revenue,cost_of_revenue,gross_profit,r_and_d,sga,operating_income,ebitda,net_income,
                       eps_basic,eps_diluted,sbc,operating_cash_flow,capex,free_cash_flow,share_buybacks,
                       dividends_paid,cash_and_short_term_investments,total_debt,accounts_receivable,
                       inventory,deferred_revenue,total_assets,total_liabilities,stockholders_equity,
                       shares_diluted,gross_margin_pct,operating_margin_pct,net_margin_pct,fcf_margin_pct,
                       guidance_revenue_low,guidance_revenue_high,guidance_eps_low,guidance_eps_high,
                       accession,source_url,
                       CASE source_type
                         WHEN 'sec_xbrl' THEN 'sec_xbrl'
                         WHEN 'sec_filing' THEN 'sec_filing'
                         WHEN 'earnings_release' THEN 'earnings_release'
                         WHEN 'investor_presentation' THEN 'investor_presentation'
                         WHEN 'web_verified' THEN 'web_verified'
                         ELSE 'web_verified'
                       END,
                       reported_by,verification,notes,batch_id,observed_at
                     FROM _company_financials;
                     DROP TABLE _company_financials;
                     ALTER TABLE _company_financials_v4 RENAME TO _company_financials;
                     CREATE INDEX IF NOT EXISTS company_financials_date ON _company_financials(symbol, filed_date, period_end);
                     CREATE INDEX IF NOT EXISTS company_financials_batch ON _company_financials(batch_id);",
                )?;
            }

            let metrics_ddl: Option<String> = tx
                .query_row(
                    "SELECT sql FROM sqlite_schema WHERE type='table' AND name='_company_financial_metrics'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if metrics_ddl
                .as_deref()
                .is_some_and(|sql| !sql.contains("metric_key, filed_date"))
            {
                tx.execute_batch(
                    "CREATE TABLE _company_financial_metrics_v4 (
                       symbol TEXT NOT NULL,
                       fiscal_year INTEGER NOT NULL CHECK(fiscal_year BETWEEN 1990 AND 2100),
                       fiscal_period TEXT NOT NULL CHECK(fiscal_period IN ('Q1','Q2','Q3','Q4','FY')),
                       basis TEXT NOT NULL CHECK(basis IN ('GAAP','Non-GAAP','IFRS')),
                       metric_key TEXT NOT NULL,
                       filed_date TEXT NOT NULL,
                       metric_label TEXT NOT NULL,
                       metric_group TEXT NOT NULL,
                       value REAL NOT NULL,
                       unit TEXT NOT NULL,
                       source_url TEXT NOT NULL,
                       note TEXT NOT NULL,
                       batch_id TEXT NOT NULL,
                       observed_at TEXT NOT NULL,
                       PRIMARY KEY(symbol, fiscal_year, fiscal_period, basis, metric_key, filed_date)
                     ) STRICT, WITHOUT ROWID;
                     INSERT INTO _company_financial_metrics_v4(
                       symbol,fiscal_year,fiscal_period,basis,metric_key,filed_date,metric_label,
                       metric_group,value,unit,source_url,note,batch_id,observed_at
                     )
                     SELECT
                       symbol,fiscal_year,fiscal_period,basis,metric_key,filed_date,metric_label,
                       metric_group,value,unit,source_url,note,batch_id,observed_at
                     FROM _company_financial_metrics;
                     DROP TABLE _company_financial_metrics;
                     ALTER TABLE _company_financial_metrics_v4 RENAME TO _company_financial_metrics;
                     CREATE INDEX IF NOT EXISTS company_financial_metrics_date
                       ON _company_financial_metrics(symbol, filed_date, metric_key);
                     CREATE INDEX IF NOT EXISTS company_financial_metrics_batch
                       ON _company_financial_metrics(batch_id);",
                )?;
            }
            Ok(())
        },
    },
    crate::db_migrations::Migration {
        version: 5,
        name: "ensure_latest_datasets_tables",
        run: |tx| tx.execute_batch(include_str!("../sql/datasets.sql")),
    },
    crate::db_migrations::Migration {
        version: 6,
        name: "add_portfolio_plans_table",
        run: |tx| tx.execute_batch(include_str!("../sql/datasets.sql")),
    },
    crate::db_migrations::Migration {
        version: 7,
        name: "add_snapshot_twr_pct",
        run: |tx| {
            tx.execute_batch(include_str!("../sql/datasets.sql"))?;
            let has_twr: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('_portfolio_snapshots') WHERE name = 'twr_pct')",
                [],
                |r| r.get(0),
            )?;
            if !has_twr {
                tx.execute(
                    "ALTER TABLE _portfolio_snapshots ADD COLUMN twr_pct REAL",
                    [],
                )?;
            }
            Ok(())
        },
    },
    crate::db_migrations::Migration {
        version: 8,
        name: "add_portfolio_holdings_history",
        run: |tx| {
            tx.execute_batch(include_str!("../sql/datasets.sql"))?;
            tx.execute(
                "INSERT OR IGNORE INTO _portfolio_holdings_history(
                    account_key, as_of, position_key, broker, account_id, symbol,
                    asset_class, market, currency, quantity, market_value,
                    weight_pct, unrealized_pnl, unrealized_pnl_pct, batch_id, observed_at
                 )
                 SELECT
                    account_key, as_of, position_key, broker, account_id, symbol,
                    asset_class, market, currency, quantity, market_value,
                    weight_pct, unrealized_pnl, unrealized_pnl_pct, batch_id, observed_at
                 FROM _portfolio_holdings",
                [],
            )?;
            // Mark only backfilled (account_key, as_of) dates as having captured holdings history;
            // older legacy _portfolio_snapshots remain unmarked so historical queries treat them as unknown.
            tx.execute(
                "INSERT OR IGNORE INTO _portfolio_holdings_history_days(account_key, as_of, batch_id, observed_at)
                 SELECT account_key, as_of, MAX(batch_id), MAX(observed_at)
                 FROM _portfolio_holdings
                 GROUP BY account_key, as_of",
                [],
            )?;
            // Also mark a latest snapshot with 0 positions when no current holdings rows exist for that account.
            tx.execute(
                "INSERT OR IGNORE INTO _portfolio_holdings_history_days(account_key, as_of, batch_id, observed_at)
                 SELECT s.account_key, s.as_of, s.batch_id, s.observed_at
                 FROM _portfolio_snapshots s
                 WHERE s.positions_count = 0
                   AND s.as_of = (SELECT MAX(as_of) FROM _portfolio_snapshots WHERE account_key = s.account_key)
                   AND NOT EXISTS (SELECT 1 FROM _portfolio_holdings h WHERE h.account_key = s.account_key)",
                [],
            )?;
            Ok(())
        },
    },
    crate::db_migrations::Migration {
        version: 9,
        name: "add_macro_series_source_pk",
        run: |tx| {
            // Rebuild macro_series with `source` in PRIMARY KEY(source, series_id, obs_date) so
            // FRED and Macro Pulse rows can never overwrite each other and upgrades from v7,
            // early v8 (without `source`), and current v8 all converge to the exact same schema.
            const PULSE_IDS_SQL: &str = "(\
                'FRBSF_CORE_PCE_DEMAND_YOY',\
                'FRBSF_CORE_PCE_AMBIGUOUS_YOY',\
                'FRBSF_CORE_PCE_SUPPLY_YOY',\
                'CNN_FEAR_GREED',\
                'BLS_CUSR0000SA0',\
                'BLS_CUSR0000SA0L1E',\
                'BLS_LNS14000000',\
                'BLS_CES0000000001',\
                'BLS_CES0500000003',\
                'BLS_JTS000000000000000JOL'\
            )";
            tx.execute_batch(
                "CREATE TABLE macro_series_v9 (
                   series_id TEXT NOT NULL,
                   obs_date TEXT NOT NULL,
                   value REAL NOT NULL,
                   observed_at TEXT NOT NULL,
                   source TEXT NOT NULL DEFAULT 'fred' CHECK(source IN ('fred', 'macro_pulse')),
                   PRIMARY KEY(source, series_id, obs_date)
                 ) STRICT, WITHOUT ROWID;",
            )?;
            // Classify strictly by the exact Macro Pulse allowlist (works identically for v7,
            // early v8 without `source`, and dev v8 with `source`, repairing any LIKE '_' misfire).
            tx.execute(
                &format!(
                    "INSERT OR REPLACE INTO macro_series_v9(series_id, obs_date, value, observed_at, source)
                     SELECT series_id, obs_date, value, observed_at,
                            CASE WHEN series_id IN {PULSE_IDS_SQL} THEN 'macro_pulse' ELSE 'fred' END
                     FROM macro_series"
                ),
                [],
            )?;
            tx.execute_batch(
                "DROP TABLE macro_series;
                 ALTER TABLE macro_series_v9 RENAME TO macro_series;
                 CREATE INDEX IF NOT EXISTS macro_series_date ON macro_series(obs_date);",
            )?;
            Ok(())
        },
    },
];
