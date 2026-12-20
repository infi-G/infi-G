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
use innertube_rs::models::music::{
    MusicAlbumItem, MusicAlbumView, MusicArtistItem, MusicArtistPage, MusicPlaylistItem,
    MusicPlaylistView, MusicSearchFilter, MusicSearchResults, MusicTrackItem,
};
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
    /// True when the page came from the local library because the network
    /// search failed ([`crate::streaming::SearchService`]).
    #[serde(default)]
    pub local: bool,
    /// True when these hits came from the general-YouTube fallback
    /// stage (DECISION #32), never the primary music search.
    #[serde(default)]
    pub fallback: bool,
}

/// An album result. `browse_id` (`MPREb_…`) opens the album page; it is not a
/// playable track id.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AlbumHit {
    pub browse_id: String,
    pub title: String,
    pub artist: Option<String>,
    pub year: Option<String>,
    pub thumbnail: Option<String>,
    pub track_count: Option<u32>,
}

/// An artist result. `browse_id` (`UC…` / `MPLA…`) opens the artist page.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ArtistHit {
    pub browse_id: String,
    pub name: String,
    pub subscribers: Option<String>,
    pub thumbnail: Option<String>,
}

/// A playlist result. `browse_id` opens the playlist page.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlaylistHit {
    pub browse_id: String,
    pub title: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub track_count: Option<u32>,
    pub thumbnail: Option<String>,
    pub owned: bool,
}

/// One page of albums: pagination and the local fallback have exactly
/// the semantics songs already have: `local` marks an answer from the
/// library, and `continuation` is the token for the next page.
/// Concrete (non-generic) since the B7 facade freeze.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AlbumPage {
    pub hits: Vec<AlbumHit>,
    /// Token for `more_albums`; `None` means the last page.
    pub continuation: Option<String>,
    #[serde(default)]
    pub local: bool,
}

/// One page of artists (see [`AlbumPage`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ArtistPage {
    pub hits: Vec<ArtistHit>,
    /// Token for `more_artists`; `None` means the last page.
    pub continuation: Option<String>,
    #[serde(default)]
    pub local: bool,
}

/// One page of playlists (see [`AlbumPage`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlaylistPage {
    pub hits: Vec<PlaylistHit>,
    /// Token for `more_playlists`; `None` means the last page.
    pub continuation: Option<String>,
    #[serde(default)]
    pub local: bool,
}

/// Full album page (`browse_album`, browse id `MPREb_…`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AlbumDetail {
    pub browse_id: String,
    pub title: String,
    pub artist: Option<String>,
    pub artists: Vec<String>,
    pub album_type: Option<String>,
    pub year: Option<String>,
    pub description: Option<String>,
    pub thumbnail: Option<String>,
    pub track_count: Option<u32>,
    pub duration: Option<String>,
    pub explicit: bool,
    pub tracks: Vec<SearchHit>,
}

/// Full artist page (`browse_artist`, channel/MPLA id).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ArtistDetail {
    pub browse_id: String,
    pub name: String,
    pub description: Option<String>,
    pub subscribers: Option<String>,
    pub monthly_listeners: Option<String>,
    pub thumbnail: Option<String>,
    pub top_songs: Vec<SearchHit>,
    pub albums: Vec<AlbumHit>,
    pub singles: Vec<AlbumHit>,
}

/// Full playlist page (`browse_playlist`, browse id / playlist id).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlaylistDetail {
    pub browse_id: String,
    pub title: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub track_count: Option<u32>,
    pub thumbnail: Option<String>,
    pub tracks: Vec<SearchHit>,
}

