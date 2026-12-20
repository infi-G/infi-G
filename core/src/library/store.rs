//! Library storage (DECISION #30, B5): tracks, playlists, liked songs,
//! play history + scrobble events, and the persisted queue snapshot.
//! All of it works with no login and no network (guest mode first).

use sqlx::Row;

use crate::db::Database;
use crate::error::{AppError, ErrorSource};
use crate::library::model::{
    LibraryTrack, Playlist, PlaylistEntry, RecentPlay, ScrobbleEvent,
};
use crate::playback::QueueSnapshot;
#[cfg(test)]
use crate::playback::Queue;

fn storage_error(context: &str, error: sqlx::Error) -> AppError {
    AppError::permanent(ErrorSource::Storage, format!("{context}: {error}"), None)
}

const TRACK_COLUMNS: &str = "id, title, artist, album, duration_ms, isrc, video_id, \
     release_year, genre, explicit, artwork_250, source";

fn track_from_row(row: &sqlx::sqlite::SqliteRow) -> LibraryTrack {
    LibraryTrack {
        id: row.get("id"),
        title: row.get("title"),
        artist: row.get("artist"),
        album: row.get("album"),
        duration_ms: row.get("duration_ms"),
        isrc: row.get("isrc"),
        video_id: row.get("video_id"),
        release_year: row.get("release_year"),
        genre: row.get("genre"),
        explicit: row.get::<Option<i64>, _>("explicit").unwrap_or(0) != 0,
        artwork_250: row.get("artwork_250"),
        source: row.get("source"),
    }
}

/// Insert or update one track row. Existing enrichment columns the
/// caller did not supply (None) keep their stored values on conflict.
pub async fn upsert_track(
    db: &Database,
    track: &LibraryTrack,
    now: i64,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO tracks \
         (id, title, artist, album, duration_ms, isrc, video_id, release_year, \
          genre, explicit, artwork_250, source, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13) \
         ON CONFLICT(id) DO UPDATE SET \
             title = excluded.title, \
             artist = excluded.artist, \
             album = COALESCE(excluded.album, tracks.album), \
             duration_ms = excluded.duration_ms, \
             isrc = COALESCE(excluded.isrc, tracks.isrc), \
             video_id = COALESCE(excluded.video_id, tracks.video_id), \
             release_year = COALESCE(excluded.release_year, tracks.release_year), \
             genre = COALESCE(excluded.genre, tracks.genre), \
             explicit = excluded.explicit, \
             artwork_250 = COALESCE(excluded.artwork_250, tracks.artwork_250), \
             updated_at = excluded.updated_at",
    )
    .bind(&track.id)
    .bind(&track.title)
    .bind(&track.artist)
    .bind(&track.album)
    .bind(track.duration_ms)
    .bind(&track.isrc)
    .bind(&track.video_id)
    .bind(track.release_year)
    .bind(&track.genre)
    .bind(i64::from(track.explicit))
    .bind(&track.artwork_250)
    .bind(&track.source)
    .bind(now)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("track write failed", error))?;
    Ok(())
}

/// Read one track by namespaced id.
pub async fn get_track(db: &Database, track_id: &str) -> Result<Option<LibraryTrack>, AppError> {
    let row = sqlx::query(&format!("SELECT {TRACK_COLUMNS} FROM tracks WHERE id = ?1"))
        .bind(track_id)
        .fetch_optional(db.reader())
        .await
        .map_err(|error| storage_error("track read failed", error))?;
    Ok(row.as_ref().map(track_from_row))
}

