-- The application database is never attached to this connection.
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
  open REAL CHECK(open IS NULL OR open > 0),
  high REAL CHECK(high IS NULL OR high > 0),
  low REAL CHECK(low IS NULL OR low > 0),
  volume INTEGER CHECK(volume IS NULL OR volume >= 0),
  source TEXT NOT NULL DEFAULT 'yahoo' CHECK(source IN ('yahoo', 'stooq')),
  PRIMARY KEY(symbol, trade_date)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS stock_daily_date ON stock_daily(trade_date);

-- FRED & Macro Pulse macro time series (keyless official CSV/JSON).
CREATE TABLE IF NOT EXISTS macro_series (
  series_id TEXT NOT NULL,
  obs_date TEXT NOT NULL,
  value REAL NOT NULL,
  observed_at TEXT NOT NULL,
  source TEXT NOT NULL DEFAULT 'fred' CHECK(source IN ('fred', 'macro_pulse')),
  PRIMARY KEY(source, series_id, obs_date)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS macro_series_date ON macro_series(obs_date);

-- US Treasury Fiscal Data (average interest rates & TGA operating cash balance).
CREATE TABLE IF NOT EXISTS treasury_data (
  dataset TEXT NOT NULL,
  record_date TEXT NOT NULL,
  label TEXT NOT NULL,
  value REAL NOT NULL,
  unit TEXT NOT NULL,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(dataset, record_date, label)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS treasury_data_date ON treasury_data(dataset, record_date);

-- Finnhub valuation ratios, earnings calendar, and analyst recommendation trends.
CREATE TABLE IF NOT EXISTS finnhub_metrics (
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

CREATE TABLE IF NOT EXISTS earnings_calendar (
  symbol TEXT NOT NULL,
  report_date TEXT NOT NULL,
  hour TEXT NOT NULL,
  quarter INTEGER,
  year INTEGER,
  eps_estimate REAL,
  eps_actual REAL,
  revenue_estimate REAL,
  revenue_actual REAL,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(symbol, report_date)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS earnings_calendar_date ON earnings_calendar(report_date);

CREATE TABLE IF NOT EXISTS analyst_recommendations (
  symbol TEXT NOT NULL,
  period TEXT NOT NULL,
  strong_buy INTEGER NOT NULL,
  buy INTEGER NOT NULL,
  hold INTEGER NOT NULL,
  sell INTEGER NOT NULL,
  strong_sell INTEGER NOT NULL,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(symbol, period)
) STRICT, WITHOUT ROWID;

-- The SQL surface exposes these through views scoped to the selected filing date.
CREATE TABLE IF NOT EXISTS _filings (
  symbol TEXT NOT NULL, accession TEXT NOT NULL, filed TEXT NOT NULL,
  period_end TEXT NOT NULL, fy INTEGER NOT NULL, fp TEXT NOT NULL,
  period_start TEXT, revenue INTEGER, gross_profit INTEGER, revenue_tag TEXT,
  cumulative_start TEXT, cumulative_revenue INTEGER, cumulative_gross_profit INTEGER, cumulative_tag TEXT,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(symbol, accession)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS filings_date ON _filings(symbol, filed, period_end);

CREATE TABLE IF NOT EXISTS _sec_submissions (
  symbol TEXT NOT NULL,
  accession TEXT NOT NULL,
  form TEXT NOT NULL,
  filed_date TEXT NOT NULL,
  report_date TEXT NOT NULL,
  primary_document TEXT NOT NULL,
  items TEXT NOT NULL,
  description TEXT NOT NULL,
  doc_url TEXT NOT NULL,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(symbol, accession)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS sec_submissions_date ON _sec_submissions(symbol, filed_date);

CREATE TABLE IF NOT EXISTS _sec_insiders (
  symbol TEXT NOT NULL,
  accession TEXT NOT NULL,
  seq INTEGER NOT NULL,
  filed_date TEXT NOT NULL,
  transaction_date TEXT NOT NULL,
  insider_name TEXT NOT NULL,
  insider_title TEXT NOT NULL,
  is_director INTEGER NOT NULL CHECK(is_director IN (0,1)),
  is_officer INTEGER NOT NULL CHECK(is_officer IN (0,1)),
  transaction_code TEXT NOT NULL,
  shares REAL NOT NULL,
  price REAL,
  acquired_disposed TEXT NOT NULL,
  shares_after REAL,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(symbol, accession, seq)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS sec_insiders_date ON _sec_insiders(symbol, filed_date);

-- AI-analyzed company financials (33 preset metrics + dynamic industry KPIs) with Point-in-Time views.
CREATE TABLE IF NOT EXISTS _company_financials (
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
CREATE INDEX IF NOT EXISTS company_financials_date ON _company_financials(symbol, filed_date, period_end);
CREATE INDEX IF NOT EXISTS company_financials_batch ON _company_financials(batch_id);

CREATE TABLE IF NOT EXISTS _company_financial_metrics (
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
CREATE INDEX IF NOT EXISTS company_financial_metrics_date
  ON _company_financial_metrics(symbol, filed_date, metric_key);
CREATE INDEX IF NOT EXISTS company_financial_metrics_batch
  ON _company_financial_metrics(batch_id);

CREATE TABLE IF NOT EXISTS _financial_batches (
  batch_id TEXT PRIMARY KEY,
  created_at TEXT NOT NULL,
  reported_by TEXT NOT NULL,
  summary TEXT NOT NULL,
  snapshot TEXT NOT NULL CHECK(json_valid(snapshot)),
  undone INTEGER NOT NULL CHECK(undone IN (0,1))
) STRICT;

-- User brokerage portfolio snapshots, latest holdings, multi-currency cash, and atomic undo log.
CREATE TABLE IF NOT EXISTS _portfolio_snapshots (
  account_key TEXT NOT NULL,
  as_of TEXT NOT NULL,
  broker TEXT NOT NULL,
  account_id TEXT NOT NULL,
  account_name TEXT NOT NULL,
  account_type TEXT NOT NULL CHECK(account_type IN ('cash','margin','ira','paper','other')),
  base_currency TEXT NOT NULL,
  net_liquidation REAL,
  total_cash REAL,
  market_value REAL,
  unrealized_pnl REAL,
  realized_pnl REAL,
  day_pnl REAL,
  buying_power REAL,
  twr_pct REAL,
  positions_count INTEGER NOT NULL CHECK(positions_count >= 0),
  source_provider TEXT NOT NULL,
  notes TEXT NOT NULL,
  batch_id TEXT NOT NULL,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(account_key, as_of)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS portfolio_snapshots_date ON _portfolio_snapshots(as_of);
CREATE INDEX IF NOT EXISTS portfolio_snapshots_batch ON _portfolio_snapshots(batch_id);

CREATE TABLE IF NOT EXISTS _portfolio_holdings (
  account_key TEXT NOT NULL,
  position_key TEXT NOT NULL,
  broker TEXT NOT NULL,
  account_id TEXT NOT NULL,
  symbol TEXT NOT NULL,
  underlying TEXT NOT NULL,
  name TEXT NOT NULL,
  asset_class TEXT NOT NULL CHECK(asset_class IN ('equity','etf','option','bond','cash','crypto','fund','other')),
  market TEXT NOT NULL CHECK(market IN ('US','HK','CN','SG','JP','EU','GLOBAL','OTHER')),
  currency TEXT NOT NULL,
  quantity REAL NOT NULL,
  avg_cost REAL,
  market_price REAL,
  cost_basis REAL,
  market_value REAL,
  unrealized_pnl REAL,
  unrealized_pnl_pct REAL,
  day_pnl REAL,
  weight_pct REAL,
  expiry TEXT,
  strike REAL,
  put_call TEXT CHECK(put_call IS NULL OR put_call IN ('C','P')),
  as_of TEXT NOT NULL,
  batch_id TEXT NOT NULL,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(account_key, position_key)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS portfolio_holdings_symbol ON _portfolio_holdings(symbol);
CREATE INDEX IF NOT EXISTS portfolio_holdings_underlying ON _portfolio_holdings(underlying);
CREATE INDEX IF NOT EXISTS portfolio_holdings_batch ON _portfolio_holdings(batch_id);

-- Historical daily portfolio holdings snapshots for Point-in-Time journal & exit attribution.
CREATE TABLE IF NOT EXISTS _portfolio_holdings_history (
  account_key TEXT NOT NULL,
  as_of TEXT NOT NULL,
  position_key TEXT NOT NULL,
  broker TEXT NOT NULL,
  account_id TEXT NOT NULL,
  symbol TEXT NOT NULL,
  asset_class TEXT NOT NULL CHECK(asset_class IN ('equity','etf','option','bond','cash','crypto','fund','other')),
  market TEXT NOT NULL CHECK(market IN ('US','HK','CN','SG','JP','EU','GLOBAL','OTHER')),
  currency TEXT NOT NULL,
  quantity REAL NOT NULL,
  market_value REAL,
  weight_pct REAL,
  unrealized_pnl REAL,
  unrealized_pnl_pct REAL,
  batch_id TEXT NOT NULL,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(account_key, as_of, position_key)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS portfolio_holdings_history_symbol
  ON _portfolio_holdings_history(symbol, as_of);
CREATE INDEX IF NOT EXISTS portfolio_holdings_history_batch
  ON _portfolio_holdings_history(batch_id);

-- Tracks (account_key, as_of) dates whose complete holdings state was captured
-- (distinguishing captured 0-holding syncs from legacy pre-v8 snapshots with unknown holdings).
CREATE TABLE IF NOT EXISTS _portfolio_holdings_history_days (
  account_key TEXT NOT NULL,
  as_of TEXT NOT NULL,
  batch_id TEXT NOT NULL,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(account_key, as_of)
) STRICT, WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS _portfolio_cash (
  account_key TEXT NOT NULL,
  currency TEXT NOT NULL,
  broker TEXT NOT NULL,
  account_id TEXT NOT NULL,
  amount REAL NOT NULL,
  base_equivalent REAL,
  as_of TEXT NOT NULL,
  batch_id TEXT NOT NULL,
  observed_at TEXT NOT NULL,
  PRIMARY KEY(account_key, currency)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS portfolio_cash_batch ON _portfolio_cash(batch_id);

CREATE TABLE IF NOT EXISTS _portfolio_batches (
  batch_id TEXT PRIMARY KEY,
  created_at TEXT NOT NULL,
  account_key TEXT NOT NULL,
  broker TEXT NOT NULL,
  reported_by TEXT NOT NULL,
  summary TEXT NOT NULL,
  snapshot TEXT NOT NULL CHECK(json_valid(snapshot)),
  undone INTEGER NOT NULL CHECK(undone IN (0,1))
) STRICT;
CREATE INDEX IF NOT EXISTS portfolio_batches_account ON _portfolio_batches(account_key, undone);

-- Append-only versioned target portfolio plans with EWMA risk and policy evaluation snapshots.
CREATE TABLE IF NOT EXISTS _portfolio_plans (
  id TEXT NOT NULL,
  revision INTEGER NOT NULL CHECK(revision > 0),
  account_scope TEXT NOT NULL,
  title TEXT NOT NULL,
  base_as_of TEXT NOT NULL,
  context_fingerprint TEXT NOT NULL,
  cash_target_weight_pct REAL NOT NULL CHECK(cash_target_weight_pct >= 0.0 AND cash_target_weight_pct <= 100.0),
  allocations_json TEXT NOT NULL CHECK(json_valid(allocations_json)),
  rationale TEXT NOT NULL,
  risk_snapshot_json TEXT NOT NULL CHECK(json_valid(risk_snapshot_json)),
  policy_eval_json TEXT NOT NULL CHECK(json_valid(policy_eval_json)),
  status TEXT NOT NULL CHECK(status IN ('active','archived')),
  created_at TEXT NOT NULL,
  PRIMARY KEY (id, revision)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS portfolio_plans_scope ON _portfolio_plans(account_scope, created_at DESC);
CREATE TRIGGER IF NOT EXISTS freeze_portfolio_plans_update
BEFORE UPDATE ON _portfolio_plans
BEGIN
  SELECT RAISE(ABORT, '_portfolio_plans rows are immutable');
END;

-- Internal SEC identity map. Never exposed to model SQL.
CREATE TABLE IF NOT EXISTS _sec_issuers (
  symbol TEXT PRIMARY KEY, cik INTEGER NOT NULL CHECK(cik > 0)
) STRICT;
CREATE TABLE IF NOT EXISTS _filing_issuers (
  symbol TEXT PRIMARY KEY, cik INTEGER NOT NULL CHECK(cik > 0)
) STRICT;
