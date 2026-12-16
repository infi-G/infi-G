//! The `metadata_cache` store (DECISION #29, B4.3).
//!
//! One row per namespaced track id holding the merged record and its
//! provenance as versioned JSON. Freshness is decided on read; a
//! corrupt or wrong-version row is a miss, never an error. Reads use
//! the reader pool, writes the writer pool; pruning is background work
//! after a write and never runs on the read path.

use sqlx::Row;

use crate::db::Database;
use crate::error::{AppError, ErrorSource};
use crate::metadata::record::MetadataRecord;

/// Cache payload version. A row with any other version is a miss.
pub const METADATA_CACHE_SCHEMA_VERSION: i64 = 1;
/// Positive entries stay fresh for 30 days.
pub const FRESH_SECS: i64 = 30 * 86_400;
/// Positive entries stay usable for 365 days.
pub const USABLE_SECS: i64 = 365 * 86_400;
/// A negative entry (nothing matched) is respected for 24 hours.
pub const NEGATIVE_SECS: i64 = 86_400;
/// Row cap; a background prune after a write brings it to [`PRUNE_TO_ROWS`].
pub const MAX_ROWS: i64 = 20_000;
pub const PRUNE_TO_ROWS: i64 = 18_000;
/// `last_used_at` is written at most once a day per row, in the background.
pub const LAST_USED_INTERVAL_SECS: i64 = 86_400;

/// A usable positive cache entry.
#[derive(Debug, Clone, PartialEq)]
pub struct MetadataCacheEntry {
    pub record: MetadataRecord,
    pub fetched_at: i64,
    pub fresh_until: i64,
    pub stale_until: i64,
    pub last_used_at: i64,
}

impl MetadataCacheEntry {
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn is_stale(&self, now: i64) -> bool {
        now >= self.fresh_until
    }
}

/// What a cache read decided.
#[derive(Debug, Clone, PartialEq)]
pub enum MetadataCacheLookup {
    Hit(Box<MetadataCacheEntry>),
    StaleHit(Box<MetadataCacheEntry>),
    Negative {
        fetched_at: i64,
        negative_until: i64,
    },
    Miss,
}

fn storage_error(context: &str, error: sqlx::Error) -> AppError {
    AppError::permanent(ErrorSource::Storage, format!("{context}: {error}"), None)
}

/// Read the cache for `track_id` as of `now` (unix seconds, injected).
/// When `offline` is true any non-corrupt entry is usable regardless
/// of age.
pub async fn metadata_cache_get(
    db: &Database,
    track_id: &str,
    now: i64,
    offline: bool,
) -> Result<MetadataCacheLookup, AppError> {
    let row = sqlx::query(
        "SELECT schema_version, record_json, fetched_at, fresh_until, \
         stale_until, negative_until, last_used_at \
         FROM metadata_cache WHERE track_id = ?1",
    )
    .bind(track_id)
    .fetch_optional(db.reader())
    .await
    .map_err(|error| storage_error("metadata cache read failed", error))?;

    let Some(row) = row else {
        return Ok(MetadataCacheLookup::Miss);
    };

    let schema_version: i64 = row.get("schema_version");
    if schema_version != METADATA_CACHE_SCHEMA_VERSION {
        tracing::warn!(
            target: "metadata",
            "metadata cache row schema_version {schema_version} is not current; treating as a miss"
        );
        return Ok(MetadataCacheLookup::Miss);
    }

    let fetched_at: i64 = row.get("fetched_at");
    let fresh_until: i64 = row.get("fresh_until");
    let stale_until: i64 = row.get("stale_until");
    let negative_until: Option<i64> = row.get("negative_until");
    let last_used_at: i64 = row.get("last_used_at");
    let record_json: Option<String> = row.get("record_json");

    if now - last_used_at >= LAST_USED_INTERVAL_SECS {
        let owned = track_id.to_owned();
        let writer = db.writer().clone();
        spawn_background(async move {
            let _ = sqlx::query(
                "UPDATE metadata_cache SET last_used_at = ?1 WHERE track_id = ?2",
            )
            .bind(now)
            .bind(owned)
            .execute(&writer)
            .await;
        });
    }

    let Some(record_json) = record_json else {
        let Some(negative_until) = negative_until else {
            tracing::warn!(target: "metadata", "metadata cache negative row without negative_until; treating as a miss");
            return Ok(MetadataCacheLookup::Miss);
        };
        if offline || now < negative_until {
            return Ok(MetadataCacheLookup::Negative {
                fetched_at,
                negative_until,
            });
        }
        return Ok(MetadataCacheLookup::Miss);
    };

    let record: MetadataRecord = match serde_json::from_str(&record_json) {
        Ok(record) => record,
        Err(error) => {
            tracing::warn!(target: "metadata", "metadata cache row unreadable ({error}); treating as a miss");
            return Ok(MetadataCacheLookup::Miss);
        }
    };

    let entry = Box::new(MetadataCacheEntry {
        record,
        fetched_at,
        fresh_until,
        stale_until,
        last_used_at,
    });

    if offline || now < fresh_until {
        return Ok(MetadataCacheLookup::Hit(entry));
    }
    if now < stale_until {
        return Ok(MetadataCacheLookup::StaleHit(entry));
    }
    Ok(MetadataCacheLookup::Miss)
}