fn playlist_from_row(row: &sqlx::sqlite::SqliteRow) -> Playlist {
    Playlist {
        id: row.get("id"),
        title: row.get("title"),
        description: row.get("description"),
        artwork_url: row.get("artwork_url"),
        source: row.get("source"),
        source_id: row.get("source_id"),
        is_liked: row.get::<Option<i64>, _>("is_liked").unwrap_or(0) != 0,
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

const PLAYLIST_COLUMNS: &str = "id, title, description, artwork_url, source, \
     source_id, is_liked, created_at, updated_at";

/// Create a local playlist; returns its id.
pub async fn create_playlist(
    db: &Database,
    title: &str,
    description: Option<&str>,
    now: i64,
) -> Result<i64, AppError> {
    let result = sqlx::query(
        "INSERT INTO playlists (title, description, source, is_liked, created_at, updated_at) \
         VALUES (?1, ?2, 'local', 0, ?3, ?3)",
    )
    .bind(title)
    .bind(description)
    .bind(now)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("playlist create failed", error))?;
    Ok(result.last_insert_rowid())
}

/// All playlists (including the liked pseudo-playlist), oldest first.
pub async fn list_playlists(db: &Database) -> Result<Vec<Playlist>, AppError> {
    let rows = sqlx::query(&format!(
        "SELECT {PLAYLIST_COLUMNS} FROM playlists ORDER BY is_liked DESC, created_at, id"
    ))
    .fetch_all(db.reader())
    .await
    .map_err(|error| storage_error("playlist list failed", error))?;
    Ok(rows.iter().map(playlist_from_row).collect())
}

/// Rename/re-describe a playlist.
pub async fn update_playlist(
    db: &Database,
    playlist_id: i64,
    title: &str,
    description: Option<&str>,
    now: i64,
) -> Result<bool, AppError> {
    let result = sqlx::query(
        "UPDATE playlists SET title = ?1, description = ?2, updated_at = ?3 WHERE id = ?4",
    )
    .bind(title)
    .bind(description)
    .bind(now)
    .bind(playlist_id)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("playlist update failed", error))?;
    Ok(result.rows_affected() > 0)
}

/// Delete a playlist and its membership (the liked list included: the
/// next like recreates it empty).
pub async fn delete_playlist(db: &Database, playlist_id: i64) -> Result<bool, AppError> {
    let mut tx = db
        .writer()
        .begin()
        .await
        .map_err(|error| storage_error("playlist delete begin failed", error))?;
    sqlx::query("DELETE FROM playlist_tracks WHERE playlist_id = ?1")
        .bind(playlist_id)
        .execute(&mut *tx)
        .await
        .map_err(|error| storage_error("playlist delete failed", error))?;
    let result = sqlx::query("DELETE FROM playlists WHERE id = ?1")
        .bind(playlist_id)
        .execute(&mut *tx)
        .await
        .map_err(|error| storage_error("playlist delete failed", error))?;
    tx.commit()
        .await
        .map_err(|error| storage_error("playlist delete commit failed", error))?;
    Ok(result.rows_affected() > 0)
}

/// Append a track to a playlist (no duplicate memberships). The track
/// row must exist ([`upsert_track`] first) — the FK requires it.
pub async fn add_to_playlist(
    db: &Database,
    playlist_id: i64,
    track_id: &str,
    now: i64,
) -> Result<bool, AppError> {
    let exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
    )
    .bind(playlist_id)
    .bind(track_id)
    .fetch_one(db.reader())
    .await
    .map_err(|error| storage_error("playlist membership read failed", error))?;
    if exists > 0 {
        return Ok(false);
    }
    let next_position: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?1",
    )
    .bind(playlist_id)
    .fetch_one(db.reader())
    .await
    .map_err(|error| storage_error("playlist position read failed", error))?;
    sqlx::query(
        "INSERT INTO playlist_tracks (playlist_id, track_id, position, added_at) \
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(playlist_id)
    .bind(track_id)
    .bind(next_position)
    .bind(now)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("playlist add failed", error))?;
    sqlx::query("UPDATE playlists SET updated_at = ?1 WHERE id = ?2")
        .bind(now)
        .bind(playlist_id)
        .execute(db.writer())
        .await
        .map_err(|error| storage_error("playlist touch failed", error))?;
    Ok(true)
}

/// Remove the track at one position (later positions shift down).
pub async fn remove_from_playlist(
    db: &Database,
    playlist_id: i64,
    position: i64,
) -> Result<bool, AppError> {
    let mut tx = db
        .writer()
        .begin()
        .await
        .map_err(|error| storage_error("playlist remove begin failed", error))?;
    let removed = sqlx::query(
        "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND position = ?2",
    )
    .bind(playlist_id)
    .bind(position)
    .execute(&mut *tx)
    .await
    .map_err(|error| storage_error("playlist remove failed", error))?;
    if removed.rows_affected() > 0 {
        sqlx::query(
            "UPDATE playlist_tracks SET position = position - 1 \
             WHERE playlist_id = ?1 AND position > ?2",
        )
        .bind(playlist_id)
        .bind(position)
        .execute(&mut *tx)
        .await
        .map_err(|error| storage_error("playlist renumber failed", error))?;
    }
    tx.commit()
        .await
        .map_err(|error| storage_error("playlist remove commit failed", error))?;
    Ok(removed.rows_affected() > 0)
}

