//! Last.fm scrobbling (DECISION #31 follow-up, prepared 2026-12-14).
//!
//! **Method-boundary invariant (enforced in code):** this module may
//! call ONLY the six scrobbling/auth methods Last.fm exempts from its
//! Pro requirement — `track.scrobble`, `track.updateNowPlaying`,
//! `track.removeNowPlaying`, `auth.getSession`, `auth.getToken`,
//! `auth.getMobileSession`. No read methods (recent tracks, user
//! info, recommendations) may ever be added here; any other method
//! is rejected before a request is built. Verified against Last.fm's
//! 2026-11-26 announcement (support.last.fm topic 121188).
//!
//! **Secret location (explicit decision):** our own registered app
//! key+secret are *embedded by decision* — a signing proxy was
//! rejected because it contradicts the local-only architecture
//! invariant and would route every user's listening metadata through
//! our server. Extraction of the embedded secret is a documented,
//! accepted risk (app-scoped, not user-scoped; see the rotation
//! runbook in `consult/DECISIONS-GIVEN.md`). Until the owner
//! registers the app and supplies credentials via
//! `INFI_G_LASTFM_API_KEY` / `INFI_G_LASTFM_API_SECRET`, this client
//! is inert (`from_env` returns `None`). No third-party key — in
//! particular the pair leaked in Riff's source — is ever used here.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::db::Database;
use crate::error::{AppError, ErrorSource};
use crate::library::imports::md5_hex;
use crate::library::store::{get_track, mark_scrobbles_dispatched, pending_scrobbles};
use crate::lyrics::providers::http_client;
use crate::scrobble::ScrobbleReport;

/// The only Last.fm methods this module may call (see module docs).
pub const ALLOWED_METHODS: [&str; 6] = [
    "track.scrobble",
    "track.updateNowPlaying",
    "track.removeNowPlaying",
    "auth.getSession",
    "auth.getToken",
    "auth.getMobileSession",
];

fn ensure_allowed(method: &str) -> Result<(), AppError> {
    if ALLOWED_METHODS.contains(&method) {
        Ok(())
    } else {
        Err(AppError::permanent(
            ErrorSource::Account,
            format!("last.fm method outside the scrobble boundary: {method}"),
            None,
        ))
    }
}

/// Our registered Last.fm app credentials (embedded by decision once
/// registered; supplied via environment until then).
#[derive(Debug, Clone)]
pub struct LastFmConfig {
    pub api_key: String,
    pub secret: String,
}

impl LastFmConfig {
    /// Both variables must be set and non-empty.
    pub fn from_env() -> Option<Self> {
        let api_key = std::env::var("INFI_G_LASTFM_API_KEY").ok()?;
        let secret = std::env::var("INFI_G_LASTFM_API_SECRET").ok()?;
        if api_key.trim().is_empty() || secret.trim().is_empty() {
            return None;
        }
        Some(Self { api_key, secret })
    }
}

/// MD5 `api_sig`: sorted `key+value` concatenation (excluding
/// `format`/`callback`) with the secret appended — the Last.fm
/// signing scheme. Never log the input or output of this function
/// alongside credentials.
pub fn sign_params(params: &BTreeMap<String, String>, secret: &str) -> String {
    let mut signed = String::new();
    for (key, value) in params {
        if key == "format" || key == "callback" {
            continue;
        }
        signed.push_str(key);
        signed.push_str(value);
    }
    signed.push_str(secret);
    md5_hex(signed.as_bytes())
}

/// Last.fm client restricted to the scrobble method boundary.
pub struct LastFmClient {
    client: reqwest::Client,
    base_url: String,
    config: LastFmConfig,
}

impl LastFmClient {
    pub fn new(config: LastFmConfig) -> Self {
        Self::with_base_url(config, "https://ws.audioscrobbler.com".to_owned())
    }

