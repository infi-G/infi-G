//! Browse cache storage and the read-only settings lookup (DECISION #21, B3.3).
//!
//! The cache table holds one serialised shelf feed per
//! `(kind, region, language)` with `fetched_at` / `fresh_until` /
//! `stale_until`; freshness is decided by the caller on read, exactly like
//! `stream_cache`. Settings are only ever read here: region/language
//! resolution must never write `gl` or `formData.selectedValues` back into
//! the settings table.

use sqlx::Row;

use crate::db::Database;
use crate::error::{AppError, ErrorSource};

/// One cached browse feed row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowseCacheRow {
    pub feed_json: String,
    pub fetched_at: i64,
    pub fresh_until: i64,
    pub stale_until: i64,
}

fn storage_error(context: &str, error: sqlx::Error) -> AppError {
    AppError::permanent(
        ErrorSource::Storage,
        format!("{context}: {error}"),
        None,
    )
}

/// Read the cached feed for a key, if one exists regardless of age. The
/// caller decides freshness from the returned timestamps.
pub async fn browse_cache_get(
    db: &Database,
    kind: &str,
    region: &str,
    language: &str,
) -> Result<Option<BrowseCacheRow>, AppError> {
    let row = sqlx::query(
        "SELECT feed_json, fetched_at, fresh_until, stale_until \
         FROM browse_cache \
         WHERE kind = ?1 AND region = ?2 AND language = ?3",
    )
    .bind(kind)
    .bind(region)
    .bind(language)
    .fetch_optional(db.reader())
    .await
    .map_err(|error| storage_error("browse cache read failed", error))?;

    Ok(row.map(|row| BrowseCacheRow {
        feed_json: row.get("feed_json"),
        fetched_at: row.get("fetched_at"),
        fresh_until: row.get("fresh_until"),
        stale_until: row.get("stale_until"),
    }))
}

/// Insert or replace the cached feed for a key.
pub async fn browse_cache_put(
    db: &Database,
    kind: &str,
    region: &str,
    language: &str,
    row: &BrowseCacheRow,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO browse_cache \
         (kind, region, language, feed_json, fetched_at, fresh_until, stale_until) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT(kind, region, language) DO UPDATE SET \
             feed_json = excluded.feed_json, \
             fetched_at = excluded.fetched_at, \
             fresh_until = excluded.fresh_until, \
             stale_until = excluded.stale_until",
    )
    .bind(kind)
    .bind(region)
    .bind(language)
    .bind(&row.feed_json)
    .bind(row.fetched_at)
    .bind(row.fresh_until)
    .bind(row.stale_until)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("browse cache write failed", error))?;

    Ok(())
}

/// Read one setting value. Read-only by design: region resolution uses this
/// and must never persist a derived `gl`/`hl` back into settings.
pub async fn get_setting(db: &Database, key: &str) -> Result<Option<String>, AppError> {
    sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1")
        .bind(key)
        .fetch_optional(db.reader())
        .await
        .map_err(|error| storage_error("settings read failed", error))
}

/// Write or remove one user-selectable setting (used by the country picker).
/// `None` removes the row so locale resolution falls back to the system.
pub async fn set_setting(db: &Database, key: &str, value: Option<&str>) -> Result<(), AppError> {
    match value {
        Some(value) => {
            sqlx::query(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )
            .bind(key)
            .bind(value)
            .execute(db.writer())
            .await
            .map_err(|error| storage_error("settings write failed", error))?;
        }
        None => {
            sqlx::query("DELETE FROM settings WHERE key = ?1")
                .bind(key)
                .execute(db.writer())
                .await
                .map_err(|error| storage_error("settings delete failed", error))?;
        }
    }
    Ok(())
}

/// Drop every cached browse feed so the next Home/Charts load fetches fresh
/// recommendations for the newly selected country.
pub async fn browse_cache_clear(db: &Database) -> Result<(), AppError> {
    sqlx::query("DELETE FROM browse_cache")
        .execute(db.writer())
        .await
        .map_err(|error| storage_error("browse cache clear failed", error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_database;

    #[tokio::test]
    async fn cache_round_trips_and_replaces_by_key() {
        let db = temp_database().await;

        browse_cache_put(&db, "home", "IN", "en", &BrowseCacheRow { feed_json: "{\"v\":1}".to_owned(), fetched_at: 100, fresh_until: 200, stale_until: 300 })
            .await
            .expect("put");
        browse_cache_put(&db, "home", "US", "en", &BrowseCacheRow { feed_json: "{\"v\":2}".to_owned(), fetched_at: 100, fresh_until: 200, stale_until: 300 })
            .await
            .expect("put other region");

        let row = browse_cache_get(&db, "home", "IN", "en")
            .await
            .expect("get")
            .expect("row");
        assert_eq!(row.feed_json, "{\"v\":1}");
        assert_eq!((row.fetched_at, row.fresh_until, row.stale_until), (100, 200, 300));

        browse_cache_put(&db, "home", "IN", "en", &BrowseCacheRow { feed_json: "{\"v\":3}".to_owned(), fetched_at: 400, fresh_until: 500, stale_until: 600 })
            .await
            .expect("replace");
        let row = browse_cache_get(&db, "home", "IN", "en")
            .await
            .expect("get replaced")
            .expect("row");
        assert_eq!(row.feed_json, "{\"v\":3}");
        assert_eq!(row.fetched_at, 400);

        assert!(
            browse_cache_get(&db, "charts", "IN", "en")
                .await
                .expect("miss")
                .is_none()
        );
    }

    #[tokio::test]
    async fn migration_is_idempotent_and_keeps_rows() {
        let db = temp_database().await;
        browse_cache_put(&db, "home", "IN", "en", &BrowseCacheRow { feed_json: "{\"v\":1}".to_owned(), fetched_at: 100, fresh_until: 200, stale_until: 300 })
            .await
            .expect("put");

        // Re-running the embedded migrations must succeed and keep the row.
        db.migrate().await.expect("second migrate");

        let row = browse_cache_get(&db, "home", "IN", "en")
            .await
            .expect("get after remigrate")
            .expect("row survives");
        assert_eq!(row.feed_json, "{\"v\":1}");
    }

    #[tokio::test]
    async fn set_setting_writes_replaces_and_removes_the_row() {
        let db = temp_database().await;
        set_setting(&db, "region", Some("IN")).await.expect("set");
        assert_eq!(get_setting(&db, "region").await.expect("read"), Some("IN".to_owned()));
        set_setting(&db, "region", Some("US")).await.expect("replace");
        assert_eq!(get_setting(&db, "region").await.expect("read"), Some("US".to_owned()));
        set_setting(&db, "region", None).await.expect("remove");
        assert_eq!(get_setting(&db, "region").await.expect("read"), None);
    }

    #[tokio::test]
    async fn settings_reads_never_write() {
        let db = temp_database().await;

        assert_eq!(get_setting(&db, "region").await.expect("read"), None);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settings")
            .fetch_one(db.reader())
            .await
            .expect("count");
        assert_eq!(count, 0, "a settings read must not create rows");
    }
}
