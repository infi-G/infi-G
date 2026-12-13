//! Search chain: network first, the local library when it fails, prefix cache.
//!
//! Spec: `4 Search` → "local FTS fallback when the network search fails",
//! "prefix cache". The 80 ms debounce stays in the UI: this module answers
//! once, so the throttle cannot drift between platforms.
//!
//! [`SearchService`] is what the UI holds. It wraps a [`SearchBackend`]
//! (normally [`MusicSearch`]) and a [`Database`]:
//!
//! - [`SearchService::all`], [`SearchService::songs`],
//!   [`SearchService::albums`] and [`SearchService::artists`] try the network
//!   and answer from the local FTS index when it fails and the library has
//!   matches. [`SearchService::playlists`] falls back to an empty `local`
//!   group until the library exists in M4 (DECISION #21, B3.1).
//!   `SearchResults::local` / page `local` flags tell the UI to label them
//!   "offline". Continuation pages are network-only: the library answers one
//!   ranked page, not a continuation chain.
//! - [`SearchService::local`] is the instant first paint the search spec asks
//!   for (0–2 ms), so the dropdown can show something before the network
//!   answers.
//! - Suggestions and full results are cached per query. A longer query can be
//!   painted from the longest cached prefix while its own request is in flight
//!   ([`SearchService::cached_suggestions`]).
//!
//! The network answer wins when it succeeds. An empty local library leaves the
//! network error untouched: the fallback never turns a real failure into a
//! silent empty screen.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use innertube_rs::Innertube;

use crate::db::search::DEFAULT_LIMIT;
use crate::db::{search_local, search_local_albums, search_local_artists, Database};
use crate::error::AppError;
use crate::streaming::resolve::BoxFuture;
use crate::streaming::search::{
    normalise_query, AlbumPage, ArtistPage, GroupPage, MusicSearch, PlaylistPage, SearchPage,
    SearchResults,
};
use crate::streaming::SearchHit;

/// Full search results are reused for this long.
const RESULTS_TTL: Duration = Duration::from_secs(300);

/// Suggestions are reused for this long.
const SUGGESTIONS_TTL: Duration = Duration::from_secs(600);

/// Queries kept per cache. Bounded so a long session cannot grow without
/// limit; the oldest entry is dropped first.
const CACHE_CAPACITY: usize = 64;

/// The network half of the search chain.
pub trait SearchBackend: Send + Sync {
    fn suggestions<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<Vec<String>, AppError>>;
    fn all<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<SearchResults, AppError>>;
    fn songs<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<SearchPage, AppError>>;
    fn more<'a>(
        &'a self,
        query: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<SearchPage, AppError>>;
    fn albums<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<AlbumPage, AppError>>;
    fn more_albums<'a>(
        &'a self,
        query: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<AlbumPage, AppError>>;
    fn artists<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<ArtistPage, AppError>>;
    fn more_artists<'a>(
        &'a self,
        query: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<ArtistPage, AppError>>;
    fn playlists<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<PlaylistPage, AppError>>;
    fn more_playlists<'a>(
        &'a self,
        query: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<PlaylistPage, AppError>>;
}

impl SearchBackend for MusicSearch {
    fn suggestions<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<Vec<String>, AppError>> {
        Box::pin(async move { MusicSearch::suggestions(self, query).await })
    }

    fn all<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<SearchResults, AppError>> {
        Box::pin(async move { MusicSearch::all(self, query).await })
    }

    fn songs<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<SearchPage, AppError>> {
        Box::pin(async move { MusicSearch::songs(self, query).await })
    }

    fn more<'a>(
        &'a self,
        query: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<SearchPage, AppError>> {
        Box::pin(async move { MusicSearch::more(self, query, continuation).await })
    }

    fn albums<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<AlbumPage, AppError>> {
        Box::pin(async move { MusicSearch::albums(self, query).await })
    }

    fn more_albums<'a>(
        &'a self,
        query: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<AlbumPage, AppError>> {
        Box::pin(async move { MusicSearch::more_albums(self, query, continuation).await })
    }

    fn artists<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<ArtistPage, AppError>> {
        Box::pin(async move { MusicSearch::artists(self, query).await })
    }

    fn more_artists<'a>(
        &'a self,
        query: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<ArtistPage, AppError>> {
        Box::pin(async move { MusicSearch::more_artists(self, query, continuation).await })
    }

