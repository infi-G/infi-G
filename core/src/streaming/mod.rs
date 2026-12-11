//! Streaming: resolve a track id to a playable URL.
//!
//! Spec: `1 Streaming Playback (Multi-Source Fallback)`.
//!
//! Layout mirrors the spec's pipeline:
//!
//! - [`cache`] — the SQLite `stream_cache` (4 h TTL, 403 invalidation).
//! - [`resolve`] — client selection and the fallback chain
//!   (`WEB_REMIX` → `ANDROID_VR` → `yt-dlp`).
//! - [`search`] — YouTube Music search: suggestions, song pages, the mapping
//!   onto [`search::SearchHit`].
//! - [`search_service`] — the search chain: network first, local FTS on
//!   failure, prefix cache.
//!
//! Concrete network clients implement [`StreamSource`] and are injected into a
//! [`ResolveChain`]; nothing here opens a socket on its own.

pub mod cache;
pub mod innertube;
pub mod refresher;
pub mod resolve;
pub mod search;
pub mod search_service;

pub use cache::{CachedStream, StreamCache, CACHE_TTL_SECS, MAX_CACHE_TTL_SECS};
pub use innertube::InnertubeSource;
pub use resolve::{
    geo_blocked, is_missing_format, no_aac_format, now_unix, unavailable, BoxFuture, Client,
    ResolveChain, StreamSource, StreamUrl, NO_FORMAT_MARKER,
};
#[cfg(feature = "test-knob")]
pub use resolve::force_opus_for_tests;
pub use refresher::{ChainRefresher, REFRESH_TIMEOUT};
pub use search::{
    AlbumHit, ArtistHit, MusicSearch, PlaylistHit, SearchHit, SearchPage, SearchResults,
};
pub use search_service::{SearchBackend, SearchService};
