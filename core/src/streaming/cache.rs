//! Stream URL cache.
//!
//! Spec: `1 Streaming Playback` → "Cache strategy". YouTube stream URLs live
//! for roughly six hours, and YouTube can invalidate them earlier when it
//! suspects abuse. So rows are trusted for four hours, and a 403 during
//! playback is a cache miss (`invalidate` + re-resolve), never a permanent
//! failure.

use crate::db::Database;
use crate::error::{AppError, ErrorSource};
use crate::streaming::resolve::Client;

/// How long a resolved URL is trusted.
pub const CACHE_TTL_SECS: i64 = 4 * 60 * 60;

/// Hard ceiling from the spec: never keep a URL longer than six hours.
#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
pub const MAX_CACHE_TTL_SECS: i64 = 6 * 60 * 60;

/// One row of `stream_cache`, as handed to the playback engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedStream {
    pub url: String,
    pub client: Client,
    pub resolved_at: i64,
    pub expires_at: i64,
}

/// The `stream_cache` table.
#[derive(Clone)]
pub struct StreamCache {
    db: Database,
}

impl StreamCache {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    /// Look up a still-valid URL. Expired rows are a miss.
    ///
    /// Rows written by a newer build with an unknown `client_used` are also
    /// treated as a miss, so a downgrade degrades rather than misreports.
    pub async fn get(
        &self,
        track_id: &str,
        now_unix: i64,
    ) -> Result<Option<CachedStream>, AppError> {
        let row: Option<(String, String, i64, i64)> = sqlx::query_as(
            "SELECT url, client_used, resolved_at, expires_at FROM stream_cache \
             WHERE track_id = ? AND expires_at > ?",
        )
        .bind(track_id)
        .bind(now_unix)
        .fetch_optional(self.db.reader())
        .await
        .map_err(db_error)?;

        Ok(row.and_then(|(url, client_used, resolved_at, expires_at)| {
            Client::from_stored(&client_used).map(|client| CachedStream {
                url,
                client,
                resolved_at,
                expires_at,
            })
        }))
    }

    /// Store a freshly resolved URL. `expires_at` is always
    /// `now + CACHE_TTL_SECS`, whatever the caller asks for.
    pub async fn put(
        &self,
        track_id: &str,
        url: &str,
        client: Client,
        now_unix: i64,
    ) -> Result<CachedStream, AppError> {
        let expires_at = now_unix + CACHE_TTL_SECS;

        sqlx::query(
            "INSERT OR REPLACE INTO stream_cache \
             (track_id, url, client_used, resolved_at, expires_at) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(track_id)
        .bind(url)
        .bind(client.as_str())
        .bind(now_unix)
        .bind(expires_at)
        .execute(self.db.writer())
        .await
        .map_err(db_error)?;

        Ok(CachedStream {
            url: url.to_owned(),
            client,
            resolved_at: now_unix,
            expires_at,
        })
    }

    /// Drop a row after a 403 during playback, so the next resolve is fresh.
    pub async fn invalidate(&self, track_id: &str) -> Result<(), AppError> {
        sqlx::query("DELETE FROM stream_cache WHERE track_id = ?")
            .bind(track_id)
            .execute(self.db.writer())
            .await
            .map(|_| ())
            .map_err(db_error)
    }

    /// Delete expired rows. Called on startup and on idle.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub async fn prune_expired(&self, now_unix: i64) -> Result<u64, AppError> {
        sqlx::query("DELETE FROM stream_cache WHERE expires_at <= ?")
            .bind(now_unix)
            .execute(self.db.writer())
            .await
            .map(|done| done.rows_affected())
            .map_err(db_error)
    }
}

fn db_error(error: sqlx::Error) -> AppError {
    AppError::permanent(ErrorSource::Storage, error.to_string(), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_database;

    #[tokio::test]
    async fn round_trips_a_url_until_it_expires() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let now = 1_000_000;
        cache
            .put("yt:abc", "https://rr1.example/audio", Client::WebRemix, now)
            .await
            .expect("put");

        let hit = cache.get("yt:abc", now + 60).await.expect("get");
        let hit = hit.expect("still valid");
        assert_eq!(hit.url, "https://rr1.example/audio");
        assert_eq!(hit.client, Client::WebRemix);
        assert_eq!(hit.expires_at, now + CACHE_TTL_SECS);

        // One second past the TTL is a miss.
        let expired = cache.get("yt:abc", now + CACHE_TTL_SECS).await.expect("get");
        assert!(expired.is_none());
    }

    #[tokio::test]
    async fn invalidate_and_prune_remove_rows() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        cache
            .put("yt:a", "https://a", Client::AndroidVr, 100)
            .await
            .expect("put a");
        cache
            .put("yt:b", "https://b", Client::YtDlp, 100)
            .await
            .expect("put b");

        cache.invalidate("yt:a").await.expect("invalidate");
        assert!(cache.get("yt:a", 200).await.expect("get").is_none());

        let pruned = cache
            .prune_expired(cache_now_after_ttl())
            .await
            .expect("prune");
        assert_eq!(pruned, 1);
        assert!(cache.get("yt:b", 200).await.expect("get").is_none());
    }

    fn cache_now_after_ttl() -> i64 {
        100 + CACHE_TTL_SECS
    }
}
