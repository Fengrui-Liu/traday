-- Local workspace database for traday (boards, methods, journal, news, and scoped CLI chat links).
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
CREATE TRIGGER IF NOT EXISTS freeze_method_versions_update
BEFORE UPDATE ON method_versions
BEGIN
  SELECT RAISE(ABORT, 'method_versions rows are immutable');
END;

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
CREATE TRIGGER IF NOT EXISTS freeze_journal_entry_versions_update
BEFORE UPDATE ON journal_entry_versions
BEGIN
  SELECT RAISE(ABORT, 'journal_entry_versions rows are immutable');
END;
CREATE INDEX IF NOT EXISTS idx_journal_entry_symbol_date
  ON journal_entry_versions(symbol, session_date);
CREATE INDEX IF NOT EXISTS idx_journal_entry_date
  ON journal_entry_versions(session_date);

CREATE TABLE IF NOT EXISTS journal_days (
  session_date TEXT PRIMARY KEY,
  document TEXT NOT NULL CHECK(json_valid(document))
) STRICT;

-- Append-only revision history for daily macro judgments and shared events.
CREATE TABLE IF NOT EXISTS journal_day_versions (
  session_date TEXT NOT NULL,
  revision INTEGER NOT NULL CHECK(revision > 0),
  document TEXT NOT NULL CHECK(json_valid(document)),
  PRIMARY KEY (session_date, revision)
) STRICT;
CREATE TRIGGER IF NOT EXISTS freeze_journal_day_versions_update
BEFORE UPDATE ON journal_day_versions
BEGIN
  SELECT RAISE(ABORT, 'journal_day_versions rows are immutable');
END;

-- Universal immutable provenance & cross-entity reference graph.
CREATE TABLE IF NOT EXISTS entity_links (
  id TEXT PRIMARY KEY,
  from_kind TEXT NOT NULL CHECK(from_kind IN ('journal_entry','journal_day','method','portfolio_plan','news','filing','event')),
  from_id TEXT NOT NULL,
  from_rev INTEGER NOT NULL CHECK(from_rev >= 0),
  to_kind TEXT NOT NULL CHECK(to_kind IN ('journal_entry','journal_day','method','portfolio_plan','news','filing','event')),
  to_id TEXT NOT NULL,
  to_rev INTEGER NOT NULL CHECK(to_rev >= 0),
  relation TEXT NOT NULL CHECK(relation IN ('applies_method','ignores_method','supports','refutes','cites_evidence','transmits_event','supersedes','backs_allocation')),
  note TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE(from_kind, from_id, from_rev, to_kind, to_id, to_rev, relation)
) STRICT;
CREATE INDEX IF NOT EXISTS idx_entity_links_from
  ON entity_links(from_kind, from_id);
CREATE INDEX IF NOT EXISTS idx_entity_links_to
  ON entity_links(to_kind, to_id);
CREATE INDEX IF NOT EXISTS idx_entity_links_relation
  ON entity_links(relation, from_kind, from_id);
CREATE TRIGGER IF NOT EXISTS freeze_entity_links_update
BEFORE UPDATE ON entity_links
BEGIN
  SELECT RAISE(ABORT, 'entity_links rows are immutable');
END;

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

-- User-editable investment research protocol prompt injected into model instructions.
CREATE TABLE IF NOT EXISTS research_protocol (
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