    pub fn with_base_url(config: LastFmConfig, base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            config,
        }
    }

    /// Environment-configured client, or `None` until the app is
    /// registered (the prepared-but-inert state).
    pub fn from_env() -> Option<Self> {
        LastFmConfig::from_env().map(Self::new)
    }

    async fn call(
        &self,
        method: &str,
        mut params: BTreeMap<String, String>,
    ) -> Result<Value, AppError> {
        ensure_allowed(method)?;
        params.insert("api_key".to_owned(), self.config.api_key.clone());
        params.insert("method".to_owned(), method.to_owned());
        let sig = sign_params(&params, &self.config.secret);
        params.insert("api_sig".to_owned(), sig);
        params.insert("format".to_owned(), "json".to_owned());

        let response = self
            .client
            .post(format!("{}/2.0/", self.base_url))
            .form(&params)
            .send()
            .await
            .map_err(|_| transient(method, "request failed"))?;
        let status = response.status().as_u16();
        let body: Value = response
            .json()
            .await
            .map_err(|_| transient(method, &format!("http {status}")))?;
        if let Some(code) = body.get("error").and_then(Value::as_i64) {
            // Codes: 9 invalid session, 10 invalid key, 29 rate limit.
            // Messages never include parameters or credentials.
            return Err(match code {
                29 => AppError::Transient {
                    origin: ErrorSource::Network,
                    message: format!("last.fm {method} rate limited"),
                    retry_after_ms: Some(60_000),
                },
                10 => AppError::auth(
                    ErrorSource::Account,
                    format!("last.fm {method} rejected the app key"),
                    crate::error::AuthAction::EnableProxy,
                ),
                _ => transient(method, &format!("error code {code}")),
            });
        }
        if !(200..300).contains(&status) {
            return Err(transient(method, &format!("http {status}")));
        }
        Ok(body)
    }

    /// Step 1 of desktop auth: fetch an unauthorised token.
    pub async fn get_token(&self) -> Result<String, AppError> {
        let body = self.call("auth.getToken", BTreeMap::new()).await?;
        body.get("token")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| transient("auth.getToken", "no token in response"))
    }

    /// Step 2: the URL the user approves in their browser.
    pub fn authorization_url(&self, token: &str) -> String {
        format!(
            "https://www.last.fm/api/auth/?api_key={}&token={}",
            self.config.api_key, token
        )
    }

    /// Step 3: exchange the authorised token for a session key.
    pub async fn get_session(&self, token: &str) -> Result<String, AppError> {
        let mut params = BTreeMap::new();
        params.insert("token".to_owned(), token.to_owned());
        let body = self.call("auth.getSession", params).await?;
        body.pointer("/session/key")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| transient("auth.getSession", "no session key in response"))
    }

    /// Mobile-session alternative (username + password, md5-hashed).
    pub async fn get_mobile_session(
        &self,
        username: &str,
        password: &str,
    ) -> Result<String, AppError> {
        let mut params = BTreeMap::new();
        params.insert("username".to_owned(), username.to_owned());
        params.insert("password".to_owned(), md5_hex(password.as_bytes()));
        let body = self.call("auth.getMobileSession", params).await?;
        body.pointer("/session/key")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| transient("auth.getMobileSession", "no session key in response"))
    }

    /// Report the currently-playing track (if a session key exists).
    pub async fn update_now_playing(
        &self,
        session_key: &str,
        artist: &str,
        title: &str,
        album: Option<&str>,
        duration_secs: i64,
    ) -> Result<(), AppError> {
        let mut params = BTreeMap::new();
        params.insert("sk".to_owned(), session_key.to_owned());
        params.insert("artist".to_owned(), artist.to_owned());
        params.insert("track".to_owned(), title.to_owned());
        if let Some(album) = album {
            params.insert("album".to_owned(), album.to_owned());
        }
        if duration_secs > 0 {
            params.insert("duration".to_owned(), duration_secs.to_string());
        }
        self.call("track.updateNowPlaying", params).await?;
        Ok(())
    }

    /// Drain pending B5 scrobble events to Last.fm in one signed
    /// `track.scrobble` call. Track-missing events are marked
    /// dispatched (undeliverable), HTTP failures leave the rest
    /// pending. Error strings never contain parameters or secrets.
    pub async fn drain(
        &self,
        db: &Database,
        session_key: &str,
        now: i64,
    ) -> Result<ScrobbleReport, AppError> {
        let pending = pending_scrobbles(db).await?;
        if pending.is_empty() {
            return Ok(ScrobbleReport {
                sent: 0,
                skipped_missing_track: 0,
                remaining: 0,
            });
        }
        let mut params: BTreeMap<String, String> = BTreeMap::new();
        params.insert("sk".to_owned(), session_key.to_owned());
        let mut sendable_ids: Vec<i64> = Vec::new();
        let mut missing_ids: Vec<i64> = Vec::new();
        for event in &pending {
            match get_track(db, &event.track_id).await? {
                Some(track) => {
                    let index = sendable_ids.len();
                    params.insert(format!("artist[{index}]"), track.artist.clone());
                    params.insert(format!("track[{index}]"), track.title.clone());
                    params.insert(
                        format!("timestamp[{index}]"),
                        event.played_at.to_string(),
                    );
                    if let Some(album) = &track.album {
                        params.insert(format!("album[{index}]"), album.clone());
                    }
                    if event.duration_ms > 0 {
                        params.insert(
                            format!("duration[{index}]"),
                            (event.duration_ms / 1_000).to_string(),
                        );
                    }
                    sendable_ids.push(event.id);
                }
                None => missing_ids.push(event.id),
            }
        }
        if !missing_ids.is_empty() {
            mark_scrobbles_dispatched(db, &missing_ids, now).await?;
        }
        if sendable_ids.is_empty() {
            return Ok(ScrobbleReport {
                sent: 0,
                skipped_missing_track: missing_ids.len(),
                remaining: 0,
            });
        }
        self.call("track.scrobble", params).await?;
        mark_scrobbles_dispatched(db, &sendable_ids, now).await?;
        let remaining = pending_scrobbles(db).await?.len();
        Ok(ScrobbleReport {
            sent: sendable_ids.len(),
            skipped_missing_track: missing_ids.len(),
            remaining,
        })
    }
}

