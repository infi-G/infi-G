//! infi-G core.
//!
//! Everything platform independent lives here: error classification, quality
//! tiers, logging, and the SQLite-backed library. Hosts talk to this crate
//! only through the composition root [`Core`] (DECISION #32) and the
//! JSON-over-C-ABI adapter in `ffi` — the facade is the only public entry
//! point. Every other module is `pub(crate)`; the root re-exports below
//! are the frozen plain-data types (see `docs/FACADE-INVENTORY.md`).
//!
//! Spec sources: `10 Final Summary`, `8 Backend Local Storage Rules`,
//! `7 Design UI`, `MCPs & Skills`. Codename in the notes is "Nanobeats"; this
//! project is infi-G.

// Modules are demoted to `pub(crate)` (DECISION #32): items keep their
// in-crate `pub` visibility but are unreachable from outside except
// through the root re-exports of frozen types below. The crate-level
// allow records that this is deliberate, not lint debt. `playback` and
// `library` additionally open under the `test-knob` feature so the
// process-isolated integration tests (and the manual `youtube_login`
// example) keep working in test builds only — no production build
// enables the feature, and the demoted surface is what ships.
#![allow(unreachable_pub)]

pub(crate) mod db;
pub(crate) mod error;
pub mod facade;
pub(crate) mod ffi;
pub(crate) mod downloads;
#[cfg(feature = "test-knob")]
pub mod library;
#[cfg(not(feature = "test-knob"))]
pub(crate) mod library;
pub(crate) mod logging;
pub(crate) mod lyrics;
pub(crate) mod metadata;
pub(crate) mod scrobble;
pub(crate) mod settings;
#[cfg(feature = "test-knob")]
pub mod playback;
#[cfg(not(feature = "test-knob"))]
pub(crate) mod playback;
pub(crate) mod quality;
pub(crate) mod streaming;

#[cfg(test)]
mod test_support;

// Frozen public surface (DECISION #32): the error envelope, `Core`, and
// plain-data types only — no service, provider, source or handle types.
pub use error::{with_retry, AppError, AuthAction, ErrorSource};
pub use facade::{Core, CoreConfig, CoreEvent, EVENT_CAPACITY};
pub use lyrics::{
    Lyrics, LyricsCacheEntry, LyricsCacheLookup, LyricsCandidate, LyricsGranularity, LyricsLine,
    LyricsOutcome, LyricsProvenance, LyricsQuery, LyricsSyllable, LyricsWord, ScoreBreakdown,
};
pub use metadata::{
    ArtworkEntry, MetadataFields, MetadataQuery, MetadataRecord, MusicBrainzIds,
};
pub use library::{
    AccountKind, AccountRecord, AccountStatus, ImportCredentials, ImportReport, ImportTarget,
    LibraryTrack, Playlist, PlaylistEntry, RecentPlay,
};
pub use downloads::{DownloadFormat, DownloadJob, DownloadRequest, DownloadSource, DownloadStatus};
pub use scrobble::ScrobbleReport;
pub use settings::{AudioQuality, CrashReport, Settings};
pub use playback::{
    Advance, AudioPreset, AudioSettings, ChannelFormat, PlaybackState, PlayerEvent, Previous,
    QueueItem, QueueSnapshot, RepeatMode,
};
pub use quality::{AnimationLevel, ImageQuality, QualityConfig, QualityTier};
pub use streaming::{
    AlbumHit, AlbumPage, ArtistHit, ArtistPage, BrowseKind, BrowseResult, CachedStream,
    HealthReport, OverallState, PlaylistHit, PlaylistPage, SearchHit, SearchPage, SearchResults,
    Shelf, ShelfFeed, ShelfItem, SourceHealth, StreamUrl,
};

/// Test-only engine surface for the process-isolated integration tests
/// (`core/tests/`): behind `test-knob`, never in production builds.
#[cfg(feature = "test-knob")]
pub use playback::{Decoded, DecodedStream, StreamRefresher};
#[cfg(feature = "test-knob")]
pub use streaming::force_opus_for_tests;

/// Project identifier: crate name, log file (`infi-g.log`), URLs.
pub const APP_NAME: &str = "infi-G";

/// Name shown in window titles, tray tooltips and About.
pub const APP_DISPLAY_NAME: &str = "Infi-G";

/// Core version, surfaced in Settings → About and `device-info.txt`.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
