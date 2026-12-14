//! The `lyrics_cache` store (DECISION #28, B4.2).
//!
//! One row per namespaced track id holds the winner and the runner-up
//! with their source, granularity and score breakdown. Freshness is
//! decided on read from the stored timestamps; a corrupt or
//! wrong-version row is a miss, never an error. Reads use the reader
//! pool, writes the writer pool, and background work (last-used stamps,
//! pruning) is spawned so no write ever waits on the returned answer.

use sqlx::Row;

use crate::db::Database;
use crate::error::{AppError, ErrorSource};
use crate::lyrics::model::Lyrics;

/// Cache payload version. A row with any other version is a miss.
pub const LYRICS_CACHE_SCHEMA_VERSION: i64 = 1;
/// Positive entries stay fresh for 30 days.
pub const FRESH_SECS: i64 = 30 * 86_400;
/// Positive entries stay usable for 365 days.
pub const USABLE_SECS: i64 = 365 * 86_400;
/// A negative entry (nothing passed) is respected for 24 hours.
pub const NEGATIVE_SECS: i64 = 86_400;
/// Accepted drift between the cached audio length and the current one.
pub const DURATION_TOLERANCE_MS: i64 = 3_000;
/// A revalidation replaces the winner only when it scores at least this
/// many points more (DECISION #28).
pub const REVALIDATION_MARGIN: i64 = 5;
/// Row cap; a background prune after a write brings the table down to
/// [`PRUNE_TO_ROWS`] by least recent use.
pub const MAX_ROWS: i64 = 5_000;
pub const PRUNE_TO_ROWS: i64 = 4_500;
/// `last_used_at` is written at most once a day per row, in the background.
pub const LAST_USED_INTERVAL_SECS: i64 = 86_400;

/// A usable positive cache entry.
#[derive(Debug, Clone, PartialEq)]
pub struct LyricsCacheEntry {
    pub winner: Lyrics,
    pub runner_up: Option<Lyrics>,
    pub audio_ms: Option<i64>,
    pub fetched_at: i64,
    pub fresh_until: i64,
    pub stale_until: i64,
    pub last_used_at: i64,
}

impl LyricsCacheEntry {
    pub fn is_stale(&self, now: i64) -> bool {
        now >= self.fresh_until
    }
}

/// What a cache read decided. Freshness is decided on read (DECISION #28).
#[derive(Debug, Clone, PartialEq)]
pub enum LyricsCacheLookup {
    /// Usable and inside its fresh window.
    Hit(Box<LyricsCacheEntry>),
    /// Usable but past its fresh window: return it now, revalidate in the
    /// background (the caller in #27 owns the revalidation).
    StaleHit(Box<LyricsCacheEntry>),
    /// Nothing passed last time and the negative window is still open.
    Negative {
        fetched_at: i64,
        negative_until: i64,
        audio_ms: Option<i64>,
    },
    /// No usable entry: the caller runs the fan-out (#27).
    Miss,
}

fn storage_error(context: &str, error: sqlx::Error) -> AppError {
    AppError::permanent(
        ErrorSource::Storage,
        format!("{context}: {error}"),
        None,
    )
}

fn duration_miss(cached: Option<i64>, current: Option<i64>) -> bool {
    match (cached, current) {
        (Some(cached), Some(current)) => (cached - current).abs() > DURATION_TOLERANCE_MS,
        _ => false,
    }
}

