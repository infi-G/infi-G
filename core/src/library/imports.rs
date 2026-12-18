//! Account-status imports (DECISION #30, B5): Spotify, YouTube Music,
//! Subsonic and Jellyfin adapters behind one trait; Apple Music and
//! Tidal are recorded unavailable in this slice (they need a
//! registered developer app / MusicKit key that does not exist) and
//! report `not_configured`. Research: `docs/API_DECISIONS.md`
//! "Import providers research".
//!
//! Credentials are passed per call and are **never stored or logged**:
//! the `accounts` row records kind, status, capabilities and
//! last-sync only.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;

use crate::db::Database;
use crate::error::{AppError, ErrorSource};
use crate::library::model::LibraryTrack;
use crate::library::store::{add_to_playlist, create_playlist, upsert_track};
use crate::lyrics::providers::{http_client, DEFAULT_RETRY_AFTER_SECS};
use crate::streaming::BoxFuture;

/// Account kinds, in `accounts.kind` spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    Spotify,
    Ytm,
    Apple,
    Tidal,
    Subsonic,
    Jellyfin,
}

impl AccountKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AccountKind::Spotify => "spotify",
            AccountKind::Ytm => "ytm",
            AccountKind::Apple => "apple",
            AccountKind::Tidal => "tidal",
            AccountKind::Subsonic => "subsonic",
            AccountKind::Jellyfin => "jellyfin",
        }
    }

    pub fn from_str_name(name: &str) -> Option<Self> {
        match name {
            "spotify" => Some(AccountKind::Spotify),
            "ytm" => Some(AccountKind::Ytm),
            "apple" => Some(AccountKind::Apple),
            "tidal" => Some(AccountKind::Tidal),
            "subsonic" => Some(AccountKind::Subsonic),
            "jellyfin" => Some(AccountKind::Jellyfin),
            _ => None,
        }
    }

    pub const ALL: [AccountKind; 6] = [
        AccountKind::Spotify,
        AccountKind::Ytm,
        AccountKind::Apple,
        AccountKind::Tidal,
        AccountKind::Subsonic,
        AccountKind::Jellyfin,
    ];
}

/// Stored account status (the `accounts.status` text).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    NotConfigured,
    Connected,
    Failed,
}

impl AccountStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            AccountStatus::NotConfigured => "not_configured",
            AccountStatus::Connected => "connected",
            AccountStatus::Failed => "failed",
        }
    }

    pub fn from_str_name(name: &str) -> Self {
        match name {
            "connected" => AccountStatus::Connected,
            "failed" => AccountStatus::Failed,
            _ => AccountStatus::NotConfigured,
        }
    }
}

/// One stored account row (no secrets in it, by design).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountRecord {
    pub kind: String,
    pub status: AccountStatus,
    pub capabilities: Vec<String>,
    pub last_sync_at: Option<i64>,
    pub created_at: i64,
}

fn storage_error(context: &str, error: sqlx::Error) -> AppError {
    AppError::permanent(ErrorSource::Storage, format!("{context}: {error}"), None)
}

/// Record an account's status. `auth_json_encrypted` is always the
/// empty object in this slice: secrets are never persisted here.
pub async fn upsert_account(
    db: &Database,
    kind: AccountKind,
    status: AccountStatus,
    capabilities: &[String],
    now: i64,
    synced: bool,
) -> Result<(), AppError> {
    let capabilities_json = serde_json::to_string(&capabilities.to_vec()).unwrap_or_else(|_| "[]".to_owned());
    sqlx::query(
        "INSERT INTO accounts (kind, status, auth_json_encrypted, capabilities, last_sync_at, created_at) \
         VALUES (?1, ?2, '{}', ?3, ?4, ?5) \
         ON CONFLICT(kind) DO UPDATE SET \
             status = excluded.status, \
             capabilities = excluded.capabilities, \
             last_sync_at = COALESCE(excluded.last_sync_at, accounts.last_sync_at)",
    )
    .bind(kind.as_str())
    .bind(status.as_str())
    .bind(capabilities_json)
    .bind(synced.then_some(now))
    .bind(now)
    .execute(db.writer())
    .await
    .map_err(|error| storage_error("account write failed", error))?;
    Ok(())
}

