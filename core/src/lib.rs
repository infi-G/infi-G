//! infi-G core.
//!
//! Everything platform independent lives here: error classification, quality
//! tiers, logging, and the SQLite-backed library. The Compose Multiplatform UI
//! talks to this crate through UniFFI (sync calls) and a local event channel
//! (async playback events).
//!
//! Spec sources: `10 Final Summary`, `8 Backend Local Storage Rules`,
//! `7 Design UI`, `MCPs & Skills`. Codename in the notes is "Nanobeats"; this
//! project is infi-G.

pub mod db;
pub mod error;
pub mod facade;
pub mod ffi;
pub mod downloads;
pub mod library;
pub mod logging;
pub mod lyrics;
pub mod metadata;
pub mod scrobble;
pub mod settings;
pub mod playback;
pub mod quality;
pub mod streaming;

#[cfg(test)]
mod test_support;

pub use error::{with_retry, AppError, AuthAction, ErrorSource};
pub use lyrics::{
    Lyrics, LyricsCacheEntry, LyricsCacheLookup, LyricsCandidate, LyricsGranularity, LyricsLine,
    LyricsOutcome, LyricsProvider, LyricsProvenance, LyricsQuery, LyricsService, LyricsSyllable,
    LyricsWord, ScoreBreakdown,
};
pub use metadata::{
    ArtworkEntry, MetadataFields, MetadataProvider, MetadataQuery, MetadataRecord,
    MetadataService, MusicBrainzIds,
};
pub use library::{
    AccountKind, AccountStatus, ImportCredentials, ImportTarget, LibraryService, LibraryTrack,
    Playlist,
};
pub use downloads::{DownloadFormat, DownloadJob, DownloadRequest, DownloadService, DownloadSource, DownloadStatus};
pub use facade::{Core, CoreConfig, CoreEvent, EVENT_CAPACITY};
pub use scrobble::{ListenBrainzClient, ScrobbleReport};
pub use settings::{load_settings, save_settings, AudioQuality, CrashReport, Settings};
pub use playback::{
    Advance, AudioPreset, AudioSettings, ChannelFormat, DecodedStream, PlaybackState, Player,
    PlayerEvent, Previous, Queue, QueueItem, QueueSnapshot, RepeatMode, StreamRefresher,
};
pub use quality::{AnimationLevel, ImageQuality, QualityConfig, QualityTier};
pub use streaming::{
    AlbumHit, ArtistHit, CachedStream, ChainRefresher, Client, MusicSearch, PlaylistHit,
    ResolveChain, SearchHit, SearchPage, SearchResults, StreamCache, StreamSource, StreamUrl,
};


/// Project identifier: crate name, log file (`infi-g.log`), URLs.
pub const APP_NAME: &str = "infi-G";

/// Name shown in window titles, tray tooltips and About.
pub const APP_DISPLAY_NAME: &str = "Infi-G";

/// Core version, surfaced in Settings → About and `device-info.txt`.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
