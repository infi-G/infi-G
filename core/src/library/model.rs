//! Library plain-data model (DECISION #30, B5): rows of the `tracks`,
//! `playlists`, `playlist_tracks` and `play_history` tables from
//! `0001_initial.sql`, plus the scrobble hand-off event B6 will drain.

use serde::{Deserialize, Serialize};

/// One library track (`tracks` row). Ids are namespaced
/// (`yt:<video_id>`, `local:/path`, `spotify:<id>`, …) so sources never
/// collide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: i64,
    pub isrc: Option<String>,
    pub video_id: Option<String>,
    pub release_year: Option<i64>,
    pub genre: Option<String>,
    pub explicit: bool,
    pub artwork_250: Option<String>,
    pub source: String,
}

impl LibraryTrack {
    /// Minimal local/queue track (search hits and queue items carry only
    /// id/title/artist/duration).
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        artist: impl Into<String>,
        duration_ms: i64,
        source: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: None,
            duration_ms,
            isrc: None,
            video_id: None,
            release_year: None,
            genre: None,
            explicit: false,
            artwork_250: None,
            source: source.into(),
        }
    }

    /// The queue-item view (what the queue state machine carries).
    pub fn queue_item(&self) -> crate::playback::QueueItem {
        crate::playback::QueueItem::new(
            self.id.clone(),
            self.title.clone(),
            self.artist.clone(),
            self.duration_ms.max(0) as u64,
        )
    }
}

/// One playlist (`playlists` row). The liked-songs list is the single
/// playlist with `is_liked = 1`, created on first use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: i64,
    pub title: String,
    pub description: Option<String>,
    pub artwork_url: Option<String>,
    pub source: String,
    pub source_id: Option<String>,
    pub is_liked: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One playlist member with its track (`playlist_tracks` + `tracks`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaylistEntry {
    pub track: LibraryTrack,
    pub position: i64,
    pub added_at: i64,
}

/// One play (`play_history` row joined with its track).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentPlay {
    pub track: LibraryTrack,
    pub played_at: i64,
    pub duration_ms: i64,
    pub completed_ms: Option<i64>,
    pub skipped: bool,
}

/// A persisted scrobble event: written at track end (DECISION #30),
/// delivered by B6. `dispatched_at` stays null until then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScrobbleEvent {
    pub id: i64,
    pub track_id: String,
    pub played_at: i64,
    pub duration_ms: i64,
    pub completed_ms: Option<i64>,
    pub dispatched_at: Option<i64>,
}