fn transient(method: &str, detail: &str) -> AppError {
    AppError::transient(
        ErrorSource::Network,
        format!("last.fm {method} failed ({detail})"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::model::LibraryTrack;
    use crate::library::store::{pending_scrobbles as pending, record_play, upsert_track};
    use crate::test_support::http::{serve, serve_sequence, Step};
    use crate::test_support::temp_database;

    const NOW: i64 = 1_700_000_000;
    const TEST_SECRET: &str = "test-secret-do-not-log";

    fn config() -> LastFmConfig {
        LastFmConfig {
            api_key: "test-key".to_owned(),
            secret: TEST_SECRET.to_owned(),
        }
    }

    #[test]
    fn signing_matches_the_documented_scheme() {
        let mut params = BTreeMap::new();
        params.insert("api_key".to_owned(), "key".to_owned());
        params.insert("method".to_owned(), "track.scrobble".to_owned());
        params.insert("sk".to_owned(), "session".to_owned());
        params.insert("format".to_owned(), "json".to_owned()); // excluded
        let expected = md5_hex(b"api_keykeymethodtrack.scrobblesksessiontest-secret-do-not-log");
        assert_eq!(sign_params(&params, TEST_SECRET), expected);
    }

    #[tokio::test]
    async fn method_boundary_rejects_read_methods_before_any_request() {
        let server = serve(vec![], vec![Step::Send { limit: None }]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let client = LastFmClient::with_base_url(config(), base);
        for method in ["user.getRecentTracks", "user.getInfo", "track.getInfo"] {
            let error = client
                .call(method, BTreeMap::new())
                .await
                .expect_err("must be rejected at the boundary");
            assert!(
                error.to_string().contains("outside the scrobble boundary"),
                "{error}"
            );
        }
        assert_eq!(
            server.ranges.lock().expect("ranges").len(),
            0,
            "no request may be made for a rejected method"
        );
    }

    #[tokio::test]
    async fn drain_sends_and_marks_dispatched() {
        let server = serve_sequence(vec![
            br#"{"scrobbles":{"@attr":{"accepted":"1"}}}"#.to_vec(),
        ]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let mut track = LibraryTrack::new("yt:a", "Song", "Artist", 213_000, "ytm");
        track.album = Some("Album".to_owned());
        upsert_track(&db, &track, NOW).await.expect("track");
        record_play(&db, "yt:a", NOW, 213_000, Some(213_000), false)
            .await
            .expect("play");
        record_play(&db, "yt:ghost", NOW + 5, 100_000, Some(100_000), false)
            .await
            .expect("ghost play");

        let client = LastFmClient::with_base_url(config(), base);
        let report = client.drain(&db, "session-key", NOW + 60).await.expect("drain");
        assert_eq!(report.sent, 1);
        assert_eq!(report.skipped_missing_track, 1);
        assert_eq!(report.remaining, 0);
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1);
        assert!(pending(&db).await.expect("pending").is_empty());
    }

    #[tokio::test]
    async fn errors_never_contain_secret_key_or_session() {
        let server = serve(vec![], vec![Step::Refuse(500)]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let track = LibraryTrack::new("yt:a", "Song", "Artist", 213_000, "ytm");
        upsert_track(&db, &track, NOW).await.expect("track");
        record_play(&db, "yt:a", NOW, 213_000, Some(213_000), false)
            .await
            .expect("play");

        let client = LastFmClient::with_base_url(config(), base);
        let error = client
            .drain(&db, "super-session-key", NOW + 60)
            .await
            .expect_err("must fail");
        let rendered = error.to_string();
        assert!(!rendered.contains(TEST_SECRET), "secret leaked: {rendered}");
        assert!(!rendered.contains("test-key"), "api key leaked: {rendered}");
        assert!(!rendered.contains("super-session-key"), "session leaked: {rendered}");
        assert_eq!(pending(&db).await.expect("pending").len(), 1, "still pending");
    }
}