    fn playlists<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<PlaylistPage, AppError>> {
        Box::pin(async move { MusicSearch::playlists(self, query).await })
    }

    fn more_playlists<'a>(
        &'a self,
        query: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<PlaylistPage, AppError>> {
        Box::pin(async move { MusicSearch::more_playlists(self, query, continuation).await })
    }
}

/// Network search with the local library as its fallback.
pub struct SearchService {
    online: Arc<dyn SearchBackend>,
    library: Database,
    suggestions: Cache<Vec<String>>,
    results: Cache<SearchResults>,
}

impl SearchService {
    pub fn new(online: Arc<dyn SearchBackend>, library: Database) -> Self {
        Self {
            online,
            library,
            suggestions: Cache::new(CACHE_CAPACITY, SUGGESTIONS_TTL),
            results: Cache::new(CACHE_CAPACITY, RESULTS_TTL),
        }
    }

    /// [`Self::new`] with the YouTube Music backend.
    pub fn from_session(session: Arc<Innertube>, library: Database) -> Self {
        Self::new(Arc::new(MusicSearch::new(session)), library)
    }

    /// Local-only search: the 0–2 ms first paint.
    pub async fn local(&self, query: &str) -> Result<Vec<SearchHit>, AppError> {
        search_local(&self.library, query, DEFAULT_LIMIT).await
    }

    /// Autocomplete for the search field.
    ///
    /// An exact cached query is answered without a request. When the request
    /// fails, the longest cached prefix is returned instead of a spinner; with
    /// no prefix the error is passed on unchanged.
    pub async fn suggestions(&self, query: &str) -> Result<Vec<String>, AppError> {
        let Some(key) = cache_key(query) else {
            return self.online.suggestions(query).await;
        };

        if let Some(cached) = self.suggestions.get(&key) {
            return Ok(cached);
        }

        match self.online.suggestions(query).await {
            Ok(items) => {
                self.suggestions.store(key, items.clone());
                Ok(items)
            }
            Err(error) => match self.suggestions.longest_prefix(&key) {
                Some((_, stale)) => Ok(stale),
                None => Err(error),
            },
        }
    }

    /// The best cached answer for `query`, exact or from a shorter prefix.
    ///
    /// Returns the prefix that answered, so the UI can mark a shortened answer
    /// as stale (< `query`) instead of presenting it as complete.
    pub fn cached_suggestions(&self, query: &str) -> Option<(String, Vec<String>)> {
        let key = cache_key(query)?;

        if let Some(exact) = self.suggestions.get(&key) {
            return Some((key, exact));
        }

        self.suggestions.longest_prefix(&key)
    }

    /// First page of every group, with the local library as the fallback.
    pub async fn all(&self, query: &str) -> Result<SearchResults, AppError> {
        let Some(key) = cache_key(query) else {
            return self.online.all(query).await;
        };

        if let Some(cached) = self.results.get(&key) {
            return Ok(cached);
        }

        match self.online.all(query).await {
            Ok(results) => {
                self.results.store(key, results.clone());
                Ok(results)
            }
            Err(error) => {
                let hits = match search_local(&self.library, query, DEFAULT_LIMIT).await {
                    Ok(hits) => hits,
                    // The fallback is best effort: a storage failure must not
                    // hide the network failure the user needs to understand.
                    Err(_) => return Err(error),
                };

                // Albums and artists derive from the same matched library rows
                // (DECISION #21, B3.1). Playlists stay empty until the library
                // exists in M4. A group storage failure degrades to empty
                // rather than hiding a usable song answer.
                let albums =
                    search_local_albums(&self.library, query, DEFAULT_LIMIT)
                        .await
                        .unwrap_or_default();
                let artists =
                    search_local_artists(&self.library, query, DEFAULT_LIMIT)
                        .await
                        .unwrap_or_default();

                if hits.is_empty() && albums.is_empty() && artists.is_empty() {
                    return Err(error);
                }

                Ok(SearchResults {
                    local: true,
                    songs: hits,
                    albums,
                    artists,
                    playlists: Vec::new(),
                    continuation: None,
                })
            }
        }
    }

    /// The cached answer for `query`, exact or from a shorter prefix.
    ///
    /// Same contract as [`Self::cached_suggestions`]: the returned string is
    /// the cached prefix, which may be shorter than `query`.
    pub fn cached_results(&self, query: &str) -> Option<(String, SearchResults)> {
        let key = cache_key(query)?;

        if let Some(exact) = self.results.get(&key) {
            return Some((key, exact));
        }

        self.results.longest_prefix(&key)
    }