/// One account's stored status, if it was ever attempted.
pub async fn get_account(
    db: &Database,
    kind: AccountKind,
) -> Result<Option<AccountRecord>, AppError> {
    let row = sqlx::query(
        "SELECT kind, status, capabilities, last_sync_at, created_at \
         FROM accounts WHERE kind = ?1",
    )
    .bind(kind.as_str())
    .fetch_optional(db.reader())
    .await
    .map_err(|error| storage_error("account read failed", error))?;
    Ok(row.as_ref().map(|row| AccountRecord {
        kind: row.get("kind"),
        status: AccountStatus::from_str_name(&row.get::<String, _>("status")),
        capabilities: serde_json::from_str::<Vec<String>>(&row.get::<String, _>("capabilities"))
            .unwrap_or_default(),
        last_sync_at: row.get("last_sync_at"),
        created_at: row.get("created_at"),
    }))
}

/// Every account that has been attempted, in kind order.
pub async fn list_accounts(db: &Database) -> Result<Vec<AccountRecord>, AppError> {
    let mut out = Vec::new();
    for kind in AccountKind::ALL {
        if let Some(record) = get_account(db, kind).await? {
            out.push(record);
        }
    }
    Ok(out)
}

/// Per-call credentials. The secret (password/token/client secret) is
/// used for this import only and is never stored or logged.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportCredentials {
    pub server_url: Option<String>,
    pub username: Option<String>,
    pub secret: Option<String>,
    pub client_id: Option<String>,
}

/// What to import.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ImportTarget {
    /// An external playlist id (YTM playlist/browse id, Spotify playlist
    /// id, Subsonic/Jellyfin playlist id).
    Playlist(String),
    /// A text search on the service.
    Search(String),
}

/// One imported item before it becomes a library track.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedCandidate {
    pub source_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: i64,
    pub isrc: Option<String>,
    pub artwork_url: Option<String>,
    pub video_id: Option<String>,
}

impl ImportedCandidate {
    /// The namespaced library track id for this candidate.
    pub fn library_track_id(&self, kind: AccountKind) -> String {
        match kind {
            AccountKind::Ytm => format!(
                "yt:{}",
                self.video_id.as_deref().unwrap_or(&self.source_id)
            ),
            _ => format!("{}:{}", kind.as_str(), self.source_id),
        }
    }

    pub fn to_library_track(&self, kind: AccountKind) -> LibraryTrack {
        let mut track = LibraryTrack::new(
            self.library_track_id(kind),
            self.title.clone(),
            self.artist.clone(),
            self.duration_ms,
            kind.as_str(),
        );
        track.album = self.album.clone();
        track.isrc = self.isrc.clone();
        track.artwork_250 = self.artwork_url.clone();
        track.video_id = self.video_id.clone();
        track
    }

}

/// Why an import did not produce tracks. `NotConfigured` is a status,
/// not a failure of the library.
#[derive(Debug, Clone, PartialEq)]
pub enum ImportError {
    NotConfigured,
    RateLimited { retry_after_secs: u64 },
    Failed(String),
}

/// One import source behind its account status.
pub trait ImportSource: Send + Sync {
    fn kind(&self) -> AccountKind;
    fn capabilities(&self) -> Vec<String> {
        Vec::new()
    }
    fn import<'a>(
        &'a self,
        credentials: &'a ImportCredentials,
        target: &'a ImportTarget,
    ) -> BoxFuture<'a, Result<Vec<ImportedCandidate>, ImportError>>;
}

/// The outcome of one [`import_tracks`] run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
    pub kind: AccountKind,
    pub status: AccountStatus,
    pub imported: usize,
    pub playlist_id: Option<i64>,
}

/// Run one import: fetch everything first, and only on success write
/// tracks/imported rows (+ an optional local playlist). A failed or
/// unconfigured account writes only its own status row — the local
/// library is never touched.
pub async fn import_tracks(
    db: &Database,
    source: &dyn ImportSource,
    credentials: &ImportCredentials,
    target: &ImportTarget,
    playlist_title: Option<&str>,
    now: i64,
) -> Result<ImportReport, AppError> {
    let kind = source.kind();
    let capabilities = source.capabilities();
    match source.import(credentials, target).await {
        Ok(candidates) => {
            let playlist_id = import_candidate_list(db, kind, &candidates, playlist_title, now).await?;
            upsert_account(db, kind, AccountStatus::Connected, &capabilities, now, true).await?;
            Ok(ImportReport {
                kind,
                status: AccountStatus::Connected,
                imported: candidates.len(),
                playlist_id,
            })
        }
        Err(ImportError::NotConfigured) => {
            upsert_account(db, kind, AccountStatus::NotConfigured, &capabilities, now, false).await?;
            Ok(ImportReport {
                kind,
                status: AccountStatus::NotConfigured,
                imported: 0,
                playlist_id: None,
            })
        }
        Err(ImportError::Failed(_)) | Err(ImportError::RateLimited { .. }) => {
            upsert_account(db, kind, AccountStatus::Failed, &capabilities, now, false).await?;
            Ok(ImportReport {
                kind,
                status: AccountStatus::Failed,
                imported: 0,
                playlist_id: None,
            })
        }
    }
}