/// Read the cache for `track_id` as of `now` (unix seconds, injected so
/// tests control the clock). `audio_ms` is the currently known audio
/// length; a difference over [`DURATION_TOLERANCE_MS`] from the length
/// the entry was chosen for is a miss. When `offline` is true any
/// non-corrupt entry is usable regardless of age.
pub async fn lyrics_cache_get(
    db: &Database,
    track_id: &str,
    audio_ms: Option<i64>,
    now: i64,
    offline: bool,
) -> Result<LyricsCacheLookup, AppError> {
    let row = sqlx::query(
        "SELECT schema_version, winner_json, runner_up_json, audio_ms, \
         fetched_at, fresh_until, stale_until, negative_until, last_used_at \
         FROM lyrics_cache WHERE track_id = ?1",
    )
    .bind(track_id)
    .fetch_optional(db.reader())
    .await
    .map_err(|error| storage_error("lyrics cache read failed", error))?;

    let Some(row) = row else {
        return Ok(LyricsCacheLookup::Miss);
    };

    let schema_version: i64 = row.get("schema_version");
    if schema_version != LYRICS_CACHE_SCHEMA_VERSION {
        tracing::warn!(
            target: "lyrics",
            "lyrics cache row schema_version {schema_version} is not current; treating as a miss"
        );
        return Ok(LyricsCacheLookup::Miss);
    }

    let cached_audio_ms: Option<i64> = row.get("audio_ms");
    let fetched_at: i64 = row.get("fetched_at");
    let fresh_until: i64 = row.get("fresh_until");
    let stale_until: i64 = row.get("stale_until");
    let negative_until: Option<i64> = row.get("negative_until");
    let last_used_at: i64 = row.get("last_used_at");
    let winner_json: Option<String> = row.get("winner_json");
    let runner_up_json: Option<String> = row.get("runner_up_json");

    // Background last-used stamp: at most once a day, never on the answer.
    if now - last_used_at >= LAST_USED_INTERVAL_SECS {
        let owned = track_id.to_owned();
        let writer = db.writer().clone();
        spawn_background(async move {
            let _ = sqlx::query(
                "UPDATE lyrics_cache SET last_used_at = ?1 WHERE track_id = ?2",
            )
            .bind(now)
            .bind(owned)
            .execute(&writer)
            .await;
        });
    }

    if duration_miss(cached_audio_ms, audio_ms) {
        return Ok(LyricsCacheLookup::Miss);
    }

    let Some(winner_json) = winner_json else {
        // Negative entry: nothing passed when it was written.
        let Some(negative_until) = negative_until else {
            tracing::warn!(target: "lyrics", "lyrics cache negative row without negative_until; treating as a miss");
            return Ok(LyricsCacheLookup::Miss);
        };
        if offline || now < negative_until {
            return Ok(LyricsCacheLookup::Negative {
                fetched_at,
                negative_until,
                audio_ms: cached_audio_ms,
            });
        }
        return Ok(LyricsCacheLookup::Miss);
    };

    let parse_runner = |json: &Option<String>| -> Option<Lyrics> {
        json.as_deref()
            .and_then(|text| serde_json::from_str::<Lyrics>(text).ok())
    };

    // Encoding-broken winner text counts as unreadable (runner stands in).
    let winner_parsed = serde_json::from_str::<Lyrics>(&winner_json)
        .ok()
        .filter(|lyrics| {
            !crate::lyrics::text::has_broken_lyric_text(
                &crate::lyrics::text::plain_text(&lyrics.lines),
            )
        })
        .ok_or_else(|| "winner payload unreadable or broken text".to_owned());
    let (winner, runner_up) = match winner_parsed {
        Ok(winner) => {
            let runner = parse_runner(&runner_up_json).filter(|runner| runner != &winner);
            (winner, runner)
        }
        Err(error) => {
            // The runner-up stands in when the winner is unreadable.
            match parse_runner(&runner_up_json) {
                Some(runner) => {
                    tracing::warn!(target: "lyrics", "lyrics cache winner unreadable ({error}); using the runner-up");
                    (runner, None)
                }
                None => {
                    tracing::warn!(target: "lyrics", "lyrics cache row unreadable ({error}); treating as a miss");
                    return Ok(LyricsCacheLookup::Miss);
                }
            }
        }
    };

    let entry = Box::new(LyricsCacheEntry {
        winner,
        runner_up,
        audio_ms: cached_audio_ms,
        fetched_at,
        fresh_until,
        stale_until,
        last_used_at,
    });

    if offline || now < fresh_until {
        return Ok(LyricsCacheLookup::Hit(entry));
    }
    if now < stale_until {
        return Ok(LyricsCacheLookup::StaleHit(entry));
    }
    Ok(LyricsCacheLookup::Miss)
}

