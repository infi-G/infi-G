//! Local search over the `tracks` table (FTS5).
//!
//! Spec: `5 Search` → "local FTS fallback when the network search fails".
//!
//! This is the offline half of the chain: it answers from the library the user
//! already has, with no network and no API key. It is deliberately a plain
//! query, not a policy: the caller decides when a network failure has earned
//! a fallback.
//!
//! Results use the same [`SearchHit`] shape as the network search, so the UI
//! renders one list regardless of where the rows came from.

use sqlx::Row;

use crate::db::Database;
use crate::error::{AppError, ErrorSource};
use crate::streaming::{AlbumHit, ArtistHit, SearchHit};

/// Default page size for a local search.
pub const DEFAULT_LIMIT: u32 = 30;

/// Search the local library.
///
/// Ranking is BM25 (lower is better), which is why popular-but-short titles do
/// not automatically outrank an exact match.
pub async fn search_local(
    db: &Database,
    query: &str,
    limit: u32,
) -> Result<Vec<SearchHit>, AppError> {
    let Some(match_query) = to_match_query(query) else {
        return Ok(Vec::new());
    };

    let limit = limit.clamp(1, 200);

    let rows = sqlx::query(
        "SELECT t.id, t.video_id, t.title, t.artist, t.album, t.duration_ms, \
                t.artwork_250, t.explicit \
         FROM tracks_fts f JOIN tracks t ON t.rowid = f.rowid \
         WHERE tracks_fts MATCH ?1 \
         ORDER BY bm25(tracks_fts), t.title \
         LIMIT ?2",
    )
    .bind(&match_query)
    .bind(i64::from(limit))
    .fetch_all(db.reader())
    .await
    .map_err(|error| {
        AppError::permanent(ErrorSource::Storage, format!("local search failed: {error}"), None)
    })?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let video_id: Option<String> = row.get("video_id");
            SearchHit {
                id: row.get("id"),
                video_id: video_id.unwrap_or_default(),
                title: row.get("title"),
                artist: row.get("artist"),
                album: row.get("album"),
                duration_ms: row.get::<i64, _>("duration_ms").max(0) as u64,
                thumbnail: row.get("artwork_250"),
                explicit: row.get::<Option<i64>, _>("explicit").unwrap_or(0) != 0,
            }
        })
        .collect())
}

/// Search the local library for albums (DECISION #21, B3.1).
///
/// Derived from the same FTS index and the existing `tracks` columns, with no
/// schema change: an album is the set of matching rows that share a title, the
/// artist is the alphabetically first one on it, and the year and artwork come
/// from those rows. `browse_id` is synthetic (`local:album:<title>`), because a
/// local album has no YouTube page; the namespaced form matches the ids the
/// rest of the app uses.
pub async fn search_local_albums(
    db: &Database,
    query: &str,
    limit: u32,
) -> Result<Vec<AlbumHit>, AppError> {
    let Some(match_query) = to_match_query(query) else {
        return Ok(Vec::new());
    };

    let limit = limit.clamp(1, 200);

    let rows = sqlx::query(
        "SELECT t.album AS album, MIN(t.artist) AS artist, MIN(t.release_year) AS year, \
                COUNT(*) AS track_count, \
                MAX(COALESCE(t.artwork_1000, t.artwork_250)) AS thumbnail \
         FROM tracks_fts f JOIN tracks t ON t.rowid = f.rowid \
         WHERE tracks_fts MATCH ?1 AND t.album IS NOT NULL AND TRIM(t.album) <> '' \
         GROUP BY t.album COLLATE NOCASE \
         ORDER BY track_count DESC, t.album \
         LIMIT ?2",
    )
    .bind(&match_query)
    .bind(i64::from(limit))
    .fetch_all(db.reader())
    .await
    .map_err(|error| {
        AppError::permanent(
            ErrorSource::Storage,
            format!("local album search failed: {error}"),
            None,
        )
    })?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let album: String = row.get("album");
            let year: Option<i64> = row.get("year");
            let track_count: i64 = row.get("track_count");

            AlbumHit {
                browse_id: format!("local:album:{album}"),
                title: album,
                artist: Some(row.get("artist")),
                year: year.map(|year| year.to_string()),
                thumbnail: row.get("thumbnail"),
                track_count: Some(track_count.max(0) as u32),
            }
        })
        .collect())
}