/// Every group the search screen shows at once.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SearchResults {
    pub songs: Vec<SearchHit>,
    pub albums: Vec<AlbumHit>,
    pub artists: Vec<ArtistHit>,
    pub playlists: Vec<PlaylistHit>,
    /// Token for [`MusicSearch::more_all`].
    pub continuation: Option<String>,
    /// True when the screen is showing local-library results because the
    /// network search failed. The UI can then label them "offline".
    #[serde(default)]
    pub local: bool,
    /// True when the songs came from the general-YouTube / iTunes
    /// fallback stages (DECISION #32).
    #[serde(default)]
    pub fallback: bool,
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

    /// First page of general (unfiltered) YouTube search: songs and
    /// videos together. Fallback stage when the music-filtered search
    /// fails (`SearchService` chain, Riff pattern adapted — same
    /// session, no yt-dlp spawn).
    pub async fn general_songs(&self, query: &str) -> Result<SearchPage, AppError> {
        let Some(query) = normalise_query(query) else {
            return Ok(SearchPage::default());
        };
        let result = self
            .session
            .search_music(&query, None)
            .await
            .map_err(|error| classify_search(&query, error))?;
        Ok(page_of(result.songs, result.videos, result.continuation_token))
    }

    /// First page of every group: songs, albums, artists and playlists.
    ///
    /// Measured, not assumed: an unfiltered music search returns songs only
    /// (albums, artists and playlists came back empty in the live probe), so
    /// the four filters are requested separately and merged.
    ///
    /// Each group runs in its own task. Four response parsers polled on one
    /// stack overflowed a 1 MB thread in the probe (`docs/ERRORS.md` E-010),
    /// so the requests are concurrent across the runtime rather than nested.
    ///
    /// Songs are the primary group: if they fail, the call fails. A missing
    /// secondary group degrades to empty instead of taking the screen down.
    pub async fn all(&self, query: &str) -> Result<SearchResults, AppError> {
        let Some(query) = normalise_query(query) else {
            return Ok(SearchResults::default());
        };

        let songs = spawn_group(&self.session, &query, MusicSearchFilter::Songs);
        let albums = spawn_group(&self.session, &query, MusicSearchFilter::Albums);
        let artists = spawn_group(&self.session, &query, MusicSearchFilter::Artists);
        let playlists = spawn_group(&self.session, &query, MusicSearchFilter::Playlists);

        let (songs, albums, artists, playlists) = tokio::join!(songs, albums, artists, playlists);

        let songs = joined(songs)?;
        let continuation = songs.continuation_token.filter(|token| !token.is_empty());

        let mut song_hits: Vec<SearchHit> = songs.songs.into_iter().map(to_hit).collect();
        song_hits.extend(songs.videos.into_iter().map(to_hit));

        Ok(SearchResults {
            local: false,
            fallback: false,
            songs: dedupe(song_hits),
            albums: joined(albums)
                .map(|page| page.albums.into_iter().map(to_album).collect())
                .unwrap_or_default(),
            artists: joined(artists)
                .map(|page| page.artists.into_iter().map(to_artist).collect())
                .unwrap_or_default(),
            playlists: joined(playlists)
                .map(|page| page.playlists.into_iter().map(to_playlist).collect())
                .unwrap_or_default(),
            continuation,
        })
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

    /// First page of albums, with a continuation token for the next one.
    pub async fn albums(&self, query: &str) -> Result<AlbumPage, AppError> {
        self.group(query, MusicSearchFilter::Albums, None)
            .await
            .map(album_page)
    }

    /// Next page of albums, using the token from [`Self::albums`].
    pub async fn more_albums(
        &self,
        query: &str,
        continuation: &str,
    ) -> Result<AlbumPage, AppError> {
        self.group(query, MusicSearchFilter::Albums, Some(continuation))
            .await
            .map(album_page)
    }

    /// First page of artists, with a continuation token for the next one.
    pub async fn artists(&self, query: &str) -> Result<ArtistPage, AppError> {
        self.group(query, MusicSearchFilter::Artists, None)
            .await
            .map(artist_page)
    }

    /// Next page of artists, using the token from [`Self::artists`].
    pub async fn more_artists(
        &self,
        query: &str,
        continuation: &str,
    ) -> Result<ArtistPage, AppError> {
        self.group(query, MusicSearchFilter::Artists, Some(continuation))
            .await
            .map(artist_page)
    }

    /// First page of playlists, with a continuation token for the next one.
    pub async fn playlists(&self, query: &str) -> Result<PlaylistPage, AppError> {
        self.group(query, MusicSearchFilter::Playlists, None)
            .await
            .map(playlist_page)
    }

    /// Next page of playlists, using the token from [`Self::playlists`].
    pub async fn more_playlists(
        &self,
        query: &str,
        continuation: &str,
    ) -> Result<PlaylistPage, AppError> {
        self.group(query, MusicSearchFilter::Playlists, Some(continuation))
            .await
            .map(playlist_page)
    }

    /// Full album page for a browse id (`MPREb_…`).
    pub async fn album(&self, browse_id: &str) -> Result<AlbumDetail, AppError> {
        let view = self
            .session
            .get_music_album(browse_id)
            .await
            .map_err(|error| classify_search(browse_id, error))?;
        Ok(album_detail(view))
    }

    /// Full artist page for a channel/artist id (`UC…`, `MPLA…`).
    pub async fn artist(&self, browse_id: &str) -> Result<ArtistDetail, AppError> {
        let mut page = self
            .session
            .get_music_artist(browse_id)
            .await
            .map_err(|error| classify_search(browse_id, error))?;
        // Artist "Popular songs" rows sometimes arrive without a duration.
        // The shelf's playlist carries the same tracks with durations, so
        // fill any missing values from one playlist fetch.
        if page.top_songs.iter().any(|track| track.duration_ms.unwrap_or(0) == 0) {
            if let Some(playlist_id) = page.songs_playlist_id.clone() {
                if let Ok(view) = self.session.get_music_playlist_details(&playlist_id).await {
                    let durations: std::collections::HashMap<String, u64> = view
                        .tracks
                        .iter()
                        .filter_map(|track| {
                            track
                                .duration_ms
                                .filter(|ms| *ms > 0)
                                .map(|ms| (track.video_id.clone(), ms))
                        })
                        .collect();
                    for track in &mut page.top_songs {
                        if track.duration_ms.unwrap_or(0) == 0 {
                            if let Some(ms) = durations.get(&track.video_id) {
                                track.duration_ms = Some(*ms);
                            }
                        }
                    }
                }
            }
        }
        Ok(artist_detail(page))
    }

    /// Full playlist page for a browse/playlist id (`VL…`, `PL…`, `OLAK5uy_…`).
    pub async fn playlist(&self, browse_id: &str) -> Result<PlaylistDetail, AppError> {
        let view = self
            .session
            .get_music_playlist_details(browse_id)
            .await
            .map_err(|error| classify_search(browse_id, error))?;
        Ok(playlist_detail(view))
    }

    /// One group page, first or continuation, through the matching filter.
    ///
    /// The filter matters on the continuation request too: YouTube returns a
    /// shelf shaped for the filter it was asked for, and the parser files each
    /// renderer under the field that filter names.
    async fn group(
        &self,
        query: &str,
        filter: MusicSearchFilter,
        continuation: Option<&str>,
    ) -> Result<MusicSearchResults, AppError> {
        let Some(query) = normalise_query(query) else {
            return Ok(MusicSearchResults::default());
        };
        if continuation.is_some_and(str::is_empty) {
            return Ok(MusicSearchResults::default());
        }

        let result = match continuation {
            Some(token) => {
                self.session
                    .search_music_continuation(&query, Some(filter), token)
                    .await
            }
            None => self.session.search_music(&query, Some(filter)).await,
        };

        result.map_err(|error| classify_search(&query, error))
    }
}

