-- The application database is never attached to this connection.
PRAGMA journal_mode=WAL;
PRAGMA synchronous=FULL;
PRAGMA trusted_schema=OFF;

CREATE TABLE IF NOT EXISTS _sync (
  resource TEXT PRIMARY KEY,
  observed TEXT NOT NULL,
  next_check INTEGER NOT NULL,
  etag TEXT,
  modified TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS _limits (
  host TEXT PRIMARY KEY,
  next_ms INTEGER NOT NULL,
  retry_ms INTEGER NOT NULL,
  failures INTEGER NOT NULL,
  day TEXT NOT NULL,
  requests INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS _datasets (
  id TEXT PRIMARY KEY,
  definition TEXT NOT NULL CHECK(json_valid(definition)),
  version INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS stock_daily (
  symbol TEXT NOT NULL,
  trade_date TEXT NOT NULL,
  close REAL NOT NULL CHECK(close > 0),
  observed_at TEXT NOT NULL,
  PRIMARY KEY(symbol, trade_date)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS stock_daily_date ON stock_daily(trade_date);
-- The SQL surface exposes these through a view scoped to the selected filing date.
CREATE TABLE IF NOT EXISTS _filings (
  symbol TEXT NOT NULL, accession TEXT NOT NULL, filed TEXT NOT NULL,
  period_end TEXT NOT NULL, fy INTEGER NOT NULL, fp TEXT NOT NULL,
  period_start TEXT, revenue INTEGER, gross_profit INTEGER, revenue_tag TEXT,
  cumulative_start TEXT, cumulative_revenue INTEGER, cumulative_gross_profit INTEGER, cumulative_tag TEXT,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(symbol, accession)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS filings_date ON _filings(symbol, filed, period_end);

-- Internal SEC identity map. Never exposed to model SQL.
CREATE TABLE IF NOT EXISTS _sec_issuers (
  symbol TEXT PRIMARY KEY, cik INTEGER NOT NULL CHECK(cik > 0)
) STRICT;
CREATE TABLE IF NOT EXISTS _filing_issuers (
  symbol TEXT PRIMARY KEY, cik INTEGER NOT NULL CHECK(cik > 0)
) STRICT;