/// Search the local library for artists (DECISION #21, B3.1).
///
/// The same FTS rows grouped by artist name; `browse_id` is synthetic
/// (`local:artist:<name>`) for the same reason as [`search_local_albums`].
pub async fn search_local_artists(
    db: &Database,
    query: &str,
    limit: u32,
) -> Result<Vec<ArtistHit>, AppError> {
    let Some(match_query) = to_match_query(query) else {
        return Ok(Vec::new());
    };

    let limit = limit.clamp(1, 200);

    let rows = sqlx::query(
        "SELECT MIN(t.artist) AS artist, COUNT(*) AS track_count, \
                MAX(COALESCE(t.artwork_1000, t.artwork_250)) AS thumbnail \
         FROM tracks_fts f JOIN tracks t ON t.rowid = f.rowid \
         WHERE tracks_fts MATCH ?1 AND TRIM(t.artist) <> '' \
         GROUP BY t.artist COLLATE NOCASE \
         ORDER BY track_count DESC, artist \
         LIMIT ?2",
    )
    .bind(&match_query)
    .bind(i64::from(limit))
    .fetch_all(db.reader())
    .await
    .map_err(|error| {
        AppError::permanent(
            ErrorSource::Storage,
            format!("local artist search failed: {error}"),
            None,
        )
    })?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let name: String = row.get("artist");

            ArtistHit {
                browse_id: format!("local:artist:{name}"),
                name,
                subscribers: None,
                thumbnail: row.get("thumbnail"),
            }
        })
        .collect())
}

