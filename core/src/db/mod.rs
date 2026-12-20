//! SQLite storage.
//!
//! Spec: `8a. CRITICAL CORRECTION: The Connection Architecture`.
//!
//! One writer connection and N read-only connections. A naive single pool
//! lets every task race for the one write lock and produces the notorious
//! 182-second P99 "database is locked" stall; separating the pools took the
//! benchmark from 1.93 s to 83 ms.

use std::path::Path;
use std::time::Duration;

use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous,
};
use sqlx::SqlitePool;

use crate::error::{AppError, ErrorSource};

pub mod browse;
pub mod search;

pub use browse::{
    browse_cache_clear, browse_cache_get, browse_cache_put, get_setting, set_setting,
    BrowseCacheRow,
};
pub use search::{search_local, search_local_albums, search_local_artists};

/// Number of read connections when the device cannot be probed.
const DEFAULT_READERS: u32 = 4;

/// A database handle split into a serialized writer and concurrent readers.
#[derive(Clone)]
pub struct Database {
    writer: SqlitePool,
    reader: SqlitePool,
}

impl Database {
    /// Open (or create) the database, apply pragmas and run migrations.
    pub async fn connect(path: impl AsRef<Path>) -> Result<Self, AppError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(storage_error_from_io)?;
        }

        let base = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(5));

        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            .acquire_timeout(Duration::from_secs(10))
            .connect_with(base)
            .await
            .map_err(storage_error)?;

        let readers = std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(DEFAULT_READERS)
            .max(DEFAULT_READERS);

        let reader = SqlitePoolOptions::new()
            .max_connections(readers)
            .min_connections(1)
            .acquire_timeout(Duration::from_secs(5))
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(path)
                    .read_only(true)
                    .synchronous(SqliteSynchronous::Normal),
            )
            .await
            .map_err(storage_error)?;

        let db = Self { writer, reader };
        db.migrate().await?;
        Ok(db)
    }

    /// Run every embedded migration. Idempotent.
    pub async fn migrate(&self) -> Result<(), AppError> {
        sqlx::migrate!("./migrations")
            .run(&self.writer)
            .await
            .map_err(migrate_error)
    }

    /// Serialized pool: every write goes through here.
    pub fn writer(&self) -> &SqlitePool {
        &self.writer
    }

    /// Read-only pool: concurrent reads.
    pub fn reader(&self) -> &SqlitePool {
        &self.reader
    }

    /// Cheap liveness probe used by Settings → Advanced.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub async fn health_check(&self) -> Result<(), AppError> {
        sqlx::query("SELECT 1")
            .execute(&self.reader)
            .await
            .map(|_| ())
            .map_err(storage_error)
    }
}

fn storage_error(error: sqlx::Error) -> AppError {
    AppError::permanent(ErrorSource::Storage, error.to_string(), None)
}

fn storage_error_from_io(error: std::io::Error) -> AppError {
    AppError::permanent(ErrorSource::Storage, error.to_string(), None)
}

fn migrate_error(error: sqlx::migrate::MigrateError) -> AppError {
    AppError::permanent(ErrorSource::Storage, error.to_string(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn migrates_and_round_trips() {
        let path = std::env::temp_dir().join(format!(
            "infi-g-db-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));

        let db = Database::connect(&path).await.expect("connect");
        db.health_check().await.expect("healthy");

        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('theme', 'dark') \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .execute(db.writer())
        .await
        .expect("write");

        let value: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'theme'")
            .fetch_one(db.reader())
            .await
            .expect("read");

        assert_eq!(value, "dark");

        // The schema keeps its FTS index in sync through triggers.
        sqlx::query(
            "INSERT INTO tracks (id, title, artist, album, duration_ms, source, created_at, updated_at) \
             VALUES ('yt:test', 'Call Me Dil', 'Artist', 'Album', 210000, 'ytm', 0, 0)",
        )
        .execute(db.writer())
        .await
        .expect("insert track");

        let hits: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM tracks_fts WHERE tracks_fts MATCH 'dil'",
        )
        .fetch_one(db.reader())
        .await
        .expect("fts query");
        assert_eq!(hits, 1);

        drop(db);
        let _ = std::fs::remove_file(&path);
    }
}