/// Playlist members in play order, with their track rows.
pub async fn playlist_tracks(
    db: &Database,
    playlist_id: i64,
) -> Result<Vec<PlaylistEntry>, AppError> {
    let rows = sqlx::query(&format!(
        "SELECT pt.position AS position, pt.added_at AS added_at, {track_columns} \
         FROM playlist_tracks pt JOIN tracks t ON t.id = pt.track_id \
         WHERE pt.playlist_id = ?1 ORDER BY pt.position",
        track_columns = TRACK_COLUMNS.split(", ").map(|c| format!("t.{c} AS {c}")).collect::<Vec<_>>().join(", ")
    ))
    .bind(playlist_id)
    .fetch_all(db.reader())
    .await
    .map_err(|error| storage_error("playlist tracks read failed", error))?;
    Ok(rows
        .iter()
        .map(|row| PlaylistEntry {
            track: track_from_row(row),
            position: row.get("position"),
            added_at: row.get("added_at"),
        })
        .collect())
}

/// The liked-songs playlist id, created on first use.
pub async fn liked_playlist_id(db: &Database, now: i64) -> Result<i64, AppError> {
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM playlists WHERE is_liked = 1 ORDER BY id LIMIT 1",
    )
    .fetch_optional(db.reader())
    .await
    .map_err(|error| storage_error("liked playlist read failed", error))?;
    if let Some(id) = existing {
        return Ok(id);
    }
    let result = sqlx::query(
        "INSERT INTO playlists (title, source, is_liked, created_at, updated_at) \
         VALUES ('Liked Songs', 'local', 1, ?1, ?1)",
    )
    .bind(now)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("liked playlist create failed", error))?;
    Ok(result.last_insert_rowid())
}

/// Like or unlike a track (guest mode: no account involved).
pub async fn set_liked(
    db: &Database,
    track_id: &str,
    liked: bool,
    now: i64,
) -> Result<(), AppError> {
    let playlist_id = liked_playlist_id(db, now).await?;
    if liked {
        add_to_playlist(db, playlist_id, track_id, now).await?;
    } else {
        sqlx::query("DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2")
            .bind(playlist_id)
            .bind(track_id)
            .execute(db.writer())
            .await
            .map_err(|error| storage_error("unlike failed", error))?;
    }
    Ok(())
}

/// Whether a track is in the liked list.
pub async fn is_liked(db: &Database, track_id: &str) -> Result<bool, AppError> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM playlist_tracks pt \
         JOIN playlists p ON p.id = pt.playlist_id \
         WHERE p.is_liked = 1 AND pt.track_id = ?1",
    )
    .bind(track_id)
    .fetch_one(db.reader())
    .await
    .map_err(|error| storage_error("liked check failed", error))?;
    Ok(count > 0)
}

/// Liked tracks in the order they were liked.
pub async fn list_liked(db: &Database) -> Result<Vec<LibraryTrack>, AppError> {
    let Some(playlist_id) = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM playlists WHERE is_liked = 1 ORDER BY id LIMIT 1",
    )
    .fetch_optional(db.reader())
    .await
    .map_err(|error| storage_error("liked playlist read failed", error))? else {
        return Ok(Vec::new());
    };
    Ok(playlist_tracks(db, playlist_id)
        .await?
        .into_iter()
        .map(|entry| entry.track)
        .collect())
}