fn album_page(result: MusicSearchResults) -> AlbumPage {
    AlbumPage {
        hits: result.albums.into_iter().map(to_album).collect(),
        continuation: result
            .continuation_token
            .filter(|token| !token.is_empty()),
        local: false,
    }
}

fn artist_page(result: MusicSearchResults) -> ArtistPage {
    ArtistPage {
        hits: result.artists.into_iter().map(to_artist).collect(),
        continuation: result
            .continuation_token
            .filter(|token| !token.is_empty()),
        local: false,
    }
}

fn playlist_page(result: MusicSearchResults) -> PlaylistPage {
    PlaylistPage {
        hits: result.playlists.into_iter().map(to_playlist).collect(),
        continuation: result
            .continuation_token
            .filter(|token| !token.is_empty()),
        local: false,
    }
}

fn spawn_group(
    session: &Arc<Innertube>,
    query: &str,
    filter: MusicSearchFilter,
) -> tokio::task::JoinHandle<Result<MusicSearchResults, AppError>> {
    let session = Arc::clone(session);
    let query = query.to_owned();

    tokio::spawn(async move {
        session
            .search_music(&query, Some(filter))
            .await
            .map_err(|error| classify_search(&query, error))
    })
}

/// Await a group task, turning a panic into a classified error instead of a
/// silent empty group.
fn joined(
    result: Result<Result<MusicSearchResults, AppError>, tokio::task::JoinError>,
) -> Result<MusicSearchResults, AppError> {
    match result {
        Ok(inner) => inner,
        Err(error) => Err(AppError::transient(
            ErrorSource::Streaming,
            format!("search task failed: {error}"),
        )),
    }
}

