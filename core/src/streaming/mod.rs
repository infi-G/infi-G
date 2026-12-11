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
pub mod ytdlp;

use std::sync::Arc;

use crate::error::AppError;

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
pub use ytdlp::YtDlpSource;

/// The production chain: InnerTube clients first, the optional yt-dlp sidecar
/// last (DECISION #15). A missing tool simply leaves the chain as it was.
pub async fn default_sources() -> Result<Vec<Arc<dyn StreamSource>>, AppError> {
    let mut sources: Vec<Arc<dyn StreamSource>> = Vec::new();

    // Test-only: the DECISION #15 live check needs the sidecar alone. Only the
    // `test-knob` feature exposes this switch; a production build cannot.
    #[cfg(feature = "test-knob")]
    let sidecar_only = std::env::var_os("INFI_G_TEST_YTDLP_ONLY").is_some();
    #[cfg(not(feature = "test-knob"))]
    let sidecar_only = false;

    if !sidecar_only {
        sources.extend(InnertubeSource::sources().await?);
    }
    if let Some(ytdlp) = YtDlpSource::discover().await {
        sources.push(Arc::new(ytdlp));
    }
    Ok(sources)
}
