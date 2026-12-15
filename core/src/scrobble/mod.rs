//! ListenBrainz scrobble delivery (DECISION #31, B6.2): drains the
//! pending `scrobble_events` written by B5. The user token is passed
//! per call, never stored or logged.
//!
//! Last.fm was **rejected** (senior decision relayed 2026-12-15):
//! ListenBrainz is the sole scrobbling backend, optional and
//! default-off behind `INFI_G_LISTENBRAINZ=1` (see `from_env`).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::Database;
use crate::error::{AppError, ErrorSource};
use crate::library::model::{LibraryTrack, ScrobbleEvent};
use crate::library::store::{get_track, mark_scrobbles_dispatched, pending_scrobbles};
use crate::lyrics::providers::{http_client, DEFAULT_RETRY_AFTER_SECS};

/// Outcome of one drain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScrobbleReport {
    /// Events accepted by ListenBrainz.
    pub sent: usize,
    /// Events whose track row no longer exists (marked dispatched so
    /// they cannot wedge the queue).
    pub skipped_missing_track: usize,
    /// Events still pending after this run.
    pub remaining: usize,
}

/// ListenBrainz client (token auth, per call).
pub struct ListenBrainzClient {
    client: reqwest::Client,
    base_url: String,
    token: String,
}

impl ListenBrainzClient {
    pub fn new(token: impl Into<String>) -> Self {
        Self::with_base_url(token, "https://api.listenbrainz.org".to_owned())
    }

    pub fn with_base_url(token: impl Into<String>, base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.into(),
        }
    }

    /// Default-off env gate (same pattern as the additive sources):
    /// needs both `INFI_G_LISTENBRAINZ=1` and a user token in
    /// `INFI_G_LISTENBRAINZ_TOKEN`. The token is never stored by us.
    pub fn from_env() -> Option<Self> {
        if !matches!(std::env::var_os("INFI_G_LISTENBRAINZ"), Some(value) if value == "1") {
            return None;
        }
        let token = std::env::var("INFI_G_LISTENBRAINZ_TOKEN").ok()?;
        if token.trim().is_empty() {
            return None;
        }
        Some(Self::new(token))
    }

    /// Submit every pending event once. On success the sent (and the
    /// undeliverable, track-missing) events are marked dispatched.
    /// Any HTTP failure leaves the events pending and returns a
    /// transient error for the caller to retry later.
    pub async fn drain(&self, db: &Database, now: i64) -> Result<ScrobbleReport, AppError> {
        let pending = pending_scrobbles(db).await?;
        if pending.is_empty() {
            return Ok(ScrobbleReport {
                sent: 0,
                skipped_missing_track: 0,
                remaining: 0,
            });
        }

        let mut listens: Vec<Value> = Vec::new();
        let mut sendable_ids: Vec<i64> = Vec::new();
        let mut missing_ids: Vec<i64> = Vec::new();
        for event in &pending {
            match get_track(db, &event.track_id).await? {
                Some(track) => {
                    listens.push(listen_payload(event, &track));
                    sendable_ids.push(event.id);
                }
                None => missing_ids.push(event.id),
            }
        }

        if !missing_ids.is_empty() {
            mark_scrobbles_dispatched(db, &missing_ids, now).await?;
        }

        if listens.is_empty() {
            return Ok(ScrobbleReport {
                sent: 0,
                skipped_missing_track: missing_ids.len(),
                remaining: 0,
            });
        }

        let body = json!({
            "listen_type": "single",
            "payload": listens,
        });
        let response = self
            .client
            .post(format!("{}/1/submit-listens", self.base_url))
            .header("Authorization", format!("Token {}", self.token))
            .json(&body)
            .send()
            .await
            .map_err(|_| transient("listenbrainz request failed"))?;
        let status = response.status().as_u16();
        if status == 429 {
            let retry_secs = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok())
                .unwrap_or(DEFAULT_RETRY_AFTER_SECS);
            return Err(AppError::Transient {
                origin: ErrorSource::Network,
                message: "listenbrainz rate limited".to_owned(),
                retry_after_ms: Some(retry_secs * 1_000),
            });
        }
        if !(200..300).contains(&status) {
            return Err(transient(&format!("listenbrainz http {status}")));
        }

        mark_scrobbles_dispatched(db, &sendable_ids, now).await?;
        let remaining = pending_scrobbles(db).await?.len();
        Ok(ScrobbleReport {
            sent: sendable_ids.len(),
            skipped_missing_track: missing_ids.len(),
            remaining,
        })
    }
}