/// Store a positive result: winner plus runner-up. The write itself is
/// awaited by the caller that owns the fetch (#27 writes without delaying
/// its answer); pruning runs in the background after the write.
pub async fn lyrics_cache_put(
    db: &Database,
    track_id: &str,
    winner: &Lyrics,
    runner_up: Option<&Lyrics>,
    audio_ms: Option<i64>,
    fetched_at: i64,
) -> Result<(), AppError> {
    let winner_json = serde_json::to_string(winner).map_err(|error| {
        AppError::permanent(
            ErrorSource::Lyrics,
            format!("lyrics serialise failed: {error}"),
            None,
        )
    })?;
    let runner_up_json = match runner_up {
        Some(runner) => Some(serde_json::to_string(runner).map_err(|error| {
            AppError::permanent(
                ErrorSource::Lyrics,
                format!("lyrics serialise failed: {error}"),
                None,
            )
        })?),
        None => None,
    };

    sqlx::query(
        "INSERT INTO lyrics_cache \
         (track_id, schema_version, winner_json, runner_up_json, winner_source, \
          winner_granularity, audio_ms, fetched_at, fresh_until, stale_until, \
          negative_until, last_used_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, ?8) \
         ON CONFLICT(track_id) DO UPDATE SET \
             schema_version = excluded.schema_version, \
             winner_json = excluded.winner_json, \
             runner_up_json = excluded.runner_up_json, \
             winner_source = excluded.winner_source, \
             winner_granularity = excluded.winner_granularity, \
             audio_ms = excluded.audio_ms, \
             fetched_at = excluded.fetched_at, \
             fresh_until = excluded.fresh_until, \
             stale_until = excluded.stale_until, \
             negative_until = NULL, \
             last_used_at = excluded.last_used_at",
    )
    .bind(track_id)
    .bind(LYRICS_CACHE_SCHEMA_VERSION)
    .bind(&winner_json)
    .bind(&runner_up_json)
    .bind(&winner.provenance.provider)
    .bind(winner.granularity.as_str())
    .bind(audio_ms)
    .bind(fetched_at)
    .bind(fetched_at + FRESH_SECS)
    .bind(fetched_at + USABLE_SECS)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("lyrics cache write failed", error))?;

    spawn_prune_if_needed(db.clone());
    Ok(())
}

/// Store a negative result: nothing passed, respected for 24 hours.
pub async fn lyrics_cache_put_negative(
    db: &Database,
    track_id: &str,
    audio_ms: Option<i64>,
    fetched_at: i64,
) -> Result<(), AppError> {
    let negative_until = fetched_at + NEGATIVE_SECS;
    sqlx::query(
        "INSERT INTO lyrics_cache \
         (track_id, schema_version, winner_json, runner_up_json, winner_source, \
          winner_granularity, audio_ms, fetched_at, fresh_until, stale_until, \
          negative_until, last_used_at) \
         VALUES (?1, ?2, NULL, NULL, NULL, NULL, ?3, ?4, ?4, ?4, ?5, ?4) \
         ON CONFLICT(track_id) DO UPDATE SET \
             schema_version = excluded.schema_version, \
             winner_json = NULL, \
             runner_up_json = NULL, \
             winner_source = NULL, \
             winner_granularity = NULL, \
             audio_ms = excluded.audio_ms, \
             fetched_at = excluded.fetched_at, \
             fresh_until = excluded.fetched_at, \
             stale_until = excluded.stale_until, \
             negative_until = excluded.negative_until, \
             last_used_at = excluded.last_used_at",
    )
    .bind(track_id)
    .bind(LYRICS_CACHE_SCHEMA_VERSION)
    .bind(audio_ms)
    .bind(fetched_at)
    .bind(negative_until)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("lyrics cache write failed", error))?;

    spawn_prune_if_needed(db.clone());
    Ok(())
}

/// The revalidation rule (DECISION #28): a fresh candidate replaces the
/// cached winner only when its total score beats the cached total by at
/// least [`REVALIDATION_MARGIN`] points. Returns whether it replaced.
/// With no readable cached winner this is a plain put.
pub async fn lyrics_cache_replace_if_better(
    db: &Database,
    track_id: &str,
    candidate: &Lyrics,
    runner_up: Option<&Lyrics>,
    audio_ms: Option<i64>,
    now: i64,
) -> Result<bool, AppError> {
    let current = lyrics_cache_get(db, track_id, audio_ms, now, false).await?;
    let cached_total = match &current {
        LyricsCacheLookup::Hit(entry) | LyricsCacheLookup::StaleHit(entry) => {
            entry.winner.score.map(|score| score.total)
        }
        _ => None,
    };
    let replace = match (cached_total, candidate.score) {
        (Some(cached), Some(new)) => new.total >= cached + REVALIDATION_MARGIN,
        (Some(_), None) => false,
        (None, Some(_)) => true,
        (None, None) => matches!(current, LyricsCacheLookup::Miss | LyricsCacheLookup::Negative { .. }),
    };
    if replace {
        lyrics_cache_put(db, track_id, candidate, runner_up, audio_ms, now).await?;
    }
    Ok(replace)
}