/// Store a positive merged record.
pub async fn metadata_cache_put(
    db: &Database,
    track_id: &str,
    record: &MetadataRecord,
    fetched_at: i64,
) -> Result<(), AppError> {
    let record_json = serde_json::to_string(record).map_err(|error| {
        AppError::permanent(
            ErrorSource::Metadata,
            format!("metadata serialise failed: {error}"),
            None,
        )
    })?;
    sqlx::query(
        "INSERT INTO metadata_cache \
         (track_id, schema_version, record_json, fetched_at, fresh_until, \
          stale_until, negative_until, last_used_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?4) \
         ON CONFLICT(track_id) DO UPDATE SET \
             schema_version = excluded.schema_version, \
             record_json = excluded.record_json, \
             fetched_at = excluded.fetched_at, \
             fresh_until = excluded.fresh_until, \
             stale_until = excluded.stale_until, \
             negative_until = NULL, \
             last_used_at = excluded.last_used_at",
    )
    .bind(track_id)
    .bind(METADATA_CACHE_SCHEMA_VERSION)
    .bind(&record_json)
    .bind(fetched_at)
    .bind(fetched_at + FRESH_SECS)
    .bind(fetched_at + USABLE_SECS)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("metadata cache write failed", error))?;

    spawn_prune_if_needed(db.clone());
    Ok(())
}

/// Store a negative result: nothing matched, respected for 24 hours.
pub async fn metadata_cache_put_negative(
    db: &Database,
    track_id: &str,
    fetched_at: i64,
) -> Result<(), AppError> {
    let negative_until = fetched_at + NEGATIVE_SECS;
    sqlx::query(
        "INSERT INTO metadata_cache \
         (track_id, schema_version, record_json, fetched_at, fresh_until, \
          stale_until, negative_until, last_used_at) \
         VALUES (?1, ?2, NULL, ?3, ?3, ?3, ?4, ?3) \
         ON CONFLICT(track_id) DO UPDATE SET \
             schema_version = excluded.schema_version, \
             record_json = NULL, \
             fetched_at = excluded.fetched_at, \
             fresh_until = excluded.fetched_at, \
             stale_until = excluded.stale_until, \
             negative_until = excluded.negative_until, \
             last_used_at = excluded.last_used_at",
    )
    .bind(track_id)
    .bind(METADATA_CACHE_SCHEMA_VERSION)
    .bind(fetched_at)
    .bind(negative_until)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("metadata cache write failed", error))?;

    spawn_prune_if_needed(db.clone());
    Ok(())
}

fn spawn_prune_if_needed(db: Database) {
    let writer = db.writer().clone();
    spawn_background(async move {
        let count: i64 = match sqlx::query_scalar("SELECT COUNT(*) FROM metadata_cache")
            .fetch_one(&writer)
            .await
        {
            Ok(count) => count,
            Err(_) => return,
        };
        if count <= MAX_ROWS {
            return;
        }
        let excess = count - PRUNE_TO_ROWS;
        let _ = sqlx::query(
            "DELETE FROM metadata_cache WHERE track_id IN \
             (SELECT track_id FROM metadata_cache ORDER BY last_used_at ASC LIMIT ?1)",
        )
        .bind(excess)
        .execute(&writer)
        .await;
    });
}