/// Upsert imported candidates into the library and, when `playlist_title`
/// is given, create a playlist and add them to it. Returns the new playlist id.
pub async fn import_candidate_list(
    db: &Database,
    kind: AccountKind,
    candidates: &[ImportedCandidate],
    playlist_title: Option<&str>,
    now: i64,
) -> Result<Option<i64>, AppError> {
    let mut playlist_id = None;
    if let Some(title) = playlist_title {
        playlist_id = Some(create_playlist(db, title, None, now).await?);
    }
    for candidate in candidates {
        let track = candidate.to_library_track(kind);
        let track_id = track.id.clone();
        upsert_track(db, &track, now).await?;
        let matched = i64::from(candidate.video_id.is_some());
        sqlx::query(
            "INSERT INTO imported_tracks              (source, source_id, title, artist, album, duration_ms, isrc,               artwork_url, video_id, matched, imported_at)              VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)              ON CONFLICT(source, source_id) DO UPDATE SET                  title = excluded.title, artist = excluded.artist,                  album = excluded.album, duration_ms = excluded.duration_ms,                  isrc = excluded.isrc, artwork_url = excluded.artwork_url,                  video_id = excluded.video_id, matched = excluded.matched,                  imported_at = excluded.imported_at",
        )
        .bind(kind.as_str())
        .bind(&candidate.source_id)
        .bind(&candidate.title)
        .bind(&candidate.artist)
        .bind(&candidate.album)
        .bind(candidate.duration_ms)
        .bind(candidate.isrc.as_deref())
        .bind(&candidate.artwork_url)
        .bind(&candidate.video_id)
        .bind(matched)
        .bind(now)
        .execute(db.writer())
        .await
        .map_err(|error| storage_error("imported track write failed", error))?;
        if let Some(playlist_id) = playlist_id {
            add_to_playlist(db, playlist_id, &track_id, now).await?;
        }
    }
    Ok(playlist_id)
}

async fn get_json(
    client: &reqwest::Client,
    url: &str,
) -> Result<Value, ImportError> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|_| ImportError::Failed("request failed".to_owned()))?;
    let status = response.status();
    if status.as_u16() == 429 {
        let retry = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_RETRY_AFTER_SECS);
        return Err(ImportError::RateLimited { retry_after_secs: retry });
    }
    if !status.is_success() {
        return Err(ImportError::Failed(format!("http {}", status.as_u16())));
    }
    let text = response
        .text()
        .await
        .map_err(|_| ImportError::Failed("body read failed".to_owned()))?;
    serde_json::from_str(&text).map_err(|_| ImportError::Failed("invalid response".to_owned()))
}

