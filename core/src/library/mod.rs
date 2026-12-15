//! Library, playlists, queue persistence (DECISION #30, B5) and the
//! account-status importers (`imports`). All local features work in
//! guest mode; imports sit behind their own account status and never
//! break the local library.

pub mod google;
pub mod imports;
pub mod keyless;
pub mod model;
pub mod store;

pub use imports::{
    get_account, import_tracks, list_accounts, upsert_account, AccountKind, AccountRecord,
    AccountStatus, AppleProvider, ImportCredentials, ImportError, ImportReport, ImportSource,
    ImportTarget, ImportedCandidate, JellyfinProvider, SpotifyProvider, SubsonicProvider,
    TidalProvider, YtmImportProvider,
};
pub use keyless::{
    AppleImportProvider, SpotifyEmbedProvider, YtmLibraryImport,
};
pub use google::{
    authorization_url, GoogleOAuthClient, GoogleOAuthConfig, GoogleTokenResponse, LoopbackListener,
};
pub use model::{LibraryTrack, Playlist, PlaylistEntry, RecentPlay, ScrobbleEvent};
pub use store::{
    add_to_playlist, create_playlist, delete_playlist, get_track, is_liked, liked_playlist_id,
    list_liked, list_playlists, list_recent, load_queue_snapshot, mark_scrobbles_dispatched,
    pending_scrobbles, playlist_tracks, record_play, remove_from_playlist, save_queue_snapshot,
    set_liked, update_playlist, upsert_track, LibraryService,
};
