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

pub mod browse;
pub mod cache;
pub mod health;
pub mod innertube;
pub mod ios;
pub mod saavn;
pub mod refresher;
pub mod resolve;
pub mod search;
pub mod search_service;
pub mod soundcloud;
pub mod ytdlp;

use std::sync::Arc;

use crate::error::AppError;

pub use browse::{
    cache_expiry, freshness, parse_locale_tag, system_locale_from_env, BrowseKind, BrowseRequest,
    BrowseResult, BrowseService, MusicBrowse, Shelf, ShelfFeed, ShelfItem, ShelfItemKind,
    ShelfKind, SystemLocale, UNKNOWN_REGION, CHARTS_FRESH_SECS, CHARTS_USABLE_SECS, HOME_FRESH_SECS,
    HOME_USABLE_SECS, MAX_PAGES_PER_CALL, MOODS_FRESH_SECS, MOODS_USABLE_SECS,
};
pub use cache::{CachedStream, StreamCache, CACHE_TTL_SECS, MAX_CACHE_TTL_SECS};
pub use health::{
    run_once, HealthReport, HealthSchedule, OverallState, SourceHealth, SourceResult,
    YtdlpHealth, CANARY, HEALTH_TARGET, STALE_AFTER_DAYS, TRACKS,
};
pub use innertube::InnertubeSource;
pub use ios::IosSource;
pub use saavn::SaavnSource;
pub use soundcloud::SoundCloudSource;
pub use resolve::{
    geo_blocked, is_missing_format, no_aac_format, now_unix, unavailable, BoxFuture, Client,
    ResolveChain, StreamSource, StreamUrl, NO_FORMAT_MARKER,
};
#[cfg(feature = "test-knob")]
pub use resolve::force_opus_for_tests;
pub use refresher::{ChainRefresher, REFRESH_TIMEOUT};
pub use search::{
    AlbumHit, AlbumPage, ArtistHit, ArtistPage, MusicSearch, PlaylistHit, PlaylistPage,
    SearchHit, SearchPage, SearchResults,
};
pub use search_service::{ItunesSearchSource, MetadataCandidate, SearchBackend, SearchService};
pub use ytdlp::YtDlpSource;

/// The production chain: InnerTube clients first, the optional yt-dlp sidecar
/// last (DECISION #15). A missing tool simply leaves the chain as it was.
pub async fn default_sources() -> Result<Vec<Arc<dyn StreamSource>>, AppError> {
    Ok(default_sources_with_ytdlp().await?.0)
}

/// The same chain plus the discovered sidecar (DECISION #19): the health check
/// needs its version without discovering the tool a second time. `None` means
/// the tool is not installed; `Some` with an unreadable version still counts as
/// present.
pub async fn default_sources_with_ytdlp(
) -> Result<(Vec<Arc<dyn StreamSource>>, Option<Arc<YtDlpSource>>), AppError> {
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

    let mut ytdlp: Option<Arc<YtDlpSource>> = None;
    if let Some(discovered) = YtDlpSource::discover().await {
        let discovered = Arc::new(discovered);
        sources.push(discovered.clone());
        ytdlp = Some(discovered);
    }

    // Additive sources (DECISION #31 follow-up): appended after the
    // default chain, **default off**, each behind its own env gate.
    // Default behaviour is unchanged unless the user opts in.
    if std::env::var_os("INFI_G_SOUNDSCLOUD").is_some_and(|value| value == "1") {
        sources.push(Arc::new(SoundCloudSource::new()));
    }
    if std::env::var_os("INFI_G_IOS_CLIENT").is_some_and(|value| value == "1") {
        sources.push(Arc::new(IosSource::new()));
    }
    // JioSaavn: appended by default when enabled; FIRST puts it at
    // the head of the chain (owner-conditional rule measured
    // 2026-12-15: Saavn 320kbps ladder vs ~132kbps average best
    // audio on YouTube for the same songs; lossless route 404s).
    let saavn_first = std::env::var_os("INFI_G_JIOSAAVN_FIRST").is_some_and(|value| value == "1");
    let saavn_on = saavn_first
        || std::env::var_os("INFI_G_JIOSAAVN").is_some_and(|value| value == "1");
    if saavn_on {
        let saavn = Arc::new(SaavnSource::new());
        if saavn_first {
            sources.insert(0, saavn);
        } else {
            sources.push(saavn);
        }
    }
    Ok((sources, ytdlp))
}
