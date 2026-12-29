-- Local workspace database for traday (boards, methods, journal, news, and scoped CLI chat links).
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
CREATE TABLE IF NOT EXISTS dashboard_revisions (
  revision INTEGER PRIMARY KEY,
  operation TEXT NOT NULL UNIQUE,
  parent INTEGER NOT NULL,
  document TEXT NOT NULL CHECK(json_valid(document)),
  undone INTEGER NOT NULL CHECK(undone IN (0,1))
) STRICT;
CREATE TABLE IF NOT EXISTS data_plane (
  id INTEGER PRIMARY KEY CHECK(id=1),
  config TEXT NOT NULL CHECK(json_valid(config))
) STRICT;
CREATE TABLE IF NOT EXISTS settings (
  id INTEGER PRIMARY KEY CHECK(id=1),
  public_quotes INTEGER NOT NULL CHECK(public_quotes IN (0,1))
) STRICT;

-- Independent of dashboard undo. The highest revision is the current method.
CREATE TABLE IF NOT EXISTS method_versions (
  id TEXT NOT NULL,
  revision INTEGER NOT NULL CHECK(revision > 0),
  document TEXT NOT NULL CHECK(json_valid(document)),
  PRIMARY KEY (id, revision)
) STRICT;

-- External CLI providers own transcripts. Only link chats explicitly started in this workspace.
CREATE TABLE IF NOT EXISTS provider_chats (
  chat_id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  scope TEXT NOT NULL,
  remote_id TEXT,
  title TEXT,
  UNIQUE(provider, remote_id)
) STRICT;

-- Per-board independent revision chain for scoped undo without rolling back other boards.
CREATE TABLE IF NOT EXISTS board_revisions (
  board_id TEXT NOT NULL,
  revision INTEGER NOT NULL,
  parent INTEGER NOT NULL,
  board TEXT NOT NULL CHECK(json_valid(board)),
  PRIMARY KEY (board_id, revision)
) STRICT;

-- Personal investment journal: append-only entry revisions, day-level layered records, and tracked tickers.
CREATE TABLE IF NOT EXISTS journal_entry_versions (
  id TEXT NOT NULL,
  revision INTEGER NOT NULL CHECK(revision > 0),
  symbol TEXT NOT NULL,
  session_date TEXT NOT NULL,
  document TEXT NOT NULL CHECK(json_valid(document)),
  PRIMARY KEY (id, revision)
) STRICT;
CREATE INDEX IF NOT EXISTS idx_journal_entry_symbol_date
  ON journal_entry_versions(symbol, session_date);
CREATE INDEX IF NOT EXISTS idx_journal_entry_date
  ON journal_entry_versions(session_date);

CREATE TABLE IF NOT EXISTS journal_days (
  session_date TEXT PRIMARY KEY,
  document TEXT NOT NULL CHECK(json_valid(document))
) STRICT;

CREATE TABLE IF NOT EXISTS journal_tickers (
  symbol TEXT PRIMARY KEY,
  document TEXT NOT NULL CHECK(json_valid(document))
) STRICT;

-- News feed bookmarks / saved clippings and optional custom RSS feeds.
CREATE TABLE IF NOT EXISTS news_saved (
  id TEXT PRIMARY KEY,
  document TEXT NOT NULL CHECK(json_valid(document))
) STRICT;

CREATE TABLE IF NOT EXISTS news_config (
  id INTEGER PRIMARY KEY CHECK(id=1),
  config TEXT NOT NULL CHECK(json_valid(config))
) STRICT;

-- Cached headline & summary translations keyed by (story_id, target locale, translation engine).
CREATE TABLE IF NOT EXISTS news_translations (
  story_id TEXT NOT NULL,
  locale TEXT NOT NULL,
  engine TEXT NOT NULL,
  title TEXT NOT NULL,
  summary TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (story_id, locale, engine)
) STRICT;
