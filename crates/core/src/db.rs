//! SQLite storage with forward-only migrations.

use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use rusqlite::Connection;

use crate::error::CoreResult;

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

/// Each entry runs once, in order; `PRAGMA user_version` records progress.
const MIGRATIONS: &[&str] = &[
    // 1: initial schema
    r#"
    CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);

    CREATE TABLE http_cache (
        key TEXT PRIMARY KEY,
        body TEXT NOT NULL,
        fetched_at INTEGER NOT NULL,
        expires_at INTEGER NOT NULL
    );

    -- Titles the user interacted with; keeps enough metadata to show cards offline.
    CREATE TABLE titles (
        id TEXT PRIMARY KEY,           -- imdb id (tt...) or provider-scoped id
        type TEXT NOT NULL,            -- movie | series
        name TEXT NOT NULL,
        year TEXT,
        poster TEXT,
        background TEXT,
        genres TEXT,                   -- JSON array
        rating TEXT,
        updated_at INTEGER NOT NULL
    );
    CREATE INDEX titles_name ON titles(name);

    CREATE TABLE watchlist (title_id TEXT PRIMARY KEY, added_at INTEGER NOT NULL);
    CREATE TABLE favorites (title_id TEXT PRIMARY KEY, added_at INTEGER NOT NULL);

    CREATE TABLE collections (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        description TEXT,
        created_at INTEGER NOT NULL
    );
    CREATE TABLE collection_items (
        collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
        title_id TEXT NOT NULL,
        added_at INTEGER NOT NULL,
        PRIMARY KEY (collection_id, title_id)
    );

    -- Playback progress per video. video_id is the title id for movies and
    -- "tt...:season:episode" for episodes.
    CREATE TABLE progress (
        video_id TEXT PRIMARY KEY,
        title_id TEXT NOT NULL,
        season INTEGER,
        episode INTEGER,
        position REAL NOT NULL,
        duration REAL NOT NULL,
        completed INTEGER NOT NULL DEFAULT 0,
        source_key TEXT,
        updated_at INTEGER NOT NULL
    );
    CREATE INDEX progress_title ON progress(title_id, updated_at);

    CREATE TABLE play_history (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        video_id TEXT NOT NULL,
        title_id TEXT NOT NULL,
        played_at INTEGER NOT NULL
    );

    CREATE TABLE search_history (query TEXT PRIMARY KEY, searched_at INTEGER NOT NULL);

    CREATE TABLE plugins (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL,            -- builtin | stremio
        manifest_url TEXT,
        manifest TEXT NOT NULL,        -- JSON
        enabled INTEGER NOT NULL DEFAULT 1,
        priority INTEGER NOT NULL DEFAULT 100,
        config TEXT NOT NULL DEFAULT '{}',
        installed_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        last_error TEXT
    );

    CREATE TABLE provider_stats (
        provider_id TEXT PRIMARY KEY,
        successes INTEGER NOT NULL DEFAULT 0,
        failures INTEGER NOT NULL DEFAULT 0,
        avg_latency_ms REAL
    );

    CREATE TABLE downloads (
        id TEXT PRIMARY KEY,
        state TEXT NOT NULL,           -- queued | downloading | paused | completed | failed | canceled
        url TEXT NOT NULL,
        headers TEXT NOT NULL DEFAULT '{}',
        file_path TEXT NOT NULL,
        title_id TEXT,
        video_id TEXT,
        kind TEXT NOT NULL,            -- movie | episode | other
        title TEXT NOT NULL,
        subtitle TEXT,
        season INTEGER,
        episode INTEGER,
        poster TEXT,
        quality TEXT,
        provider TEXT,
        bytes_done INTEGER NOT NULL DEFAULT 0,
        bytes_total INTEGER,
        error TEXT,
        attempts INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        completed_at INTEGER,
        meta TEXT NOT NULL DEFAULT '{}'
    );

    CREATE TABLE library_roots (path TEXT PRIMARY KEY, added_at INTEGER NOT NULL, last_scan INTEGER);
    CREATE TABLE library_items (
        path TEXT PRIMARY KEY,
        root TEXT NOT NULL,
        size INTEGER NOT NULL,
        mtime INTEGER NOT NULL,
        kind TEXT NOT NULL,            -- movie | episode | other
        parsed_title TEXT NOT NULL,
        year INTEGER,
        season INTEGER,
        episode INTEGER,
        title_id TEXT,                 -- matched imdb id
        match_name TEXT,
        poster TEXT,
        added_at INTEGER NOT NULL,
        probe TEXT
    );
    CREATE INDEX library_items_title ON library_items(title_id, season, episode);
    "#,
];

impl Db {
    pub fn open(path: &Path) -> CoreResult<Self> {
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> CoreResult<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> CoreResult<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;",
        )?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            tracing::info!("applying database migration {}", i + 1);
            conn.execute_batch(&format!("BEGIN; {sql}; PRAGMA user_version = {}; COMMIT;", i + 1))?;
        }
        Ok(Self { conn: Arc::new(Mutex::new(conn)) })
    }

    /// Run a closure with the connection. Calls are short; heavy work runs on
    /// a blocking thread via [`Db::run`].
    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> CoreResult<T> {
        let conn = self.conn.lock();
        Ok(f(&conn)?)
    }

    pub async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> CoreResult<T> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || db.with(f))
            .await
            .map_err(|e| crate::error::CoreError::Internal(e.to_string()))?
    }
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_and_are_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.db");
        Db::open(&p).unwrap();
        let db = Db::open(&p).unwrap();
        let v: i64 = db.with(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0))).unwrap();
        assert_eq!(v as usize, MIGRATIONS.len());
    }
}
