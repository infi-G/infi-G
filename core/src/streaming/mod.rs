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
pub mod direct;
pub mod saavn;
pub mod refresher;
pub mod resolve;
pub mod search;
pub mod search_service;
pub mod soundcloud;
pub mod ytdlp;

use std::sync::Arc;

use crate::error::AppError;

/// Riff 0.8.2 chunked fallback: a copy of `url` with `range=<start>-<end>`
/// set in the query string. Used when a ranged request is refused with 403.
pub(crate) fn with_range_query(url: &str, range: &str) -> Option<String> {
    let mut parsed = reqwest::Url::parse(url).ok()?;
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(key, _)| key != "range")
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    {
        let mut query = parsed.query_pairs_mut();
        query.clear();
        query.extend_pairs(pairs);
        query.append_pair("range", range);
    }
    Some(parsed.to_string())
}

pub use browse::{
    BrowseKind, BrowseResult, BrowseService, Shelf, ShelfFeed, ShelfItem, };
pub use cache::{CachedStream, StreamCache};
pub use health::{
    HealthReport, OverallState, SourceHealth, };
pub use innertube::InnertubeSource;
pub use direct::DirectYtSource;
pub use saavn::SaavnSource;
pub use soundcloud::SoundCloudSource;
pub use resolve::{
    now_unix, BoxFuture, ResolveChain, StreamSource, StreamUrl, };
#[cfg(feature = "test-knob")]
#[allow(unused_imports)] // test-knob live-proof entry point (DECISION #16)
pub use resolve::force_opus_for_tests;
pub use refresher::{ChainRefresher};
pub use search::{
    AlbumDetail, AlbumHit, AlbumPage, ArtistDetail, ArtistHit, ArtistPage, PlaylistDetail,
    PlaylistHit, PlaylistPage, SearchHit, SearchPage, SearchResults,
};
pub use search_service::{SearchService};
pub use ytdlp::YtDlpSource;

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
        // Riff 0.8.2 order: the direct InnerTube chain (VISIONOS →
        // ANDROID_VR → TV embedded) verifies each stream URL before it is
        // returned. Put it first so the bot-walled WEB_REMIX client cannot
        // stop resolution.
        sources.push(Arc::new(DirectYtSource::new()));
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

const VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const ANDROID_VR_UA: &str = "com.google.android.apps.youtube.vr.oculus/1.61.48 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip";
const TV_UA: &str = "Mozilla/5.0 (SMART-TV; LINUX; Tizen 6.5) AppleWebKit/537.36 (KHTML, like Gecko) 85.0.4183.93/6.5 TV Safari/537.36";
const ANDROID_UA: &str = "com.google.android.youtube/19.44.38 (Linux; U; Android 14; en_US; sdk_gphone64_x86_64 Build/UE1A.230829.036) gzip";
const ANDROID_TESTSUITE_UA: &str = "com.google.android.youtube/1.9 (Linux; U; Android 11; en_US) gzip";
const WEB_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const IOS_UA: &str = "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";

/// Riff 0.8.2 `getUa`: googlevideo URLs carry a `c` query parameter naming
/// the client that signed them, and playback has to send the matching
/// User-Agent or the CDN may refuse range requests.
pub(crate) fn googlevideo_user_agent(url: &str) -> &'static str {
    let c = reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| {
            parsed
                .query_pairs()
                .find(|(key, _)| key == "c")
                .map(|(_, value)| value.to_ascii_uppercase())
        })
        .unwrap_or_default();

    if c == "VISIONOS" {
        VISIONOS_UA
    } else if c == "ANDROID_VR" {
        ANDROID_VR_UA
    } else if c.starts_with("TVHTML5") {
        TV_UA
    } else if c == "ANDROID_TESTSUITE" {
        ANDROID_TESTSUITE_UA
    } else if c.starts_with("ANDROID") {
        ANDROID_UA
    } else if c == "IOS" {
        IOS_UA
    } else if matches!(c.as_str(), "WEB" | "WEB_REMIX" | "MWEB") {
        WEB_UA
    } else {
        VISIONOS_UA
    }
}

/// User-Agent for a playback request: the Riff `getUa` mapping for
/// googlevideo URLs, and the web identity for everything else.
pub(crate) fn stream_user_agent(url: &str) -> &'static str {
    let is_googlevideo = reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|host| host == "googlevideo.com" || host.ends_with(".googlevideo.com"));
    if is_googlevideo {
        googlevideo_user_agent(url)
    } else {
        WEB_UA
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent_for(c: &str) -> &'static str {
        googlevideo_user_agent(&format!(
            "https://rr1---sn.googlevideo.com/videoplayback?c={c}&itag=140"
        ))
    }

    #[test]
    fn googlevideo_user_agent_maps_c_param_like_riff() {
        assert_eq!(agent_for("VISIONOS"), VISIONOS_UA);
        assert_eq!(agent_for("ANDROID_VR"), ANDROID_VR_UA);
        assert_eq!(agent_for("TVHTML5"), TV_UA);
        assert_eq!(agent_for("TVHTML5_SIMPLY_EMBEDDED_PLAYER"), TV_UA);
        assert_eq!(agent_for("ANDROID"), ANDROID_UA);
        assert_eq!(agent_for("ANDROID_TESTSUITE"), ANDROID_TESTSUITE_UA);
        assert_eq!(agent_for("IOS"), IOS_UA);
        assert_eq!(agent_for("WEB"), WEB_UA);
        assert_eq!(agent_for("WEB_REMIX"), WEB_UA);
        assert_eq!(agent_for("MWEB"), WEB_UA);
        assert_eq!(agent_for("UNKNOWN"), VISIONOS_UA);
        assert_eq!(agent_for(""), VISIONOS_UA);
    }

    #[test]
    fn non_googlevideo_playback_uses_the_web_agent() {
        assert_eq!(stream_user_agent("http://127.0.0.1:8080/audio"), WEB_UA);
        assert_eq!(
            stream_user_agent("https://rr1---sn.googlevideo.com/videoplayback?c=ANDROID_VR"),
            ANDROID_VR_UA
        );
    }
}