/// Record one play: `play_history` plus the pending scrobble event, in
/// one transaction (DECISION #30: track-ended persists both; B6
/// delivers the scrobble later).
pub async fn record_play(
    db: &Database,
    track_id: &str,
    played_at: i64,
    duration_ms: i64,
    completed_ms: Option<i64>,
    skipped: bool,
) -> Result<(), AppError> {
    let mut tx = db
        .writer()
        .begin()
        .await
        .map_err(|error| storage_error("play record begin failed", error))?;
    sqlx::query(
        "INSERT INTO play_history (track_id, played_at, duration_ms, completed_ms, skipped) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(track_id)
    .bind(played_at)
    .bind(duration_ms)
    .bind(completed_ms)
    .bind(i64::from(skipped))
    .execute(&mut *tx)
    .await
    .map_err(|error| storage_error("play history write failed", error))?;
    sqlx::query(
        "INSERT INTO scrobble_events (track_id, played_at, duration_ms, completed_ms, dispatched_at) \
         VALUES (?1, ?2, ?3, ?4, NULL)",
    )
    .bind(track_id)
    .bind(played_at)
    .bind(duration_ms)
    .bind(completed_ms)
    .execute(&mut *tx)
    .await
    .map_err(|error| storage_error("scrobble event write failed", error))?;
    tx.commit()
        .await
        .map_err(|error| storage_error("play record commit failed", error))?;
    Ok(())
}

/// Record one play in history only (no scrobble event): called when a track
/// starts, so History works before the track reaches its end.
pub async fn record_history_play(
    db: &Database,
    track_id: &str,
    played_at: i64,
    duration_ms: i64,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO play_history (track_id, played_at, duration_ms, completed_ms, skipped) \
         VALUES (?1, ?2, ?3, NULL, 0)",
    )
    .bind(track_id)
    .bind(played_at)
    .bind(duration_ms)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("play history write failed", error))?;
    Ok(())
}

/// Clear every stored play from History. Returns the deleted row count.
pub async fn clear_history(db: &Database) -> Result<u64, AppError> {
    let result = sqlx::query("DELETE FROM play_history")
        .execute(db.writer())
        .await
        .map_err(|error| storage_error("play history clear failed", error))?;
    Ok(result.rows_affected())
}

/// Every local file track in the library, oldest added first.
pub async fn list_local_tracks(db: &Database) -> Result<Vec<LibraryTrack>, AppError> {
    let rows = sqlx::query(&format!(
        "SELECT {TRACK_COLUMNS} FROM tracks WHERE id LIKE 'local:%' \
         ORDER BY created_at ASC, title COLLATE NOCASE ASC"
    ))
    .fetch_all(db.reader())
    .await
    .map_err(|error| storage_error("local tracks read failed", error))?;
    Ok(rows.iter().map(track_from_row).collect())
}

/// Recently played, newest first (one row per play; de-duplication is a
/// display concern).
pub async fn list_recent(db: &Database, limit: u32) -> Result<Vec<RecentPlay>, AppError> {
    let track_columns = TRACK_COLUMNS
        .split(", ")
        .map(|column| format!("t.{column} AS {column}"))
        .collect::<Vec<_>>()
        .join(", ");
    let rows = sqlx::query(&format!(
        "SELECT h.played_at AS played_at, h.duration_ms AS history_duration_ms, \
                h.completed_ms AS completed_ms, h.skipped AS skipped, {track_columns} \
         FROM play_history h JOIN tracks t ON t.id = h.track_id \
         ORDER BY h.played_at DESC, h.id DESC LIMIT ?1"
    ))
    .bind(i64::from(limit.clamp(1, 500)))
    .fetch_all(db.reader())
    .await
    .map_err(|error| storage_error("recent plays read failed", error))?;
    Ok(rows
        .iter()
        .map(|row| RecentPlay {
            track: track_from_row(row),
            played_at: row.get("played_at"),
            duration_ms: row.get("history_duration_ms"),
            completed_ms: row.get("completed_ms"),
            skipped: row.get::<Option<i64>, _>("skipped").unwrap_or(0) != 0,
        })
        .collect())
}

/// Undispatched scrobble events, oldest first (B6 drains these).
pub async fn pending_scrobbles(db: &Database) -> Result<Vec<ScrobbleEvent>, AppError> {
    let rows = sqlx::query(
        "SELECT id, track_id, played_at, duration_ms, completed_ms, dispatched_at \
         FROM scrobble_events WHERE dispatched_at IS NULL ORDER BY id",
    )
    .fetch_all(db.reader())
    .await
    .map_err(|error| storage_error("scrobble read failed", error))?;
    Ok(rows
        .iter()
        .map(|row| ScrobbleEvent {
            id: row.get("id"),
            track_id: row.get("track_id"),
            played_at: row.get("played_at"),
            duration_ms: row.get("duration_ms"),
            completed_ms: row.get("completed_ms"),
            dispatched_at: row.get("dispatched_at"),
        })
        .collect())
}