/// Turn free text into an FTS5 MATCH expression.
///
/// Every token is quoted, so `"`, `*`, `OR`, `NEAR` and `-` in user input are
/// data, not syntax. Only the final token becomes a prefix search
/// (`"arij"*`), which is what makes as-you-type search feel immediate without
/// turning the first keystroke into a full-table scan.
pub fn to_match_query(text: &str) -> Option<String> {
    let tokens: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect();

    if tokens.is_empty() {
        return None;
    }

    let last = tokens.len() - 1;
    let parts: Vec<String> = tokens
        .iter()
        .enumerate()
        .map(|(index, token)| {
            if index == last {
                format!("\"{token}\"*")
            } else {
                format!("\"{token}\"")
            }
        })
        .collect();

    Some(parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_database;

    async fn insert(db: &Database, id: &str, title: &str, artist: &str, album: Option<&str>) {
        insert_rich(db, id, title, artist, album, None, None, None).await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn insert_rich(
        db: &Database,
        id: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        release_year: Option<i64>,
        artwork_250: Option<&str>,
        artwork_1000: Option<&str>,
    ) {
        sqlx::query(
            "INSERT INTO tracks \
             (id, title, artist, album, duration_ms, video_id, source, created_at, updated_at, \
              release_year, artwork_250, artwork_1000) \
             VALUES (?1, ?2, ?3, ?4, 210000, ?5, 'ytm', 0, 0, ?6, ?7, ?8)",
        )
        .bind(id)
        .bind(title)
        .bind(artist)
        .bind(album)
        .bind(id.trim_start_matches("yt:"))
        .bind(release_year)
        .bind(artwork_250)
        .bind(artwork_1000)
        .execute(db.writer())
        .await
        .expect("insert track");
    }

    #[tokio::test]
    async fn finds_tracks_by_title_and_artist() {
        let db = temp_database().await;
        insert(&db, "yt:a", "Call Me Dil", "Arijit Singh", Some("Album")).await;
        insert(&db, "yt:b", "Channa Mereya", "Arijit Singh", None).await;

        let by_title = search_local(&db, "dil", DEFAULT_LIMIT).await.expect("title");
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].id, "yt:a");
        assert_eq!(by_title[0].video_id, "a");
        assert_eq!(by_title[0].duration_ms, 210_000);
        assert_eq!(by_title[0].album.as_deref(), Some("Album"));

        let by_artist = search_local(&db, "arijit", DEFAULT_LIMIT).await.expect("artist");
        assert_eq!(by_artist.len(), 2);
    }

    #[tokio::test]
    async fn local_albums_group_matching_tracks_by_album() {
        let db = temp_database().await;
        insert_rich(
            &db,
            "yt:a",
            "Kesariya",
            "Arijit Singh",
            Some("Brahmastra"),
            Some(2022),
            Some("https://img/a-small.jpg"),
            Some("https://img/z-large.jpg"),
        )
        .await;
        insert_rich(
            &db,
            "yt:b",
            "Tum Hi Ho",
            "Arijit Singh",
            Some("brahmastra"),
            Some(2020),
            None,
            None,
        )
        .await;
        insert(&db, "yt:c", "Other Song", "Someone Else", Some("Other Album")).await;

        let albums = search_local_albums(&db, "arijit", DEFAULT_LIMIT)
            .await
            .expect("local albums");
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].title.to_lowercase(), "brahmastra");
        assert!(albums[0].browse_id.to_lowercase().ends_with("brahmastra"));
        assert_eq!(albums[0].artist.as_deref(), Some("Arijit Singh"));
        assert_eq!(albums[0].year.as_deref(), Some("2020"));
        assert_eq!(albums[0].thumbnail.as_deref(), Some("https://img/z-large.jpg"));
        assert_eq!(albums[0].track_count, Some(2));

        let missing = search_local_albums(&db, "zzzz", DEFAULT_LIMIT)
            .await
            .expect("no local albums");
        assert!(missing.is_empty());
    }

    #[tokio::test]
    async fn local_artists_group_matching_tracks_by_artist() {
        let db = temp_database().await;
        insert_rich(
            &db,
            "yt:a",
            "Kesariya",
            "Arijit Singh",
            Some("Brahmastra"),
            None,
            None,
            Some("https://img/artist.jpg"),
        )
        .await;
        insert(&db, "yt:b", "Tum Hi Ho", "Arijit Singh", None).await;
        insert(&db, "yt:c", "Arijit Theme", "Someone Else", None).await;

        let artists = search_local_artists(&db, "arijit", DEFAULT_LIMIT)
            .await
            .expect("local artists");
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[0].name, "Arijit Singh");
        assert_eq!(artists[0].browse_id, "local:artist:Arijit Singh");
        assert_eq!(artists[0].subscribers, None);
        assert_eq!(artists[0].thumbnail.as_deref(), Some("https://img/artist.jpg"));

        let limited = search_local_artists(&db, "arijit", 1)
            .await
            .expect("limited artists");
        assert_eq!(limited.len(), 1);

        let missing = search_local_artists(&db, "zzzz", DEFAULT_LIMIT)
            .await
            .expect("no local artists");
        assert!(missing.is_empty());
    }

    #[tokio::test]
    async fn local_group_search_tolerates_hostile_input() {
        let db = temp_database().await;
        insert(&db, "yt:a", "Call Me Dil", "Arijit Singh", Some("Album")).await;

        for query in [
            "\"",
            "dil OR",
            "dil\"*",
            "NEAR(dil",
            "-dil",
            "dil; DROP TABLE tracks; --",
        ] {
            let albums = search_local_albums(&db, query, DEFAULT_LIMIT).await;
            assert!(albums.is_ok(), "album query {query:?} failed: {albums:?}");

            let artists = search_local_artists(&db, query, DEFAULT_LIMIT).await;
            assert!(artists.is_ok(), "artist query {query:?} failed: {artists:?}");
        }
    }

    #[tokio::test]
    async fn last_token_is_a_prefix_match() {
        let db = temp_database().await;
        insert(&db, "yt:a", "Kesariya", "Arijit Singh", None).await;

        // As-you-type: "kesa" must already find "Kesariya".
        let hits = search_local(&db, "kesa", DEFAULT_LIMIT).await.expect("prefix");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Kesariya");
    }

    #[tokio::test]
    async fn respects_the_limit() {
        let db = temp_database().await;
        for i in 0..5 {
            insert(&db, &format!("yt:{i}"), &format!("Song {i}"), "Artist", None).await;
        }

        let hits = search_local(&db, "song", 2).await.expect("limit");
        assert_eq!(hits.len(), 2);
    }

    #[tokio::test]
    async fn hostile_input_is_data_not_syntax() {
        let db = temp_database().await;
        insert(&db, "yt:a", "Call Me Dil", "Arijit Singh", None).await;

        // Unbalanced quotes and FTS operators must not become a syntax error.
        for query in [
            "\"",
            "dil OR",
            "dil\"*",
            "NEAR(dil",
            "-dil",
            "dil; DROP TABLE tracks; --",
        ] {
            let result = search_local(&db, query, DEFAULT_LIMIT).await;
            assert!(result.is_ok(), "query {query:?} failed: {result:?}");
        }

        // The table is still there and the row is still findable.
        let hits = search_local(&db, "dil", DEFAULT_LIMIT).await.expect("still works");
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn empty_and_symbol_only_queries_produce_no_expression() {
        assert_eq!(to_match_query(""), None);
        assert_eq!(to_match_query("   "), None);
        assert_eq!(to_match_query("\"*-"), None);
        assert_eq!(to_match_query("Dil Se"), Some("\"dil\" \"se\"*".to_owned()));
    }
}