fn to_album(item: MusicAlbumItem) -> AlbumHit {
    let fallback = item
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    AlbumHit {
        browse_id: item.browse_id,
        title: item.title,
        artist: item.artist.or({
            if fallback.is_empty() {
                None
            } else {
                Some(fallback)
            }
        }),
        year: item.year,
        thumbnail: item.thumbnail,
        track_count: item.track_count,
    }
}

fn to_artist(item: MusicArtistItem) -> ArtistHit {
    ArtistHit {
        browse_id: item.browse_id,
        name: item.name,
        subscribers: item.subscribers,
        thumbnail: item.thumbnail,
    }
}

fn to_playlist(item: MusicPlaylistItem) -> PlaylistHit {
    PlaylistHit {
        browse_id: item.browse_id,
        title: item.title,
        author: item.author,
        description: item.description,
        track_count: item.track_count,
        thumbnail: item.thumbnail,
        owned: item.owned,
    }
}

fn joined_artists(artists: &[innertube_rs::models::music::MusicArtistRef]) -> Vec<String> {
    artists.iter().map(|artist| artist.name.clone()).collect()
}

fn album_detail(view: MusicAlbumView) -> AlbumDetail {
    let artists = joined_artists(&view.artists);
    let artist = view.artist.clone().or_else(|| {
        if artists.is_empty() {
            None
        } else {
            Some(artists.join(", "))
        }
    });
    AlbumDetail {
        browse_id: view.browse_id,
        title: view.title,
        artist,
        artists,
        album_type: view.album_type,
        year: view.year,
        description: view.description,
        thumbnail: view.thumbnail,
        track_count: view.track_count,
        duration: view.duration,
        explicit: view.is_explicit,
        tracks: view.tracks.into_iter().map(to_hit).collect(),
    }
}

fn artist_detail(page: MusicArtistPage) -> ArtistDetail {
    ArtistDetail {
        browse_id: page.id,
        name: page.name,
        description: page.description,
        subscribers: page.subscribers,
        monthly_listeners: page.monthly_listeners,
        thumbnail: page.thumbnail,
        top_songs: page.top_songs.into_iter().map(to_hit).collect(),
        albums: page.albums.into_iter().map(to_album).collect(),
        singles: page.singles.into_iter().map(to_album).collect(),
    }
}

