//! YouTube Music search: autocomplete suggestions and song results.
//!
//! Spec: `5 Search` → suggestions, debounce, result mapping.
//!
//! The 80 ms debounce belongs to the UI: it decides *when* to ask. This module
//! only answers, so the throttle policy cannot drift between platforms.
//!
//! Results are mapped onto [`SearchHit`], whose `id` is the same namespaced id
//! the library stores (`yt:<video_id>`), so a search result can be queued,
//! stored and resolved without translation.

use std::collections::HashSet;
use std::sync::Arc;

use innertube_rs::error::InnertubeError;
use innertube_rs::models::music::{MusicSearchFilter, MusicTrackItem};
use innertube_rs::Innertube;

use crate::error::{AppError, AuthAction, ErrorSource};

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SearchHit {
    /// Namespaced id: `yt:<video_id>`.
    pub id: String,
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: u64,
    pub thumbnail: Option<String>,
    pub explicit: bool,
}

/// One page of results.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    /// Token for [`MusicSearch::more`]; `None` means the last page.
    pub continuation: Option<String>,
}

/// Song search on the shared session.
///
/// Reuses [`crate::streaming::InnertubeSource::session`] so a search and a
/// resolve share one `visitor_data`. A second session would be a second
/// identity, and stale identities earn 403s.
pub struct MusicSearch {
    session: Arc<Innertube>,
}

impl MusicSearch {
    pub fn new(session: Arc<Innertube>) -> Self {
        Self { session }
    }

    /// Autocomplete for the search field, music context only.
    ///
    /// An empty query is answered locally: no request, no error.
    pub async fn suggestions(&self, query: &str) -> Result<Vec<String>, AppError> {
        let Some(query) = normalise_query(query) else {
            return Ok(Vec::new());
        };

        let result = self
            .session
            .get_search_suggestions(&query, true)
            .await
            .map_err(|error| classify_search(&query, error))?;

        Ok(result.suggestions)
    }

    /// First page of songs.
    pub async fn songs(&self, query: &str) -> Result<SearchPage, AppError> {
        let Some(query) = normalise_query(query) else {
            return Ok(SearchPage::default());
        };

        let result = self
            .session
            .search_music(&query, Some(MusicSearchFilter::Songs))
            .await
            .map_err(|error| classify_search(&query, error))?;

        Ok(page_of(result.songs, result.videos, result.continuation_token))
    }

    /// Next page, using the token from the previous [`SearchPage`].
    pub async fn more(&self, query: &str, continuation: &str) -> Result<SearchPage, AppError> {
        let Some(query) = normalise_query(query) else {
            return Ok(SearchPage::default());
        };
        if continuation.is_empty() {
            return Ok(SearchPage::default());
        }

        let result = self
            .session
            .search_music_continuation(
                &query,
                Some(MusicSearchFilter::Songs),
                continuation,
            )
            .await
            .map_err(|error| classify_search(&query, error))?;

        Ok(page_of(result.songs, result.videos, result.continuation_token))
    }
}

/// Merge songs with music videos and drop duplicates.
///
/// YouTube Music files some tracks only under "videos", so dropping that list
/// would hide real results. Songs come first, so the song entry wins a tie.
fn page_of(
    songs: Vec<MusicTrackItem>,
    videos: Vec<MusicTrackItem>,
    continuation: Option<String>,
) -> SearchPage {
    let mut hits: Vec<SearchHit> = songs.into_iter().map(to_hit).collect();
    hits.extend(videos.into_iter().map(to_hit));

    SearchPage {
        hits: dedupe(hits),
        continuation: continuation.filter(|token| !token.is_empty()),
    }
}

/// Keep the first occurrence of each track, in order.
fn dedupe(hits: Vec<SearchHit>) -> Vec<SearchHit> {
    let mut seen = HashSet::new();
    hits.into_iter()
        .filter(|hit| !hit.video_id.is_empty() && seen.insert(hit.video_id.clone()))
        .collect()
}