/// Run `work` on a spawned task; a no-op outside a tokio runtime.
fn spawn_background<Fut>(work: Fut)
where
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    handle.spawn(work);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::record::{MetadataFields, MetadataProvenance};
    use crate::test_support::temp_database;

    const NOW: i64 = 1_700_000_000;

    fn sample_record() -> MetadataRecord {
        MetadataRecord {
            fields: MetadataFields {
                album: Some("Whenever You Need Somebody".to_owned()),
                explicit: Some(false),
                ..Default::default()
            },
            provenance: MetadataProvenance::default(),
        }
    }

    #[tokio::test]
    async fn fresh_stale_negative_and_offline_windows() {
        let db = temp_database().await;
        metadata_cache_put(&db, "yt:a", &sample_record(), NOW).await.expect("put");

        let lookup = metadata_cache_get(&db, "yt:a", NOW + 60, false).await.expect("get");
        let MetadataCacheLookup::Hit(entry) = lookup else {
            panic!("expected fresh hit, got {lookup:?}");
        };
        assert_eq!(entry.record.fields.album.as_deref(), Some("Whenever You Need Somebody"));
        assert!(!entry.is_stale(NOW + 60));

        let stale = metadata_cache_get(&db, "yt:a", NOW + 31 * 86_400, false).await.expect("get");
        assert!(matches!(stale, MetadataCacheLookup::StaleHit(_)), "got {stale:?}");

        let long_ago = NOW + 400 * 86_400;
        assert_eq!(
            metadata_cache_get(&db, "yt:a", long_ago, false).await.expect("get"),
            MetadataCacheLookup::Miss
        );
        let offline = metadata_cache_get(&db, "yt:a", long_ago, true).await.expect("get");
        assert!(matches!(offline, MetadataCacheLookup::Hit(_) | MetadataCacheLookup::StaleHit(_)));

        metadata_cache_put_negative(&db, "yt:none", NOW).await.expect("negative");
        let negative = metadata_cache_get(&db, "yt:none", NOW + 3_600, false).await.expect("get");
        assert!(matches!(negative, MetadataCacheLookup::Negative { .. }), "got {negative:?}");
        assert_eq!(
            metadata_cache_get(&db, "yt:none", NOW + 25 * 3_600, false).await.expect("get"),
            MetadataCacheLookup::Miss
        );
        assert_eq!(
            metadata_cache_get(&db, "yt:missing", NOW, false).await.expect("get"),
            MetadataCacheLookup::Miss
        );
    }

    #[tokio::test]
    async fn corrupt_and_wrong_version_rows_are_misses() {
        let db = temp_database().await;
        metadata_cache_put(&db, "yt:corrupt", &sample_record(), NOW).await.expect("put");
        sqlx::query("UPDATE metadata_cache SET record_json = 'not json' WHERE track_id = 'yt:corrupt'")
            .execute(db.writer()).await.expect("corrupt");
        assert_eq!(
            metadata_cache_get(&db, "yt:corrupt", NOW + 60, false).await.expect("get"),
            MetadataCacheLookup::Miss
        );

        metadata_cache_put(&db, "yt:old", &sample_record(), NOW).await.expect("put");
        sqlx::query("UPDATE metadata_cache SET schema_version = 99 WHERE track_id = 'yt:old'")
            .execute(db.writer()).await.expect("version");
        assert_eq!(
            metadata_cache_get(&db, "yt:old", NOW + 60, false).await.expect("get"),
            MetadataCacheLookup::Miss
        );
    }

    #[tokio::test]
    async fn prune_brings_the_table_down_to_the_cap() {
        let db = temp_database().await;
        sqlx::query(
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n <= 20010) \
             INSERT INTO metadata_cache \
             (track_id, schema_version, record_json, fetched_at, fresh_until, \
              stale_until, negative_until, last_used_at) \
             SELECT 'yt:seed-' || n, 1, NULL, 1, 2, 3, 4, n FROM seq",
        )
        .execute(db.writer()).await.expect("seed");

        metadata_cache_put(&db, "yt:a", &sample_record(), NOW).await.expect("put");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM metadata_cache")
                .fetch_one(db.reader()).await.expect("count");
            if count == PRUNE_TO_ROWS {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "prune never ran (count {count})");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    #[tokio::test]
    async fn migration_is_idempotent_and_keeps_rows() {
        let db = temp_database().await;
        metadata_cache_put(&db, "yt:a", &sample_record(), NOW).await.expect("put");
        db.migrate().await.expect("second migrate");
        db.migrate().await.expect("third migrate");
        let lookup = metadata_cache_get(&db, "yt:a", NOW + 60, false).await.expect("get");
        assert!(matches!(lookup, MetadataCacheLookup::Hit(_)), "got {lookup:?}");
    }
}
