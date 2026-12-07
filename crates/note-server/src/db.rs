//! SQLite storage: schema, connection pool and small row helpers.
//!
//! Ids are UUID strings, timestamps RFC 3339 UTC strings with milliseconds (so they sort
//! as text), dates `YYYY-MM-DD`. Access rules are enforced in the handlers (see
//! `access.rs`).

use std::path::Path;
use std::str::FromStr;

use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use uuid::Uuid;

use crate::error::{ApiResult, AppError};

/// Schema migrations, applied in order; `PRAGMA user_version` counts the applied ones.
const MIGRATIONS: &[&str] = &[r#"
CREATE TABLE users (
  id TEXT PRIMARY KEY,
  email TEXT NOT NULL UNIQUE CHECK (email = lower(email) AND instr(email, '@') > 1),
  name TEXT NOT NULL DEFAULT '',
  password_hash TEXT NOT NULL,
  avatar TEXT,
  created_at TEXT NOT NULL
);

CREATE TABLE sessions (
  token_hash TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
  created_at TEXT NOT NULL,
  last_used_at TEXT NOT NULL
);
CREATE INDEX sessions_user ON sessions (user_id);

-- With rows, only these emails may create an account (see SETUP in the README).
CREATE TABLE signup_allowlist (
  email TEXT PRIMARY KEY CHECK (email = lower(email)),
  created_at TEXT NOT NULL
);

CREATE TABLE workspaces (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL CHECK (length(trim(name)) > 0),
  icon TEXT,
  created_by TEXT REFERENCES users (id) ON DELETE SET NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE workspace_members (
  workspace_id TEXT NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
  user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
  role TEXT NOT NULL CHECK (role IN ('owner', 'editor', 'viewer')),
  created_at TEXT NOT NULL,
  PRIMARY KEY (workspace_id, user_id)
);
CREATE INDEX workspace_members_user ON workspace_members (user_id);

CREATE TABLE workspace_invites (
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
  token TEXT NOT NULL UNIQUE,
  role TEXT NOT NULL CHECK (role IN ('editor', 'viewer')),
  email TEXT,
  created_by TEXT REFERENCES users (id) ON DELETE SET NULL,
  expires_at TEXT NOT NULL,
  accepted_by TEXT REFERENCES users (id) ON DELETE SET NULL,
  accepted_at TEXT,
  revoked_at TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX workspace_invites_ws ON workspace_invites (workspace_id);

CREATE TABLE pages (
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
  parent_id TEXT REFERENCES pages (id) ON DELETE CASCADE,
  title TEXT NOT NULL DEFAULT '',
  icon TEXT,
  position TEXT NOT NULL,
  created_by TEXT REFERENCES users (id) ON DELETE SET NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  deleted_at TEXT,
  daily_date TEXT,
  daily_root INTEGER NOT NULL DEFAULT 0,
  content_text TEXT NOT NULL DEFAULT ''
);
CREATE INDEX pages_tree ON pages (workspace_id, parent_id, position);
CREATE INDEX pages_parent ON pages (parent_id);
CREATE INDEX pages_created_by ON pages (created_by);
-- Daily notes are per person (spec: page sharing §2.5).
CREATE UNIQUE INDEX pages_daily_date_key ON pages (workspace_id, created_by, daily_date)
  WHERE deleted_at IS NULL AND daily_date IS NOT NULL;
CREATE UNIQUE INDEX pages_daily_root_key ON pages (workspace_id, created_by)
  WHERE daily_root = 1 AND deleted_at IS NULL;

-- Page bodies: the full Yjs state.
CREATE TABLE page_docs (
  page_id TEXT PRIMARY KEY REFERENCES pages (id) ON DELETE CASCADE,
  state BLOB NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE page_shares (
  page_id TEXT NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
  email TEXT NOT NULL CHECK (email = lower(email) AND instr(email, '@') > 1 AND length(email) <= 320),
  role TEXT NOT NULL CHECK (role IN ('editor', 'viewer')),
  created_by TEXT REFERENCES users (id) ON DELETE SET NULL,
  created_at TEXT NOT NULL,
  PRIMARY KEY (page_id, email)
);
CREATE INDEX page_shares_email ON page_shares (email);

CREATE TABLE favorites (
  user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
  page_id TEXT NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
  created_at TEXT NOT NULL,
  PRIMARY KEY (user_id, page_id)
);

CREATE TABLE page_links (
  workspace_id TEXT NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
  source_id TEXT NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
  target_id TEXT NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
  PRIMARY KEY (source_id, target_id)
);
CREATE INDEX page_links_target ON page_links (target_id);
CREATE INDEX page_links_ws ON page_links (workspace_id);

CREATE TABLE assets (
  id TEXT PRIMARY KEY,
  workspace_id TEXT REFERENCES workspaces (id) ON DELETE CASCADE,
  page_id TEXT REFERENCES pages (id) ON DELETE SET NULL,
  path TEXT NOT NULL UNIQUE,
  file_name TEXT NOT NULL,
  mime TEXT NOT NULL,
  size INTEGER NOT NULL,
  uploaded_by TEXT REFERENCES users (id) ON DELETE SET NULL,
  created_at TEXT NOT NULL
);
CREATE INDEX assets_page ON assets (page_id);

CREATE TABLE calendar_events (
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
  title TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
  all_day INTEGER NOT NULL,
  starts_at TEXT,
  ends_at TEXT,
  start_date TEXT,
  end_date TEXT,
  page_id TEXT REFERENCES pages (id) ON DELETE SET NULL,
  color TEXT NOT NULL DEFAULT 'default',
  created_by TEXT REFERENCES users (id) ON DELETE SET NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  CHECK ((all_day = 1 AND start_date IS NOT NULL AND end_date >= start_date AND starts_at IS NULL AND ends_at IS NULL)
      OR (all_day = 0 AND starts_at IS NOT NULL AND ends_at >= starts_at AND start_date IS NULL AND end_date IS NULL))
);
CREATE INDEX calendar_events_timed ON calendar_events (workspace_id, starts_at);
CREATE INDEX calendar_events_all_day ON calendar_events (workspace_id, start_date);

-- Sleep, meal and workout logs: the kind-specific fields are JSON (`HealthData`).
CREATE TABLE health_entries (
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
  user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('sleep', 'meal', 'workout')),
  date TEXT NOT NULL,
  note TEXT NOT NULL DEFAULT '',
  data TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX health_entries_ws_date ON health_entries (workspace_id, date);
CREATE INDEX health_entries_user_kind ON health_entries (user_id, kind, date);

CREATE TABLE health_foods (
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
  created_by TEXT REFERENCES users (id) ON DELETE SET NULL,
  name TEXT NOT NULL,
  brand TEXT NOT NULL DEFAULT '',
  unit TEXT NOT NULL CHECK (unit IN ('g', 'ml')),
  serving_amount REAL NOT NULL,
  nutrients TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX health_foods_ws ON health_foods (workspace_id);

-- Full-text search over titles and bodies. The trigram tokenizer matches any substring
-- of three or more characters, which also covers Korean and other CJK text.
CREATE VIRTUAL TABLE page_search USING fts5 (page_id UNINDEXED, title, body, tokenize = 'trigram');
"#, r#"
-- Each page's row in `page_search`, whose `page_id` isn't indexed: finding it by that
-- scanned the whole table, so filling it (a vault read afresh) took time squared.
CREATE TABLE page_search_rows (page_id TEXT PRIMARY KEY, row INTEGER NOT NULL);
INSERT OR REPLACE INTO page_search_rows (page_id, row) SELECT page_id, rowid FROM page_search ORDER BY rowid;
DELETE FROM page_search WHERE rowid NOT IN (SELECT row FROM page_search_rows);
"#, r#"
-- A vault's files as they were when its sync stopped cleanly, so the next start reads only
-- the files changed meanwhile (`vault::resume`); taken out when read, so a crash leaves none.
CREATE TABLE vault_state (key TEXT PRIMARY KEY, value BLOB NOT NULL);
"#, r#"
-- The calendar and daily notes were removed (2026-12-07).
DROP TABLE calendar_events;
DROP INDEX pages_daily_date_key;
DROP INDEX pages_daily_root_key;
ALTER TABLE pages DROP COLUMN daily_date;
ALTER TABLE pages DROP COLUMN daily_root;
"#];

pub type DbPool = Pool<SqliteConnectionManager>;

/// Shared handle to the database.
#[derive(Clone)]
pub struct Db {
    pool: DbPool,
}

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Db> {
        let manager = SqliteConnectionManager::file(path).with_init(|c| {
            c.execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA foreign_keys = ON;
                 PRAGMA busy_timeout = 5000;
                 PRAGMA journal_size_limit = 67108864;",
            )
        });
        let pool = Pool::builder().max_size(8).build(manager)?;
        let mut conn = pool.get()?;
        migrate(&mut conn)?;
        drop(conn);
        Ok(Db { pool })
    }

    /// Runs `f` with a pooled connection on the blocking thread pool.
    pub async fn run<T, F>(&self, f: F) -> ApiResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> ApiResult<T> + Send + 'static,
    {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            let mut conn = pool.get()?;
            f(&mut conn)
        })
        .await?
    }

    /// Runs `f` in a write transaction (taken immediately, so concurrent writers queue
    /// instead of failing on lock upgrade), committing when it returns `Ok`.
    pub async fn write<T, F>(&self, f: F) -> ApiResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction) -> ApiResult<T> + Send + 'static,
    {
        self.run(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let out = f(&tx)?;
            tx.commit()?;
            Ok(out)
        })
        .await
    }

    /// Folds the write-ahead log back into the database and empties it. SQLite does that by
    /// itself only while no reader holds an older snapshot, so through a long reading of a
    /// vault the log only grew (1.6 GB beside a 120 MB database); called after each round of
    /// the vault's sync. Waits for readers as long as `busy_timeout`; a log it couldn't empty
    /// is emptied next time.
    pub async fn checkpoint(&self) {
        let _ = self.run(|c| Ok(c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?)).await;
    }

    /// A connection for synchronous code (CLI commands, tests).
    pub fn conn(&self) -> ApiResult<r2d2::PooledConnection<SqliteConnectionManager>> {
        Ok(self.pool.get()?)
    }
}

