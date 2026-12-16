//! Library, playlists, queue persistence (DECISION #30, B5) and the
//! account-status importers (`imports`). All local features work in
//! guest mode; imports sit behind their own account status and never
//! break the local library.

// Manual-login surface used only by the `youtube_login` example:
// compiled only in test-knob builds (DECISION #32 demotion).
#[cfg(feature = "test-knob")]
pub mod google;
pub mod imports;
// Keyless import paths are unit-tested but not dispatched yet: wiring
// waits on the #30 follow-up (Spotify embed token-fetch revert).
#[allow(dead_code)]
pub mod keyless;
pub mod model;
pub mod store;

pub use imports::{
    AccountKind, AccountRecord, AccountStatus, AppleProvider, ImportCredentials, ImportReport,
    ImportTarget, JellyfinProvider, SpotifyProvider, SubsonicProvider, TidalProvider,
    YtmImportProvider,
};
pub use model::{LibraryTrack, Playlist, PlaylistEntry, RecentPlay};