fn transient(message: &str) -> AppError {
    AppError::transient(ErrorSource::Network, message.to_owned())
}

/// One ListenBrainz listen object (pure, tested).
pub fn listen_payload(event: &ScrobbleEvent, track: &LibraryTrack) -> Value {
    let mut metadata = json!({
        "track_name": track.title,
        "artist_name": track.artist,
        "additional_info": {
            "duration_ms": event.duration_ms,
            "listening_from": crate::APP_NAME,
        },
    });
    if let Some(album) = &track.album {
        metadata["release_name"] = json!(album);
    }
    json!({
        "listened_at": event.played_at,
        "track_metadata": metadata,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::model::LibraryTrack;
    use crate::library::store::{pending_scrobbles as pending, record_play, upsert_track};
    use crate::test_support::http::{serve, Step};
    use crate::test_support::temp_database;

    const NOW: i64 = 1_700_000_000;

    fn track() -> LibraryTrack {
        let mut track = LibraryTrack::new("yt:a", "Song", "Artist", 213_000, "ytm");
        track.album = Some("Album".to_owned());
        track
    }

    #[test]
    fn payload_shape_matches_the_listenbrainz_api() {
        let event = ScrobbleEvent {
            id: 1,
            track_id: "yt:a".to_owned(),
            played_at: NOW,
            duration_ms: 213_000,
            completed_ms: Some(213_000),
            dispatched_at: None,
        };
        let value = listen_payload(&event, &track());
        assert_eq!(value["listened_at"], NOW);
        assert_eq!(value["track_metadata"]["track_name"], "Song");
        assert_eq!(value["track_metadata"]["artist_name"], "Artist");
        assert_eq!(value["track_metadata"]["release_name"], "Album");
        assert_eq!(value["track_metadata"]["additional_info"]["duration_ms"], 213_000);
    }

    #[tokio::test]
    async fn drain_sends_and_marks_dispatched() {
        let server = crate::test_support::http::serve_sequence(vec![
            br#"{"status":"ok"}"#.to_vec()
        ]);
        let base = server.url.trim_end_matches("/audio").to_owned();

        let db = temp_database().await;
        upsert_track(&db, &track(), NOW).await.expect("track");
        record_play(&db, "yt:a", NOW, 213_000, Some(213_000), false)
            .await
            .expect("play");
        record_play(&db, "yt:ghost", NOW + 10, 100_000, Some(100_000), false)
            .await
            .expect("ghost play (no track row)");

        let client = ListenBrainzClient::with_base_url("test-token", base);
        let report = client.drain(&db, NOW + 60).await.expect("drain");
        assert_eq!(report.sent, 1);
        assert_eq!(report.skipped_missing_track, 1);
        assert_eq!(report.remaining, 0);
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1, "one submit");
        assert!(pending(&db).await.expect("pending").is_empty());

        // A second drain sends nothing more.
        let report = client.drain(&db, NOW + 120).await.expect("drain2");
        assert_eq!(report.sent, 0);
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1);
    }

    #[tokio::test]
    async fn http_failure_leaves_events_pending() {
        let server = serve(vec![], vec![Step::Refuse(503)]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        upsert_track(&db, &track(), NOW).await.expect("track");
        record_play(&db, "yt:a", NOW, 213_000, Some(213_000), false)
            .await
            .expect("play");

        let client = ListenBrainzClient::with_base_url("test-token", base);
        let error = client.drain(&db, NOW + 60).await.expect_err("must fail");
        assert!(error.is_transient(), "got {error:?}");
        assert_eq!(pending(&db).await.expect("pending").len(), 1, "still pending");
    }
}