fn migrate(conn: &mut Connection) -> anyhow::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Value helpers
// ---------------------------------------------------------------------------

pub fn now() -> DateTime<Utc> {
    Utc::now()
}

pub fn ts(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn now_ts() -> String {
    ts(now())
}

pub fn parse_ts(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).map(|t| t.with_timezone(&Utc)).unwrap_or_default()
}

pub fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

pub fn date_str(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

pub fn id_str(id: Uuid) -> String {
    id.to_string()
}

pub fn parse_id(s: &str) -> Uuid {
    Uuid::from_str(s).unwrap_or_default()
}

/// Reads a UUID column.
pub fn get_id(row: &Row, col: &str) -> rusqlite::Result<Uuid> {
    let s: String = row.get(col)?;
    Ok(parse_id(&s))
}

pub fn get_opt_id(row: &Row, col: &str) -> rusqlite::Result<Option<Uuid>> {
    let s: Option<String> = row.get(col)?;
    Ok(s.map(|s| parse_id(&s)))
}

pub fn get_ts(row: &Row, col: &str) -> rusqlite::Result<DateTime<Utc>> {
    let s: String = row.get(col)?;
    Ok(parse_ts(&s))
}

pub fn get_opt_ts(row: &Row, col: &str) -> rusqlite::Result<Option<DateTime<Utc>>> {
    let s: Option<String> = row.get(col)?;
    Ok(s.map(|s| parse_ts(&s)))
}

pub fn get_opt_date(row: &Row, col: &str) -> rusqlite::Result<Option<NaiveDate>> {
    let s: Option<String> = row.get(col)?;
    Ok(s.and_then(|s| parse_date(&s)))
}

/// `query_row` that maps "no rows" to `None`.
pub fn optional<T>(r: rusqlite::Result<T>) -> ApiResult<Option<T>> {
    r.optional().map_err(AppError::from)
}

/// `?, ?, …` for an `IN (…)` list of `n` values.
pub fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}