    /// Next page. There is no local fallback: the library answers one ranked
    /// page, not a continuation chain, so an offline page request fails.
    pub async fn more(&self, query: &str, continuation: &str) -> Result<SearchPage, AppError> {
        self.online.more(query, continuation).await
    }

    /// First page of songs, with the local library as the fallback.
    pub async fn songs(&self, query: &str) -> Result<SearchPage, AppError> {
        match self.online.songs(query).await {
            Ok(page) => Ok(page),
            Err(error) => {
                let hits = match search_local(&self.library, query, DEFAULT_LIMIT).await {
                    Ok(hits) => hits,
                    Err(_) => return Err(error),
                };

                if hits.is_empty() {
                    return Err(error);
                }

                Ok(SearchPage {
                    hits,
                    continuation: None,
                    local: true,
                })
            }
        }
    }

    /// First page of albums, with the local library as the fallback.
    pub async fn albums(&self, query: &str) -> Result<AlbumPage, AppError> {
        match self.online.albums(query).await {
            Ok(page) => Ok(page),
            Err(error) => {
                let hits = match search_local_albums(&self.library, query, DEFAULT_LIMIT).await {
                    Ok(hits) => hits,
                    Err(_) => return Err(error),
                };

                if hits.is_empty() {
                    return Err(error);
                }

                Ok(GroupPage {
                    hits,
                    continuation: None,
                    local: true,
                })
            }
        }
    }

    /// Next page of albums. There is no local fallback: the library answers one
    /// ranked page, not a continuation chain.
    pub async fn more_albums(
        &self,
        query: &str,
        continuation: &str,
    ) -> Result<AlbumPage, AppError> {
        self.online.more_albums(query, continuation).await
    }

    /// First page of artists, with the local library as the fallback.
    pub async fn artists(&self, query: &str) -> Result<ArtistPage, AppError> {
        match self.online.artists(query).await {
            Ok(page) => Ok(page),
            Err(error) => {
                let hits = match search_local_artists(&self.library, query, DEFAULT_LIMIT).await {
                    Ok(hits) => hits,
                    Err(_) => return Err(error),
                };

                if hits.is_empty() {
                    return Err(error);
                }

                Ok(GroupPage {
                    hits,
                    continuation: None,
                    local: true,
                })
            }
        }
    }

    /// Next page of artists. There is no local fallback: the library answers one
    /// ranked page, not a continuation chain.
    pub async fn more_artists(
        &self,
        query: &str,
        continuation: &str,
    ) -> Result<ArtistPage, AppError> {
        self.online.more_artists(query, continuation).await
    }

    /// First page of playlists, with the local library as the fallback.
    ///
    /// The library does not exist yet (M4), so the local answer is an empty
    /// page marked `local` rather than the network error (DECISION #21, B3.1).
    pub async fn playlists(&self, query: &str) -> Result<PlaylistPage, AppError> {
        match self.online.playlists(query).await {
            Ok(page) => Ok(page),
            Err(_) => Ok(GroupPage {
                hits: Vec::new(),
                continuation: None,
                local: true,
            }),
        }
    }

    /// Next page of playlists. There is no local fallback: the library answers one
    /// ranked page, not a continuation chain.
    pub async fn more_playlists(
        &self,
        query: &str,
        continuation: &str,
    ) -> Result<PlaylistPage, AppError> {
        self.online.more_playlists(query, continuation).await
    }
}

/// Cache key: the same normalisation the request uses, lowercased so a
/// prefix match does not depend on the user's capitalisation.
fn cache_key(query: &str) -> Option<String> {
    normalise_query(query).map(|query| query.to_lowercase())
}

struct Entry<T> {
    key: String,
    value: T,
    stored: Instant,
}

/// A small bounded LRU-ish cache with a TTL.
///
/// Recency is insertion order: [`Self::store`] moves an existing key to the
/// back, and [`Self::get`] does not. That is enough for search, where the same
/// query is rarely repeated after it has aged out.
struct Cache<T> {
    capacity: usize,
    ttl: Duration,
    entries: Mutex<VecDeque<Entry<T>>>,
}

impl<T: Clone> Cache<T> {
    fn new(capacity: usize, ttl: Duration) -> Self {
        Self {
            capacity,
            ttl,
            entries: Mutex::new(VecDeque::new()),
        }
    }