/// Background prune to [`PRUNE_TO_ROWS`] once the table passes
/// [`MAX_ROWS`]. Never runs on the read path.
fn spawn_prune_if_needed(db: Database) {
    let writer = db.writer().clone();
    spawn_background(async move {
        let count: i64 = match sqlx::query_scalar("SELECT COUNT(*) FROM lyrics_cache")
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
            "DELETE FROM lyrics_cache WHERE track_id IN \
             (SELECT track_id FROM lyrics_cache ORDER BY last_used_at ASC LIMIT ?1)",
        )
        .bind(excess)
        .execute(&writer)
        .await;
    });
}

/// Run `work` on a spawned task. A no-op outside a tokio runtime:
/// background bookkeeping must never panic a caller.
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
    use crate::lyrics::model::{
        LyricsGranularity, LyricsLine, LyricsProvenance, ScoreBreakdown,
    };
    use crate::test_support::temp_database;

    const NOW: i64 = 1_700_000_000;

    fn sample(text: &str, total: i64) -> Lyrics {
        Lyrics::new(
            vec![LyricsLine {
                start_ms: Some(0),
                end_ms: Some(2_000),
                text: text.to_owned(),
                words: vec![],
            }],
            Some("en".to_owned()),
            false,
            LyricsProvenance {
                provider: "lrclib".to_owned(),
                provider_duration_ms: Some(213_000),
                retrieved_at: NOW,
                attribution: "LRCLIB (lrclib.net)".to_owned(),
            },
        )
        .with_score(ScoreBreakdown {
            total,
            length: 35,
            granularity: 14,
            timing: 15,
            metadata: 7,
            consensus: 10,
        })
    }

    async fn put_sample(db: &Database, track_id: &str, total: i64) {
        let winner = sample("winner line", total);
        let runner = sample("runner line", total - 10);
        lyrics_cache_put(db, track_id, &winner, Some(&runner), Some(213_000), NOW)
            .await
            .expect("put");
    }

    #[tokio::test]
    async fn fresh_hit_and_runner_up() {
        let db = temp_database().await;
        put_sample(&db, "yt:a", 88).await;

        let lookup = lyrics_cache_get(&db, "yt:a", Some(213_000), NOW + 60, false)
            .await
            .expect("get");
        let LyricsCacheLookup::Hit(entry) = lookup else {
            panic!("expected a fresh hit, got {lookup:?}");
        };
        assert_eq!(entry.winner.lines[0].text, "winner line");
        assert_eq!(entry.winner.granularity, LyricsGranularity::Line);
        assert_eq!(entry.runner_up.as_ref().expect("runner").lines[0].text, "runner line");
        assert!(!entry.is_stale(NOW + 60));

        assert_eq!(
            lyrics_cache_get(&db, "yt:missing", None, NOW, false).await.expect("get"),
            LyricsCacheLookup::Miss
        );
    }

    #[tokio::test]
    async fn stale_window_and_offline_use() {
        let db = temp_database().await;
        put_sample(&db, "yt:a", 88).await;

        // Past the 30-day fresh window, inside the 365-day usable window.
        let lookup = lyrics_cache_get(&db, "yt:a", Some(213_500), NOW + 31 * 86_400, false)
            .await
            .expect("get");
        assert!(matches!(lookup, LyricsCacheLookup::StaleHit(_)), "got {lookup:?}");

        // Past the usable window online is a miss; offline it still answers.
        let long_ago = NOW + 400 * 86_400;
        assert_eq!(
            lyrics_cache_get(&db, "yt:a", Some(213_000), long_ago, false).await.expect("get"),
            LyricsCacheLookup::Miss
        );
        let offline = lyrics_cache_get(&db, "yt:a", Some(213_000), long_ago, true)
            .await
            .expect("get");
        assert!(matches!(offline, LyricsCacheLookup::Hit(_) | LyricsCacheLookup::StaleHit(_)));
    }

    #[tokio::test]
    async fn negative_entry_is_respected_for_a_day() {
        let db = temp_database().await;
        lyrics_cache_put_negative(&db, "yt:none", Some(200_000), NOW)
            .await
            .expect("negative put");

        let lookup = lyrics_cache_get(&db, "yt:none", Some(200_000), NOW + 3_600, false)
            .await
            .expect("get");
        assert!(matches!(lookup, LyricsCacheLookup::Negative { .. }), "got {lookup:?}");

        assert_eq!(
            lyrics_cache_get(&db, "yt:none", Some(200_000), NOW + 25 * 3_600, false)
                .await
                .expect("get"),
            LyricsCacheLookup::Miss
        );
    }

    #[tokio::test]
    async fn duration_change_is_a_miss() {
        let db = temp_database().await;
        put_sample(&db, "yt:a", 88).await;

        // 2 s of drift: still a hit. 4 s: a different edit, a miss.
        let near = lyrics_cache_get(&db, "yt:a", Some(215_000), NOW + 60, false).await.expect("get");
        assert!(matches!(near, LyricsCacheLookup::Hit(_)), "got {near:?}");
        assert_eq!(
            lyrics_cache_get(&db, "yt:a", Some(217_500), NOW + 60, false).await.expect("get"),
            LyricsCacheLookup::Miss
        );
    }

    #[tokio::test]
    async fn corrupt_and_wrong_version_rows_are_misses() {
        let db = temp_database().await;
        put_sample(&db, "yt:corrupt", 88).await;
        sqlx::query("UPDATE lyrics_cache SET winner_json = 'not json', runner_up_json = NULL WHERE track_id = 'yt:corrupt'")
            .execute(db.writer()).await.expect("corrupt");
        assert_eq!(
            lyrics_cache_get(&db, "yt:corrupt", Some(213_000), NOW + 60, false).await.expect("get"),
            LyricsCacheLookup::Miss
        );

        put_sample(&db, "yt:old", 88).await;
        sqlx::query("UPDATE lyrics_cache SET schema_version = 99 WHERE track_id = 'yt:old'")
            .execute(db.writer()).await.expect("version");
        assert_eq!(
            lyrics_cache_get(&db, "yt:old", Some(213_000), NOW + 60, false).await.expect("get"),
            LyricsCacheLookup::Miss
        );
    }

    #[tokio::test]
    async fn runner_up_stands_in_for_an_unreadable_winner() {
        let db = temp_database().await;
        put_sample(&db, "yt:a", 88).await;
        sqlx::query("UPDATE lyrics_cache SET winner_json = 'not json' WHERE track_id = 'yt:a'")
            .execute(db.writer()).await.expect("corrupt winner");

        let lookup = lyrics_cache_get(&db, "yt:a", Some(213_000), NOW + 60, false).await.expect("get");
        let LyricsCacheLookup::Hit(entry) = lookup else {
            panic!("expected the runner-up fallback, got {lookup:?}");
        };
        assert_eq!(entry.winner.lines[0].text, "runner line");
    }

    #[tokio::test]
    async fn revalidation_needs_five_points() {
        let db = temp_database().await;
        put_sample(&db, "yt:a", 80).await;

        let better_by_3 = sample("challenger", 83);
        assert!(!lyrics_cache_replace_if_better(&db, "yt:a", &better_by_3, None, Some(213_000), NOW + 31 * 86_400)
            .await.expect("replace check"));

        let better_by_5 = sample("challenger", 85);
        assert!(lyrics_cache_replace_if_better(&db, "yt:a", &better_by_5, None, Some(213_000), NOW + 31 * 86_400)
            .await.expect("replace check"));

        let lookup = lyrics_cache_get(&db, "yt:a", Some(213_000), NOW + 31 * 86_400 + 10, false)
            .await.expect("get");
        let LyricsCacheLookup::Hit(entry) = lookup else {
            panic!("expected the replaced winner, got {lookup:?}");
        };
        assert_eq!(entry.winner.lines[0].text, "challenger");
    }

    #[tokio::test]
    async fn prune_brings_the_table_down_to_the_cap() {
        let db = temp_database().await;
        // Insert MAX_ROWS + 10 rows directly (fast), then one put through
        // the API, which schedules the background prune.
        sqlx::query(
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n <= 5010) \
             INSERT INTO lyrics_cache \
             (track_id, schema_version, winner_json, runner_up_json, winner_source, \
              winner_granularity, audio_ms, fetched_at, fresh_until, stale_until, \
              negative_until, last_used_at) \
             SELECT 'yt:seed-' || n, 1, NULL, NULL, NULL, NULL, NULL, 1, 2, 3, 4, n FROM seq",
        )
        .execute(db.writer()).await.expect("seed");

        put_sample(&db, "yt:a", 88).await;

        // The prune runs in the background; poll briefly for it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM lyrics_cache")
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
        put_sample(&db, "yt:a", 88).await;

        db.migrate().await.expect("second migrate");
        db.migrate().await.expect("third migrate");

        let lookup = lyrics_cache_get(&db, "yt:a", Some(213_000), NOW + 60, false)
            .await.expect("get");
        assert!(matches!(lookup, LyricsCacheLookup::Hit(_)), "got {lookup:?}");
    }
}