fn to_hit(item: MusicTrackItem) -> SearchHit {
    let artist = if item.artists.is_empty() {
        "Unknown artist".to_owned()
    } else {
        item.artists
            .iter()
            .map(|artist| artist.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };

    let duration_ms = item
        .duration_ms
        .filter(|ms| *ms > 0)
        .unwrap_or_else(|| parse_duration_ms(item.duration.as_deref().unwrap_or("")));

    SearchHit {
        id: format!("yt:{}", item.video_id),
        video_id: item.video_id,
        title: item.title,
        artist,
        album: item.album.map(|album| album.title),
        duration_ms,
        thumbnail: item.thumbnail,
        explicit: item.is_explicit,
    }
}

/// `"3:45"` → `225_000`. Anything unparseable is `0`, never a panic.
pub fn parse_duration_ms(text: &str) -> u64 {
    let mut total: u64 = 0;
    let mut parts = 0;

    for part in text.trim().split(':').rev() {
        // Hours are the largest unit we accept; a fourth component is garbage.
        if parts == 3 {
            return 0;
        }
        match part.trim().parse::<u64>() {
            Ok(value) => {
                total += value * 60u64.saturating_pow(parts);
                parts += 1;
            }
            Err(_) => return 0,
        }
    }

    total * 1_000
}

/// Trim, collapse whitespace, and reject a query that cannot match anything.
///
/// YouTube treats a single character as a full search, which is pure noise, so
/// one-character queries are answered locally with no results.
pub fn normalise_query(query: &str) -> Option<String> {
    let collapsed = query.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() < 2 {
        None
    } else {
        Some(collapsed)
    }
}

/// Map a search failure onto the four-way error model.
///
/// Search is read-only and cheap to retry, so a bot wall or a 5xx is
/// transient. Authentication problems ask the user to sign in; a removed
/// entity is permanent.
fn classify_search(query: &str, error: InnertubeError) -> AppError {
    match error {
        InnertubeError::Network(ref inner) => {
            AppError::transient(ErrorSource::Streaming, inner.to_string())
        }
        InnertubeError::AuthenticationRequired(message) | InnertubeError::OAuth2(message) => {
            AppError::auth(ErrorSource::Streaming, message, AuthAction::None)
        }
        InnertubeError::Restricted(message) | InnertubeError::NotFound(message) => {
            AppError::permanent(
                ErrorSource::Streaming,
                format!("search \"{query}\" was refused: {message}"),
                None,
            )
        }
        InnertubeError::Json(error) => AppError::transient(ErrorSource::Streaming, error.to_string()),
        InnertubeError::Proto(error) => {
            AppError::transient(ErrorSource::Streaming, error.to_string())
        }
        InnertubeError::Format(message)
        | InnertubeError::Player(message)
        | InnertubeError::Other(message) => {
            AppError::transient(ErrorSource::Streaming, message)
        }
        InnertubeError::Api { status, message } => {
            AppError::transient(ErrorSource::Streaming, format!("{status}: {message}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(video_id: &str, title: &str) -> SearchHit {
        SearchHit {
            id: format!("yt:{video_id}"),
            video_id: video_id.to_owned(),
            title: title.to_owned(),
            artist: "Artist".to_owned(),
            album: None,
            duration_ms: 180_000,
            thumbnail: None,
            explicit: false,
        }
    }

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration_ms("3:45"), 225_000);
        assert_eq!(parse_duration_ms("1:02:03"), 3_723_000);
        assert_eq!(parse_duration_ms("0:07"), 7_000);
        assert_eq!(parse_duration_ms("45"), 45_000);
        assert_eq!(parse_duration_ms(""), 0);
        assert_eq!(parse_duration_ms("n/a"), 0);
        assert_eq!(parse_duration_ms("1:2:3:4"), 0);
    }

    #[test]
    fn normalises_queries() {
        assert_eq!(normalise_query("  arijit   singh "), Some("arijit singh".to_owned()));
        assert_eq!(normalise_query("a"), None);
        assert_eq!(normalise_query("   "), None);
        // Two characters is a real query, in any script.
        assert_eq!(normalise_query("رو"), Some("رو".to_owned()));
    }

    #[test]
    fn dedupe_keeps_first_occurrence_and_drops_empty_ids() {
        let hits = vec![
            hit("a", "Song"),
            hit("b", "Other"),
            hit("a", "Duplicate"),
            hit("", "Broken"),
        ];

        let deduped = dedupe(hits);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].title, "Song");
        assert_eq!(deduped[1].title, "Other");
    }

    #[test]
    fn empty_continuation_is_dropped() {
        let page = page_of(Vec::new(), Vec::new(), Some(String::new()));
        assert!(page.continuation.is_none());
        assert!(page.hits.is_empty());
    }

    #[test]
    fn network_failures_are_transient() {
        let error = classify_search(
            "ap dhillon",
            InnertubeError::Other("connection reset".to_owned()),
        );
        assert!(error.is_transient());
    }

    #[test]
    fn bot_walls_ask_for_auth() {
        let error = classify_search(
            "ap dhillon",
            InnertubeError::AuthenticationRequired("sign in to confirm".to_owned()),
        );
        assert!(error.is_auth());
    }

    #[test]
    fn refused_search_is_permanent() {
        let error = classify_search(
            "ap dhillon",
            InnertubeError::Restricted("blocked".to_owned()),
        );
        assert!(matches!(error, AppError::Permanent { .. }));
        assert!(!error.is_transient());
    }
}