    fn get(&self, key: &str) -> Option<T> {
        let mut entries = self.lock();
        self.drop_expired(&mut entries);

        entries
            .iter()
            .rev()
            .find(|entry| entry.key == key)
            .map(|entry| entry.value.clone())
    }

    /// The longest stored key that is a strict prefix of `key`.
    fn longest_prefix(&self, key: &str) -> Option<(String, T)> {
        let mut entries = self.lock();
        self.drop_expired(&mut entries);

        entries
            .iter()
            .filter(|entry| key.len() > entry.key.len() && key.starts_with(&entry.key))
            .max_by_key(|entry| entry.key.len())
            .map(|entry| (entry.key.clone(), entry.value.clone()))
    }

    fn store(&self, key: String, value: T) {
        let mut entries = self.lock();
        self.drop_expired(&mut entries);

        if let Some(position) = entries.iter().position(|entry| entry.key == key) {
            entries.remove(position);
        }

        entries.push_back(Entry {
            key,
            value,
            stored: Instant::now(),
        });

        while entries.len() > self.capacity {
            entries.pop_front();
        }
    }

    fn drop_expired(&self, entries: &mut VecDeque<Entry<T>>) {
        let now = Instant::now();
        entries.retain(|entry| now.duration_since(entry.stored) < self.ttl);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Entry<T>>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use crate::error::ErrorSource;
    use crate::streaming::{AlbumHit, ArtistHit, PlaylistHit};
    use crate::test_support::temp_database;

    /// A backend whose network is a switch.
    struct Stub {
        offline: AtomicBool,
        calls: AtomicUsize,
        requests: Mutex<Vec<String>>,
    }

    impl Stub {
        fn online() -> Arc<Self> {
            Arc::new(Self {
                offline: AtomicBool::new(false),
                calls: AtomicUsize::new(0),
                requests: Mutex::new(Vec::new()),
            })
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn record(&self, request: String) {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.requests
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(request);
        }

        fn requests(&self) -> Vec<String> {
            self.requests
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }
    }

    fn offline_error() -> AppError {
        AppError::transient(ErrorSource::Search, "network offline")
    }

    impl SearchBackend for Stub {
        fn suggestions<'a>(
            &'a self,
            _query: &'a str,
        ) -> BoxFuture<'a, Result<Vec<String>, AppError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);

            if self.offline.load(Ordering::SeqCst) {
                Box::pin(async { Err(offline_error()) })
            } else {
                Box::pin(async { Ok(vec!["Call Me Dil — Arijit Singh".to_owned()]) })
            }
        }

        fn all<'a>(&'a self, _query: &'a str) -> BoxFuture<'a, Result<SearchResults, AppError>> {
            Box::pin(async { Err(offline_error()) })
        }

        fn songs<'a>(&'a self, _query: &'a str) -> BoxFuture<'a, Result<SearchPage, AppError>> {
            Box::pin(async { Err(offline_error()) })
        }

        fn more<'a>(
            &'a self,
            _query: &'a str,
            _continuation: &'a str,
        ) -> BoxFuture<'a, Result<SearchPage, AppError>> {
            Box::pin(async { Err(offline_error()) })
        }

        fn albums<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<AlbumPage, AppError>> {
            self.record(format!("albums:{query}:"));
            if self.offline.load(Ordering::SeqCst) {
                Box::pin(async { Err(offline_error()) })
            } else {
                Box::pin(async {
                    Ok(AlbumPage {
                        hits: vec![AlbumHit {
                            browse_id: "MPREb-test".to_owned(),
                            title: "Test Album".to_owned(),
                            artist: Some("Test Artist".to_owned()),
                            year: Some("2024".to_owned()),
                            thumbnail: None,
                            track_count: Some(12),
                        }],
                        continuation: Some("albums-next".to_owned()),
                        local: false,
                    })
                })
            }
        }

        fn more_albums<'a>(
            &'a self,
            query: &'a str,
            continuation: &'a str,
        ) -> BoxFuture<'a, Result<AlbumPage, AppError>> {
            self.record(format!("more_albums:{query}:{continuation}"));
            if self.offline.load(Ordering::SeqCst) {
                Box::pin(async { Err(offline_error()) })
            } else {
                Box::pin(async {
                    Ok(AlbumPage {
                        hits: vec![AlbumHit {
                            browse_id: "MPREb-test-2".to_owned(),
                            title: "Test Album Two".to_owned(),
                            artist: Some("Test Artist".to_owned()),
                            year: Some("2025".to_owned()),
                            thumbnail: None,
                            track_count: Some(10),
                        }],
                        continuation: None,
                        local: false,
                    })
                })
            }
        }

        fn artists<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Result<ArtistPage, AppError>> {
            self.record(format!("artists:{query}:"));
            if self.offline.load(Ordering::SeqCst) {
                Box::pin(async { Err(offline_error()) })
            } else {
                Box::pin(async {
                    Ok(ArtistPage {
                        hits: vec![ArtistHit {
                            browse_id: "UCtest".to_owned(),
                            name: "Test Artist".to_owned(),
                            subscribers: Some("1M subscribers".to_owned()),
                            thumbnail: None,
                        }],
                        continuation: Some("artists-next".to_owned()),
                        local: false,
                    })
                })
            }
        }

        fn more_artists<'a>(
            &'a self,
            query: &'a str,
            continuation: &'a str,
        ) -> BoxFuture<'a, Result<ArtistPage, AppError>> {
            self.record(format!("more_artists:{query}:{continuation}"));
            if self.offline.load(Ordering::SeqCst) {
                Box::pin(async { Err(offline_error()) })
            } else {
                Box::pin(async {
                    Ok(ArtistPage {
                        hits: vec![ArtistHit {
                            browse_id: "UCtest2".to_owned(),
                            name: "Second Artist".to_owned(),
                            subscribers: None,
                            thumbnail: None,
                        }],
                        continuation: None,
                        local: false,
                    })
                })
            }
        }

        fn playlists<'a>(
            &'a self,
            query: &'a str,
        ) -> BoxFuture<'a, Result<PlaylistPage, AppError>> {
            self.record(format!("playlists:{query}:"));
            if self.offline.load(Ordering::SeqCst) {
                Box::pin(async { Err(offline_error()) })
            } else {
                Box::pin(async {
                    Ok(PlaylistPage {
                        hits: vec![PlaylistHit {
                            browse_id: "PLtest".to_owned(),
                            title: "Test Playlist".to_owned(),
                            author: Some("Test Artist".to_owned()),
                            description: None,
                            track_count: Some(9),
                            thumbnail: None,
                            owned: false,
                        }],
                        continuation: Some("playlists-next".to_owned()),
                        local: false,
                    })
                })
            }
        }

        fn more_playlists<'a>(
            &'a self,
            query: &'a str,
            continuation: &'a str,
        ) -> BoxFuture<'a, Result<PlaylistPage, AppError>> {
            self.record(format!("more_playlists:{query}:{continuation}"));
            if self.offline.load(Ordering::SeqCst) {
                Box::pin(async { Err(offline_error()) })
            } else {
                Box::pin(async {
                    Ok(PlaylistPage {
                        hits: vec![PlaylistHit {
                            browse_id: "PLtest2".to_owned(),
                            title: "Second Playlist".to_owned(),
                            author: Some("Test Artist".to_owned()),
                            description: None,
                            track_count: Some(7),
                            thumbnail: None,
                            owned: false,
                        }],
                        continuation: None,
                        local: false,
                    })
                })
            }
        }
    }

    async fn insert(db: &Database, id: &str, title: &str, artist: &str) {
        insert_with_album(db, id, title, artist, None).await;
    }

    async fn insert_with_album(
        db: &Database,
        id: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
    ) {
        sqlx::query(
            "INSERT INTO tracks \
             (id, title, artist, album, duration_ms, video_id, source, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 210000, ?5, 'ytm', 0, 0)",
        )
        .bind(id)
        .bind(title)
        .bind(artist)
        .bind(album)
        .bind(id.trim_start_matches("yt:"))
        .execute(db.writer())
        .await
        .expect("insert track");
    }

    #[tokio::test]
    async fn the_library_answers_when_the_network_fails() {
        let db = temp_database().await;
        insert(&db, "yt:dil", "Call Me Dil", "Arijit Singh").await;

        let service = SearchService::new(Stub::online(), db);
        let results = service.all("dil").await.expect("the library answers");

        assert!(results.local, "the UI must be able to label offline results");
        assert_eq!(results.songs.len(), 1);
        assert_eq!(results.songs[0].id, "yt:dil");
        assert!(results.albums.is_empty());
        assert_eq!(results.artists.len(), 1);
        assert_eq!(results.artists[0].name, "Arijit Singh");
        assert!(results.playlists.is_empty());
        assert_eq!(results.continuation, None);
    }

    #[tokio::test]
    async fn songs_falls_back_like_the_full_search() {
        let db = temp_database().await;
        insert(&db, "yt:dil", "Call Me Dil", "Arijit Singh").await;

        let service = SearchService::new(Stub::online(), db);
        let page = service.songs("arijit").await.expect("the library answers");

        assert!(page.local);
        assert_eq!(page.hits.len(), 1);
        assert_eq!(page.continuation, None);
    }

    #[tokio::test]
    async fn network_group_pages_win_and_carry_continuations() {
        let service = SearchService::new(Stub::online(), temp_database().await);

        let albums = service.albums("dil").await.expect("network albums");
        assert!(!albums.local);
        assert_eq!(albums.hits[0].browse_id, "MPREb-test");
        assert_eq!(albums.continuation.as_deref(), Some("albums-next"));

        let artists = service.artists("dil").await.expect("network artists");
        assert!(!artists.local);
        assert_eq!(artists.hits[0].browse_id, "UCtest");
        assert_eq!(artists.continuation.as_deref(), Some("artists-next"));

        let playlists = service.playlists("dil").await.expect("network playlists");
        assert!(!playlists.local);
        assert_eq!(playlists.hits[0].browse_id, "PLtest");
        assert_eq!(playlists.continuation.as_deref(), Some("playlists-next"));
    }

    #[tokio::test]
    async fn group_continuations_delegate_query_and_token() {
        let backend = Stub::online();
        let service = SearchService::new(
            Arc::clone(&backend) as Arc<dyn SearchBackend>,
            temp_database().await,
        );

        let albums = service
            .more_albums("dil", "albums-next")
            .await
            .expect("album page two");
        assert_eq!(albums.hits[0].browse_id, "MPREb-test-2");
        assert_eq!(albums.continuation, None);
        assert!(!albums.local);

        let artists = service
            .more_artists("dil", "artists-next")
            .await
            .expect("artist page two");
        assert_eq!(artists.hits[0].browse_id, "UCtest2");
        assert_eq!(artists.continuation, None);
        assert!(!artists.local);

        let playlists = service
            .more_playlists("dil", "playlists-next")
            .await
            .expect("playlist page two");
        assert_eq!(playlists.hits[0].browse_id, "PLtest2");
        assert_eq!(playlists.continuation, None);
        assert!(!playlists.local);

        assert_eq!(
            backend.requests(),
            vec![
                "more_albums:dil:albums-next".to_owned(),
                "more_artists:dil:artists-next".to_owned(),
                "more_playlists:dil:playlists-next".to_owned(),
            ]
        );
    }

    #[tokio::test]
    async fn albums_and_artists_fall_back_to_the_library() {
        let db = temp_database().await;
        insert_with_album(&db, "yt:a", "Kesariya", "Arijit Singh", Some("Brahmastra")).await;
        insert_with_album(&db, "yt:b", "Tum Hi Ho", "Arijit Singh", Some("Brahmastra")).await;

        let backend = Stub::online();
        backend.offline.store(true, Ordering::SeqCst);
        let service = SearchService::new(Arc::clone(&backend) as Arc<dyn SearchBackend>, db);

        let albums = service.albums("arijit").await.expect("local albums");
        assert!(albums.local);
        assert_eq!(albums.continuation, None);
        assert_eq!(albums.hits.len(), 1);
        assert_eq!(albums.hits[0].browse_id, "local:album:Brahmastra");
        assert_eq!(albums.hits[0].track_count, Some(2));

        let artists = service.artists("arijit").await.expect("local artists");
        assert!(artists.local);
        assert_eq!(artists.continuation, None);
        assert_eq!(artists.hits.len(), 1);
        assert_eq!(artists.hits[0].browse_id, "local:artist:Arijit Singh");
    }

    #[tokio::test]
    async fn empty_library_keeps_group_network_errors() {
        let backend = Stub::online();
        backend.offline.store(true, Ordering::SeqCst);
        let service = SearchService::new(
            Arc::clone(&backend) as Arc<dyn SearchBackend>,
            temp_database().await,
        );

        let album_error = service.albums("dil").await.expect_err("no local albums");
        assert!(album_error.is_transient());
        assert!(album_error.to_string().contains("network offline"));

        let artist_error = service.artists("dil").await.expect_err("no local artists");
        assert!(artist_error.is_transient());
        assert!(artist_error.to_string().contains("network offline"));
    }

    #[tokio::test]
    async fn playlists_fall_back_to_an_empty_local_group() {
        let db = temp_database().await;
        insert(&db, "yt:dil", "Call Me Dil", "Arijit Singh").await;

        let backend = Stub::online();
        backend.offline.store(true, Ordering::SeqCst);
        let service = SearchService::new(Arc::clone(&backend) as Arc<dyn SearchBackend>, db);

        let page = service.playlists("dil").await.expect("empty local playlists");
        assert!(page.local);
        assert!(page.hits.is_empty());
        assert_eq!(page.continuation, None);
    }

    #[tokio::test]
    async fn the_full_fallback_includes_local_groups() {
        let db = temp_database().await;
        insert_with_album(&db, "yt:dil", "Call Me Dil", "Arijit Singh", Some("Dil Album")).await;

        let service = SearchService::new(Stub::online(), db);
        let results = service.all("dil").await.expect("local groups answer");

        assert!(results.local);
        assert_eq!(results.songs.len(), 1);
        assert_eq!(results.albums.len(), 1);
        assert_eq!(results.albums[0].browse_id, "local:album:Dil Album");
        assert_eq!(results.artists.len(), 1);
        assert_eq!(results.artists[0].browse_id, "local:artist:Arijit Singh");
        assert!(results.playlists.is_empty());
    }

    #[tokio::test]
    async fn an_empty_library_keeps_the_network_error() {
        let service = SearchService::new(Stub::online(), temp_database().await);
        let error = service.all("dil").await.expect_err("nothing local to show");

        assert!(error.is_transient());
        assert!(error.to_string().contains("network offline"));
    }

    #[tokio::test]
    async fn the_local_paint_never_touches_the_network() {
        let db = temp_database().await;
        insert(&db, "yt:dil", "Call Me Dil", "Arijit Singh").await;

        let backend = Stub::online();
        let service = SearchService::new(Arc::clone(&backend) as Arc<dyn SearchBackend>, db);

        let hits = service.local("dil").await.expect("local search");
        assert_eq!(hits.len(), 1);
        assert_eq!(backend.calls(), 0);
    }

    #[tokio::test]
    async fn an_exact_query_is_cached() {
        let backend = Stub::online();
        let service = SearchService::new(
            Arc::clone(&backend) as Arc<dyn SearchBackend>,
            temp_database().await,
        );

        let first = service.suggestions("call").await.expect("first");
        let second = service.suggestions("  CALL  ").await.expect("cached");

        assert_eq!(first, second);
        assert_eq!(backend.calls(), 1, "the second spelling came from the cache");
    }

    #[tokio::test]
    async fn a_stale_prefix_answers_while_the_network_is_down() {
        let backend = Stub::online();
        let service = SearchService::new(
            Arc::clone(&backend) as Arc<dyn SearchBackend>,
            temp_database().await,
        );

        service.suggestions("call").await.expect("prime the cache");
        assert_eq!(backend.calls(), 1);

        backend.offline.store(true, Ordering::SeqCst);
        let stale = service.suggestions("call me").await.expect("stale prefix");

        assert_eq!(stale.len(), 1);
        assert_eq!(backend.calls(), 2, "the longer query was still attempted");
    }

    #[tokio::test]
    async fn a_prefix_is_not_served_for_an_unrelated_query() {
        let backend = Stub::online();
        let service = SearchService::new(
            Arc::clone(&backend) as Arc<dyn SearchBackend>,
            temp_database().await,
        );

        service.suggestions("call").await.expect("prime the cache");
        backend.offline.store(true, Ordering::SeqCst);

        assert!(service.suggestions("arijit").await.is_err());
    }

    #[tokio::test]
    async fn cached_answers_name_the_prefix_they_came_from() {
        let backend = Stub::online();
        let service = SearchService::new(
            Arc::clone(&backend) as Arc<dyn SearchBackend>,
            temp_database().await,
        );

        service.suggestions("call").await.expect("prime the cache");

        let (prefix, items) = service
            .cached_suggestions("call me")
            .expect("a prefix is cached");

        assert_eq!(prefix, "call");
        assert_eq!(items.len(), 1);
    }
}