/// Mark scrobble events dispatched (B6 calls this after delivery).
pub async fn mark_scrobbles_dispatched(
    db: &Database,
    ids: &[i64],
    dispatched_at: i64,
) -> Result<(), AppError> {
    for id in ids {
        sqlx::query("UPDATE scrobble_events SET dispatched_at = ?1 WHERE id = ?2")
            .bind(dispatched_at)
            .bind(id)
            .execute(db.writer())
            .await
            .map_err(|error| storage_error("scrobble dispatch write failed", error))?;
    }
    Ok(())
}

/// Persist the queue snapshot (single row; the caller saves on change).
pub async fn save_queue_snapshot(
    db: &Database,
    snapshot: &QueueSnapshot,
    now: i64,
) -> Result<(), AppError> {
    let json = serde_json::to_string(snapshot).map_err(|error| {
        AppError::permanent(
            ErrorSource::Storage,
            format!("queue snapshot serialise failed: {error}"),
            None,
        )
    })?;
    sqlx::query(
        "INSERT INTO queue_persistence (id, snapshot_json, updated_at) VALUES (1, ?1, ?2) \
         ON CONFLICT(id) DO UPDATE SET snapshot_json = excluded.snapshot_json, \
             updated_at = excluded.updated_at",
    )
    .bind(json)
    .bind(now)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("queue snapshot write failed", error))?;
    Ok(())
}