fn opt_text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// MD5 (RFC 1321), implemented in-tree: Subsonic token auth needs it
/// and no new crate is allowed. Pinned by the RFC test vectors.
pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];
    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded: Vec<u8> = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_le_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut words = [0u32; 16];
        for (index, word) in words.iter_mut().enumerate() {
            *word = u32::from_le_bytes([
                chunk[index * 4],
                chunk[index * 4 + 1],
                chunk[index * 4 + 2],
                chunk[index * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sum = a
                .wrapping_add(f)
                .wrapping_add(K[i])
                .wrapping_add(words[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(sum.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = String::with_capacity(32);
    for value in [a0, b0, c0, d0] {
        for byte in value.to_le_bytes() {
            out.push_str(&format!("{byte:02x}"));
        }
    }
    out
}

/// Subsonic (open-source server API): search and playlists with
/// md5 token auth.
pub struct SubsonicProvider {
    client: reqwest::Client,
    base_url: String,
}

impl SubsonicProvider {
    pub fn new() -> Self {
        Self::with_base_url(String::new())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for SubsonicProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ImportSource for SubsonicProvider {
    fn kind(&self) -> AccountKind {
        AccountKind::Subsonic
    }

    fn capabilities(&self) -> Vec<String> {
        vec!["search".to_owned(), "playlists".to_owned()]
    }

    fn import<'a>(
        &'a self,
        credentials: &'a ImportCredentials,
        target: &'a ImportTarget,
    ) -> BoxFuture<'a, Result<Vec<ImportedCandidate>, ImportError>> {
        Box::pin(async move {
            let (Some(username), Some(secret)) = (&credentials.username, &credentials.secret) else {
                return Err(ImportError::NotConfigured);
            };
            let base = credentials
                .server_url
                .clone()
                .unwrap_or_else(|| self.base_url.clone());
            if base.is_empty() {
                return Err(ImportError::NotConfigured);
            }
            let salt = format!(
                "{:x}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            );
            let token = md5_hex(format!("{secret}{salt}").as_bytes());
            let mut url = reqwest::Url::parse(&format!("{base}/rest/{}", match target {
                ImportTarget::Search(_) => "search3.view",
                ImportTarget::Playlist(_) => "getPlaylist.view",
            }))
            .map_err(|_| ImportError::Failed("bad server url".to_owned()))?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("u", username);
                pairs.append_pair("t", &token);
                pairs.append_pair("s", &salt);
                pairs.append_pair("v", "1.16.0");
                pairs.append_pair("c", "infi-G");
                pairs.append_pair("f", "json");
                match target {
                    ImportTarget::Search(query) => {
                        pairs.append_pair("query", query);
                        pairs.append_pair("songCount", "50");
                    }
                    ImportTarget::Playlist(id) => {
                        pairs.append_pair("id", id);
                    }
                }
            }
            let value = get_json(&self.client, url.as_str()).await?;
            let root = value
                .pointer("/subsonic-response")
                .ok_or_else(|| ImportError::Failed("bad subsonic response".to_owned()))?;
            if root.get("status").and_then(Value::as_str) != Some("ok") {
                let message = root
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("subsonic error");
                return Err(ImportError::Failed(message.to_owned()));
            }
            Ok(match target {
                ImportTarget::Search(_) => parse_subsonic_songs(
                    root.pointer("/searchResult3/song").and_then(Value::as_array),
                ),
                ImportTarget::Playlist(_) => parse_subsonic_songs(
                    root.pointer("/playlist/entry").and_then(Value::as_array),
                ),
            })
        })
    }
}

fn parse_subsonic_songs(rows: Option<&Vec<Value>>) -> Vec<ImportedCandidate> {
    let Some(rows) = rows else { return Vec::new() };
    rows.iter()
        .filter_map(|row| {
            Some(ImportedCandidate {
                source_id: opt_text(row, "id")?,
                title: opt_text(row, "title")?,
                artist: opt_text(row, "artist").unwrap_or_default(),
                album: opt_text(row, "album"),
                duration_ms: row.get("duration").and_then(Value::as_i64).map(|s| s * 1_000).unwrap_or(0),
                isrc: opt_text(row, "isrc"),
                artwork_url: opt_text(row, "coverArt"),
                video_id: None,
            })
        })
        .collect()
}

/// Jellyfin: login, then audio items (search or playlist children).
pub struct JellyfinProvider {
    client: reqwest::Client,
    base_url: String,
}

impl JellyfinProvider {
    pub fn new() -> Self {
        Self::with_base_url(String::new())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for JellyfinProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ImportSource for JellyfinProvider {
    fn kind(&self) -> AccountKind {
        AccountKind::Jellyfin
    }

    fn capabilities(&self) -> Vec<String> {
        vec!["search".to_owned(), "playlists".to_owned()]
    }

    fn import<'a>(
        &'a self,
        credentials: &'a ImportCredentials,
        target: &'a ImportTarget,
    ) -> BoxFuture<'a, Result<Vec<ImportedCandidate>, ImportError>> {
        Box::pin(async move {
            let (Some(username), Some(secret)) = (&credentials.username, &credentials.secret) else {
                return Err(ImportError::NotConfigured);
            };
            let base = credentials
                .server_url
                .clone()
                .unwrap_or_else(|| self.base_url.clone());
            if base.is_empty() {
                return Err(ImportError::NotConfigured);
            }
            let client_header = format!(
                "MediaBrowser Client=\"infi-G\", Device=\"infi-G\", Version=\"{}\"",
                crate::APP_VERSION
            );
            let login = self
                .client
                .post(format!("{base}/Users/AuthenticateByName"))
                .header("X-Emby-Authorization", &client_header)
                .json(&json!({ "Username": username, "Pw": secret }))
                .send()
                .await
                .map_err(|_| ImportError::Failed("login request failed".to_owned()))?;
            if login.status().as_u16() == 429 {
                return Err(ImportError::RateLimited {
                    retry_after_secs: DEFAULT_RETRY_AFTER_SECS,
                });
            }
            if !login.status().is_success() {
                return Err(ImportError::Failed("login rejected".to_owned()));
            }
            let login_json: Value = login
                .json()
                .await
                .map_err(|_| ImportError::Failed("login response unreadable".to_owned()))?;
            let token = login_json
                .get("AccessToken")
                .and_then(Value::as_str)
                .ok_or_else(|| ImportError::Failed("login response has no token".to_owned()))?
                .to_owned();
            let user_id = login_json
                .pointer("/User/Id")
                .and_then(Value::as_str)
                .ok_or_else(|| ImportError::Failed("login response has no user".to_owned()))?
                .to_owned();
            let auth = format!("{client_header}, Token=\"{token}\"");

            let mut url = reqwest::Url::parse(&format!("{base}/Users/{user_id}/Items"))
                .map_err(|_| ImportError::Failed("bad server url".to_owned()))?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("Recursive", "true");
                pairs.append_pair("IncludeItemTypes", "Audio");
                pairs.append_pair("Limit", "200");
                match target {
                    ImportTarget::Search(query) => {
                        pairs.append_pair("SearchTerm", query);
                    }
                    ImportTarget::Playlist(id) => {
                        pairs.append_pair("ParentId", id);
                    }
                }
            }
            let response = self
                .client
                .get(url.as_str())
                .header("X-Emby-Authorization", &auth)
                .send()
                .await
                .map_err(|_| ImportError::Failed("items request failed".to_owned()))?;
            if !response.status().is_success() {
                return Err(ImportError::Failed(format!(
                    "http {}",
                    response.status().as_u16()
                )));
            }
            let items: Value = response
                .json()
                .await
                .map_err(|_| ImportError::Failed("items response unreadable".to_owned()))?;
            Ok(parse_jellyfin_items(&items))
        })
    }
}

fn parse_jellyfin_items(body: &Value) -> Vec<ImportedCandidate> {
    let Some(rows) = body.get("Items").and_then(Value::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let artists = row
                .get("Artists")
                .and_then(Value::as_array)
                .map(|artists| {
                    artists
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            Some(ImportedCandidate {
                source_id: opt_text(row, "Id")?,
                title: opt_text(row, "Name")?,
                artist: artists,
                album: opt_text(row, "Album"),
                duration_ms: row
                    .get("RunTimeTicks")
                    .and_then(Value::as_i64)
                    .map(|ticks| ticks / 10_000)
                    .unwrap_or(0),
                isrc: None,
                artwork_url: None,
                video_id: None,
            })
        })
        .collect()
}

/// Spotify: client-credentials token, then playlist tracks or search.
/// Needs a Spotify developer app's client id/secret (supplied per
/// call); without them the status is `not_configured`.
pub struct SpotifyProvider {
    client: reqwest::Client,
    token_url: String,
    api_base: String,
}

impl SpotifyProvider {
    pub fn new() -> Self {
        Self::with_bases(
            "https://accounts.spotify.com/api/token".to_owned(),
            "https://api.spotify.com/v1".to_owned(),
        )
    }

    pub fn with_bases(token_url: String, api_base: String) -> Self {
        Self {
            client: http_client(),
            token_url,
            api_base: api_base.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for SpotifyProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ImportSource for SpotifyProvider {
    fn kind(&self) -> AccountKind {
        AccountKind::Spotify
    }

    fn capabilities(&self) -> Vec<String> {
        vec!["search".to_owned(), "playlists".to_owned()]
    }

    fn import<'a>(
        &'a self,
        credentials: &'a ImportCredentials,
        target: &'a ImportTarget,
    ) -> BoxFuture<'a, Result<Vec<ImportedCandidate>, ImportError>> {
        Box::pin(async move {
            let (Some(client_id), Some(secret)) = (&credentials.client_id, &credentials.secret) else {
                return Err(ImportError::NotConfigured);
            };
            let token_response = self
                .client
                .post(&self.token_url)
                .basic_auth(client_id, Some(secret))
                .form(&[("grant_type", "client_credentials")])
                .send()
                .await
                .map_err(|_| ImportError::Failed("token request failed".to_owned()))?;
            if !token_response.status().is_success() {
                return Err(ImportError::Failed("token rejected".to_owned()));
            }
            let token_json: Value = token_response
                .json()
                .await
                .map_err(|_| ImportError::Failed("token response unreadable".to_owned()))?;
            let token = token_json
                .get("access_token")
                .and_then(Value::as_str)
                .ok_or_else(|| ImportError::Failed("token response has no token".to_owned()))?
                .to_owned();

            let url = match target {
                ImportTarget::Playlist(id) => {
                    format!("{}/playlists/{id}/tracks?limit=100", self.api_base)
                }
                ImportTarget::Search(query) => {
                    let mut url = reqwest::Url::parse(&format!("{}/search", self.api_base))
                        .map_err(|_| ImportError::Failed("bad api url".to_owned()))?;
                    {
                        let mut pairs = url.query_pairs_mut();
                        pairs.append_pair("q", query);
                        pairs.append_pair("type", "track");
                        pairs.append_pair("limit", "50");
                    }
                    url.to_string()
                }
            };
            let response = self
                .client
                .get(&url)
                .bearer_auth(&token)
                .send()
                .await
                .map_err(|_| ImportError::Failed("tracks request failed".to_owned()))?;
            if response.status().as_u16() == 429 {
                return Err(ImportError::RateLimited {
                    retry_after_secs: DEFAULT_RETRY_AFTER_SECS,
                });
            }
            if !response.status().is_success() {
                return Err(ImportError::Failed(format!(
                    "http {}",
                    response.status().as_u16()
                )));
            }
            let body: Value = response
                .json()
                .await
                .map_err(|_| ImportError::Failed("tracks response unreadable".to_owned()))?;
            Ok(parse_spotify_tracks(&body, target))
        })
    }
}

fn parse_spotify_tracks(body: &Value, target: &ImportTarget) -> Vec<ImportedCandidate> {
    let rows: Vec<&Value> = match target {
        ImportTarget::Playlist(_) => body
            .pointer("/items")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(|item| item.get("track")).collect())
            .unwrap_or_default(),
        ImportTarget::Search(_) => body
            .pointer("/tracks/items")
            .and_then(Value::as_array)
            .map(|items| items.iter().collect())
            .unwrap_or_default(),
    };
    rows.into_iter()
        .filter_map(|row| {
            let artists = row
                .get("artists")
                .and_then(Value::as_array)
                .map(|artists| {
                    artists
                        .iter()
                        .filter_map(|artist| artist.get("name").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            Some(ImportedCandidate {
                source_id: opt_text(row, "id")?,
                title: opt_text(row, "name")?,
                artist: artists,
                album: row.pointer("/album/name").and_then(Value::as_str).map(str::to_owned),
                duration_ms: row.get("duration_ms").and_then(Value::as_i64).unwrap_or(0),
                isrc: row
                    .pointer("/external_ids/isrc")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                artwork_url: row
                    .pointer("/album/images/0/url")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                video_id: None,
            })
        })
        .collect()
}

/// YouTube Music import through the vendored session: public playlist
/// pages need no login (`get_music_playlist_page`).
pub struct YtmImportProvider {
    session: Arc<innertube_rs::Innertube>,
}

impl YtmImportProvider {
    pub fn new(session: Arc<innertube_rs::Innertube>) -> Self {
        Self { session }
    }
}

impl ImportSource for YtmImportProvider {
    fn kind(&self) -> AccountKind {
        AccountKind::Ytm
    }

    fn capabilities(&self) -> Vec<String> {
        vec!["playlists".to_owned()]
    }

    fn import<'a>(
        &'a self,
        _credentials: &'a ImportCredentials,
        target: &'a ImportTarget,
    ) -> BoxFuture<'a, Result<Vec<ImportedCandidate>, ImportError>> {
        Box::pin(async move {
            let ImportTarget::Playlist(playlist_id) = target else {
                return Err(ImportError::Failed(
                    "ytm import supports playlists only".to_owned(),
                ));
            };
            let page = self
                .session
                .get_music_playlist_page(playlist_id)
                .await
                .map_err(|_| ImportError::Failed("ytm playlist fetch failed".to_owned()))?;
            Ok(page
                .tracks
                .iter()
                .filter_map(candidate_from_music_track_item)
                .collect())
        })
    }
}

/// Convert one vendored playlist/search track item (pure).
pub fn candidate_from_music_track_item(
    item: &innertube_rs::models::music::MusicTrackItem,
) -> Option<ImportedCandidate> {
    if item.video_id.trim().is_empty() || item.title.trim().is_empty() {
        return None;
    }
    Some(ImportedCandidate {
        source_id: item.video_id.clone(),
        title: item.title.clone(),
        artist: item
            .artists
            .iter()
            .map(|artist| artist.name.clone())
            .collect::<Vec<_>>()
            .join(", "),
        album: item.album.as_ref().map(|album| album.title.clone()),
        duration_ms: item.duration_ms.map(|ms| ms as i64).unwrap_or(0),
        isrc: None,
        artwork_url: item.thumbnail.clone(),
        video_id: Some(item.video_id.clone()),
    })
}

/// Apple Music: needs a MusicKit developer token (a signed JWT from a
/// paid Apple developer key). No key exists here; recorded unavailable.
pub struct AppleProvider;

impl ImportSource for AppleProvider {
    fn kind(&self) -> AccountKind {
        AccountKind::Apple
    }

    fn import<'a>(
        &'a self,
        _credentials: &'a ImportCredentials,
        _target: &'a ImportTarget,
    ) -> BoxFuture<'a, Result<Vec<ImportedCandidate>, ImportError>> {
        Box::pin(async move { Err(ImportError::NotConfigured) })
    }
}

/// Tidal: needs an OAuth app registration and user flow. Recorded
/// unavailable in this slice; reports `not_configured`.
pub struct TidalProvider;

impl ImportSource for TidalProvider {
    fn kind(&self) -> AccountKind {
        AccountKind::Tidal
    }

    fn import<'a>(
        &'a self,
        _credentials: &'a ImportCredentials,
        _target: &'a ImportTarget,
    ) -> BoxFuture<'a, Result<Vec<ImportedCandidate>, ImportError>> {
        Box::pin(async move { Err(ImportError::NotConfigured) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::http::{serve, Step};
    use crate::test_support::temp_database;

    #[test]
    fn md5_matches_the_rfc1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex(b"message digest"), "f96b697d7cb7938d525a2f31aaf161d0");
        assert_eq!(
            md5_hex(b"abcdefghijklmnopqrstuvwxyz"),
            "c3fcd3d76192e4007dfb496cca67e13b"
        );
        assert_eq!(
            md5_hex(b"The quick brown fox jumps over the lazy dog"),
            "9e107d9d372bb6826bd81d3542a419d6"
        );
    }

    fn track_count(db: &Database) -> tokio::task::JoinHandle<i64> {
        let db = db.clone();
        tokio::spawn(async move {
            sqlx::query_scalar("SELECT COUNT(*) FROM tracks")
                .fetch_one(db.reader())
                .await
                .expect("count")
        })
    }

    #[tokio::test]
    async fn subsonic_search_imports_into_a_playlist() {
        let body = serde_json::to_string(&json!({
            "subsonic-response": { "status": "ok", "searchResult3": { "song": [
                { "id": "s1", "title": "Song One", "artist": "Artist", "album": "Album", "duration": 213, "isrc": "GB1" },
                { "id": "s2", "title": "Song Two", "artist": "Artist", "duration": 200 }
            ] } }
        })).expect("body");
        let server = serve(body.into_bytes(), vec![Step::Send { limit: None }]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let credentials = ImportCredentials {
            server_url: Some(base),
            username: Some("user".to_owned()),
            secret: Some("pw".to_owned()),
            client_id: None,
        };
        let report = import_tracks(
            &db,
            &SubsonicProvider::new(),
            &credentials,
            &ImportTarget::Search("Song".to_owned()),
            Some("Subsonic import"),
            1_700_000_000,
        )
        .await
        .expect("import");
        assert_eq!(report.status, AccountStatus::Connected);
        assert_eq!(report.imported, 2);
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1, "one request");
        let account = get_account(&db, AccountKind::Subsonic).await.expect("account").expect("row");
        assert_eq!(account.status, AccountStatus::Connected);
        assert!(account.last_sync_at.is_some());
        let playlist_id = report.playlist_id.expect("playlist");
        let entries = crate::library::store::playlist_tracks(&db, playlist_id)
            .await
            .expect("entries");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].track.id, "subsonic:s1");
        assert_eq!(entries[0].track.isrc.as_deref(), Some("GB1"));
        assert_eq!(track_count(&db).await.expect("count"), 2);
    }

    #[tokio::test]
    async fn failed_import_never_touches_the_library() {
        let server = serve(vec![], vec![Step::Refuse(500)]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let credentials = ImportCredentials {
            server_url: Some(base),
            username: Some("user".to_owned()),
            secret: Some("pw".to_owned()),
            client_id: None,
        };
        let report = import_tracks(
            &db,
            &SubsonicProvider::new(),
            &credentials,
            &ImportTarget::Search("Song".to_owned()),
            Some("Nope"),
            1_700_000_000,
        )
        .await
        .expect("import");
        assert_eq!(report.status, AccountStatus::Failed);
        assert_eq!(track_count(&db).await.expect("count"), 0, "library untouched");
        let account = get_account(&db, AccountKind::Subsonic).await.expect("account").expect("row");
        assert_eq!(account.status, AccountStatus::Failed);
        assert!(account.last_sync_at.is_none());
    }

    #[tokio::test]
    async fn unavailable_kinds_report_not_configured() {
        let db = temp_database().await;
        for (source, kind) in [
            (&AppleProvider as &dyn ImportSource, AccountKind::Apple),
            (&TidalProvider as &dyn ImportSource, AccountKind::Tidal),
        ] {
            let report = import_tracks(
                &db,
                source,
                &ImportCredentials::default(),
                &ImportTarget::Search("x".to_owned()),
                None,
                1_700_000_000,
            )
            .await
            .expect("import");
            assert_eq!(report.status, AccountStatus::NotConfigured);
            assert_eq!(
                get_account(&db, kind).await.expect("account").expect("row").status,
                AccountStatus::NotConfigured
            );
        }
        // Spotify without developer credentials is likewise not configured.
        let report = import_tracks(
            &db,
            &SpotifyProvider::new(),
            &ImportCredentials::default(),
            &ImportTarget::Search("x".to_owned()),
            None,
            1_700_000_000,
        )
        .await
        .expect("import");
        assert_eq!(report.status, AccountStatus::NotConfigured);
    }

    #[tokio::test]
    async fn spotify_client_credentials_flow_imports() {
        use crate::test_support::http::serve_sequence;
        let token_body = serde_json::to_string(&json!({
            "access_token": "tok123", "token_type": "Bearer", "expires_in": 3600
        })).expect("token body");
        let tracks_body = serde_json::to_string(&json!({
            "tracks": { "items": [
                { "id": "sp1", "name": "Song", "artists": [{ "name": "Artist" }],
                  "album": { "name": "Album", "images": [{ "url": "http://img/1" }] },
                  "duration_ms": 213000, "external_ids": { "isrc": "GB1" } }
            ] }
        })).expect("tracks body");
        let server = serve_sequence(vec![
            token_body.into_bytes(),
            tracks_body.into_bytes(),
        ]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let provider = SpotifyProvider::with_bases(format!("{base}/token"), base);
        let credentials = ImportCredentials {
            server_url: None,
            username: None,
            secret: Some("ctsecret".to_owned()),
            client_id: Some("cid".to_owned()),
        };
        let report = import_tracks(
            &db,
            &provider,
            &credentials,
            &ImportTarget::Search("Song".to_owned()),
            Some("Spotify import"),
            1_700_000_000,
        )
        .await
        .expect("import");
        assert_eq!(report.status, AccountStatus::Connected);
        assert_eq!(report.imported, 1);
        assert_eq!(server.ranges.lock().expect("ranges").len(), 2, "token + tracks");
        let track = crate::library::store::get_track(&db, "spotify:sp1")
            .await
            .expect("get")
            .expect("track");
        assert_eq!(track.isrc.as_deref(), Some("GB1"));
        assert_eq!(track.duration_ms, 213_000);
    }

    #[tokio::test]
    async fn jellyfin_login_then_items_imports() {
        use crate::test_support::http::serve_sequence;
        let login_body = serde_json::to_string(&json!({
            "AccessToken": "emby-token", "User": { "Id": "user-1" }
        })).expect("login body");
        let items_body = serde_json::to_string(&json!({
            "Items": [
                { "Id": "j1", "Name": "Song", "Artists": ["Artist"], "Album": "Album",
                  "RunTimeTicks": 2_130_000_000_i64 }
            ]
        })).expect("items body");
        let server = serve_sequence(vec![
            login_body.into_bytes(),
            items_body.into_bytes(),
        ]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let credentials = ImportCredentials {
            server_url: Some(base),
            username: Some("user".to_owned()),
            secret: Some("pw".to_owned()),
            client_id: None,
        };
        let report = import_tracks(
            &db,
            &JellyfinProvider::new(),
            &credentials,
            &ImportTarget::Search("Song".to_owned()),
            Some("Jellyfin import"),
            1_700_000_000,
        )
        .await
        .expect("import");
        assert_eq!(report.status, AccountStatus::Connected);
        assert_eq!(report.imported, 1);
        assert_eq!(server.ranges.lock().expect("ranges").len(), 2, "login + items");
        let track = crate::library::store::get_track(&db, "jellyfin:j1")
            .await
            .expect("get")
            .expect("track");
        assert_eq!(track.duration_ms, 213_000);
        assert_eq!(track.artist, "Artist");
    }

    #[test]
    fn ytm_candidate_conversion() {
        let item = innertube_rs::models::music::MusicTrackItem {
            video_id: "dQw4w9WgXcQ".to_owned(),
            title: "Never Gonna Give You Up".to_owned(),
            artists: vec![innertube_rs::models::music::MusicArtistRef {
                name: "Rick Astley".to_owned(),
                browse_id: None,
            }],
            album: Some(innertube_rs::models::music::MusicAlbumRef {
                title: "Whenever You Need Somebody".to_owned(),
                browse_id: None,
            }),
            duration: None,
            duration_ms: Some(213_000),
            thumbnail: None,
            is_explicit: false,
            like_status: Default::default(),
        };
        let candidate = candidate_from_music_track_item(&item).expect("candidate");
        assert_eq!(candidate.library_track_id(AccountKind::Ytm), "yt:dQw4w9WgXcQ");
        assert_eq!(candidate.video_id.as_deref(), Some("dQw4w9WgXcQ"));
    }
}