fn playlist_detail(view: MusicPlaylistView) -> PlaylistDetail {
    PlaylistDetail {
        browse_id: view.id,
        title: view.title,
        description: view.description,
        author: view.author.map(|author| author.name),
        track_count: view.track_count,
        thumbnail: view.thumbnail,
        tracks: view.tracks.into_iter().map(to_hit).collect(),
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
        local: false,
        fallback: false,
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
pub(crate) fn normalise_query(query: &str) -> Option<String> {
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
pub(crate) fn classify_search(query: &str, error: InnertubeError) -> AppError {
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
    fn empty_results_have_no_groups() {
        let results = SearchResults::default();
        assert!(results.songs.is_empty());
        assert!(results.albums.is_empty());
        assert!(results.artists.is_empty());
        assert!(results.playlists.is_empty());
        assert!(results.continuation.is_none());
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

    use innertube_rs::models::music::MusicArtistRef;

    fn artist_ref(name: &str, id: Option<&str>) -> MusicArtistRef {
        MusicArtistRef { name: name.to_owned(), browse_id: id.map(str::to_owned) }
    }

    #[test]
    fn album_detail_maps_header_artists_and_tracks() {
        let view = MusicAlbumView {
            browse_id: "MPREb_1".to_owned(),
            title: "Album".to_owned(),
            artist: None,
            artists: vec![artist_ref("A", None), artist_ref("B", None)],
            album_type: Some("Album".to_owned()),
            year: Some("2024".to_owned()),
            description: Some("desc".to_owned()),
            thumbnail: Some("https://img".to_owned()),
            track_count: Some(2),
            duration: Some("6:00".to_owned()),
            duration_ms: Some(360_000),
            audio_playlist_id: None,
            is_explicit: true,
            tracks: vec![],
        };
        let detail = album_detail(view);
        assert_eq!(detail.browse_id, "MPREb_1");
        assert_eq!(detail.artist.as_deref(), Some("A, B"));
        assert_eq!(detail.artists, vec!["A".to_owned(), "B".to_owned()]);
        assert_eq!(detail.year.as_deref(), Some("2024"));
        assert!(detail.explicit);
        assert!(detail.tracks.is_empty());
    }

    #[test]
    fn playlist_detail_maps_author_and_description() {
        let view = MusicPlaylistView {
            id: "PL1".to_owned(),
            title: "Mix".to_owned(),
            description: Some("great".to_owned()),
            author: Some(artist_ref("Author", None)),
            track_count: Some(5),
            thumbnail: Some("https://img".to_owned()),
            tracks: vec![],
            owned: false,
            privacy: Some("PUBLIC".to_owned()),
            duration: Some("20:00".to_owned()),
            year: None,
            is_collaborative: false,
        };
        let detail = playlist_detail(view);
        assert_eq!(detail.browse_id, "PL1");
        assert_eq!(detail.author.as_deref(), Some("Author"));
        assert_eq!(detail.description.as_deref(), Some("great"));
        assert_eq!(detail.track_count, Some(5));
    }

    #[test]
    fn artist_detail_maps_top_songs_and_album_refs() {
        let page = MusicArtistPage {
            id: "UC1".to_owned(),
            channel_id: None,
            name: "Artist".to_owned(),
            description: Some("bio".to_owned()),
            views: None,
            subscribers: Some("1M".to_owned()),
            monthly_listeners: Some("2M".to_owned()),
            subscribed: false,
            shuffle_id: None,
            radio_id: None,
            songs_playlist_id: None,
            thumbnail: Some("https://img".to_owned()),
            top_songs: vec![],
            albums: vec![],
            singles: vec![],
            videos: vec![],
            featured_on: vec![],
            similar_artists: vec![],
        };
        let detail = artist_detail(page);
        assert_eq!(detail.browse_id, "UC1");
        assert_eq!(detail.name, "Artist");
        assert_eq!(detail.subscribers.as_deref(), Some("1M"));
        assert_eq!(detail.monthly_listeners.as_deref(), Some("2M"));
        assert!(detail.top_songs.is_empty());
    }
}