/// Load the persisted queue snapshot. A corrupt row is a miss (logged
/// once at WARN), never an error for the caller.
pub async fn load_queue_snapshot(
    db: &Database,
) -> Result<Option<QueueSnapshot>, AppError> {
    let json: Option<String> = sqlx::query_scalar(
        "SELECT snapshot_json FROM queue_persistence WHERE id = 1",
    )
    .fetch_optional(db.reader())
    .await
    .map_err(|error| storage_error("queue snapshot read failed", error))?;
    let Some(json) = json else {
        return Ok(None);
    };
    match serde_json::from_str::<QueueSnapshot>(&json) {
        Ok(snapshot) => Ok(Some(snapshot)),
        Err(error) => {
            tracing::warn!(target: "library", "queue snapshot unreadable ({error}); treating as no saved queue");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::QueueItem;
    use crate::test_support::temp_database;

    const NOW: i64 = 1_700_000_000;

    fn sample_track(id: &str) -> LibraryTrack {
        let video_id = id.strip_prefix("yt:").map(str::to_owned);
        LibraryTrack {
            title: format!("Title {id}"),
            artist: "Artist".to_owned(),
            source: "ytm".to_owned(),
            video_id,
            ..LibraryTrack::new(id, format!("Title {id}"), "Artist", 213_000, "ytm")
        }
    }

    #[tokio::test]
    async fn playlist_crud_and_liked_without_login() {
        let db = temp_database().await;
        for id in ["yt:a", "yt:b", "yt:c"] {
            upsert_track(&db, &sample_track(id), NOW).await.expect("upsert");
        }

        let playlist_id = create_playlist(&db, "Favourites", Some("desc"), NOW).await.expect("create");
        assert!(add_to_playlist(&db, playlist_id, "yt:a", NOW).await.expect("add"));
        assert!(add_to_playlist(&db, playlist_id, "yt:b", NOW + 1).await.expect("add"));
        assert!(!add_to_playlist(&db, playlist_id, "yt:a", NOW + 2).await.expect("dup"), "no duplicates");
        let entries = playlist_tracks(&db, playlist_id).await.expect("tracks");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].track.id, "yt:a");

        assert!(update_playlist(&db, playlist_id, "Renamed", None, NOW + 3).await.expect("rename"));
        let playlists = list_playlists(&db).await.expect("list");
        assert_eq!(playlists[0].title, "Renamed");

        // Remove compacts positions.
        assert!(remove_from_playlist(&db, playlist_id, 0).await.expect("remove"));
        let entries = playlist_tracks(&db, playlist_id).await.expect("tracks");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].position, 0);
        assert_eq!(entries[0].track.id, "yt:b");

        // Liked songs through the service surface, guest mode.
        set_liked(&db, "yt:c", true, NOW).await.expect("like");
        assert!(is_liked(&db, "yt:c").await.expect("is liked"));
        assert_eq!(list_liked(&db).await.expect("liked").len(), 1);
        set_liked(&db, "yt:c", false, NOW + 1).await.expect("unlike");
        assert!(!is_liked(&db, "yt:c").await.expect("is liked"));
        assert!(list_liked(&db).await.expect("liked").is_empty());

        // Delete removes memberships too.
        assert!(delete_playlist(&db, playlist_id).await.expect("delete"));
        assert!(playlist_tracks(&db, playlist_id).await.expect("tracks").is_empty());
    }

    #[tokio::test]
    async fn track_ended_records_history_and_a_pending_scrobble() {
        let db = temp_database().await;
        upsert_track(&db, &sample_track("yt:a"), NOW).await.expect("upsert");

        record_play(&db, "yt:a", NOW, 213_000, Some(213_000), false)
            .await
            .expect("record");
        record_play(&db, "yt:a", NOW + 300, 213_000, Some(4_000), true)
            .await
            .expect("record skipped");

        let recent = list_recent(&db, 10).await.expect("recent");
        assert_eq!(recent.len(), 2);
        assert!(recent[0].skipped, "newest first");
        assert_eq!(recent[1].completed_ms, Some(213_000));

        let pending = pending_scrobbles(&db).await.expect("pending");
        assert_eq!(pending.len(), 2);
        let ids: Vec<i64> = pending.iter().map(|event| event.id).collect();
        mark_scrobbles_dispatched(&db, &ids, NOW + 600).await.expect("dispatch");
        assert!(pending_scrobbles(&db).await.expect("pending").is_empty());
    }

    #[tokio::test]
    async fn queue_persists_across_a_restart() {
        let path = std::env::temp_dir().join(format!(
            "infi-g-queue-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        let db = Database::connect(&path).await.expect("connect");
        let mut queue = Queue::with_seed(23);
        queue.replace(
            (0..5)
                .map(|i| QueueItem::new(format!("yt:{i}"), format!("Track {i}"), "Artist", 180_000))
                .collect(),
            0,
        );
        queue.set_shuffle(true);
        queue.set_repeat(crate::playback::RepeatMode::All);
        let _ = queue.on_next();
        save_queue_snapshot(&db, &queue.snapshot(), NOW).await.expect("save");
        let expected_current = queue.current().cloned();
        let expected_order: Vec<String> = {
            let mut probe = Queue::restore(queue.snapshot());
            let mut ids = vec![probe.current().unwrap().id.clone()];
            for _ in 1..probe.len() {
                if let crate::playback::Advance::Play(item) = probe.on_next() {
                    ids.push(item.id);
                }
            }
            ids
        };
        drop(queue);

        // A fresh connection (a restart) restores the same queue.
        let db2 = Database::connect(&path).await.expect("reconnect");
        let restored = match load_queue_snapshot(&db2).await.expect("load") {
            Some(snapshot) => Queue::restore(snapshot),
            None => Queue::new(),
        };
        assert_eq!(restored.current().cloned(), expected_current);
        assert!(restored.shuffle());
        assert_eq!(restored.repeat(), crate::playback::RepeatMode::All);
        let mut probe = Queue::restore(restored.snapshot());
        let mut ids = vec![probe.current().unwrap().id.clone()];
        for _ in 1..probe.len() {
            if let crate::playback::Advance::Play(item) = probe.on_next() {
                ids.push(item.id);
            }
        }
        assert_eq!(ids, expected_order);

        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn corrupt_queue_snapshot_is_a_fresh_queue() {
        let db = temp_database().await;
        sqlx::query("INSERT INTO queue_persistence (id, snapshot_json, updated_at) VALUES (1, 'not json', 1)")
            .execute(db.writer()).await.expect("seed corrupt");
        let queue = match load_queue_snapshot(&db).await.expect("load") {
            Some(snapshot) => Queue::restore(snapshot),
            None => Queue::new(),
        };
        assert!(queue.is_empty());
    }
}
