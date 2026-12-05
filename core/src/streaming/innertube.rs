//! The two InnerTube clients, as [`StreamSource`]s.
//!
//! Spec: `1 Streaming Playback` § "Client selection strategy".
//!
//! - `WEB_REMIX` resolves first: best audio (Opus 256 kbps) but the client most
//!   likely to be blocked.
//! - `ANDROID_VR` is the fallback: no SABR, no decipher, lower quality.
//!
//! Both share one [`Innertube`] session and pick their client identity **per
//! request**. Setting `client_name` on the session instead leaves the matching
//! `client_version` and user agent behind, and YouTube answers every
//! `/player` call with `404 Requested entity was not found` (see
//! `docs/ERRORS.md` E-006).

use std::sync::Arc;

use innertube_rs::error::InnertubeError;
use innertube_rs::models::format::{FormatFilter, FormatOptions, FormatType, QualityPreference};
use innertube_rs::Innertube;

use crate::error::{AppError, AuthAction, ErrorSource};
use crate::streaming::resolve::{
    geo_blocked, no_aac_format, unavailable, BoxFuture, Client, StreamSource,
};

/// InnerTube alias whose context is YouTube Music (`WEB_REMIX`).
const YTMUSIC_ALIAS: &str = "YTMUSIC";

/// Container the decoder can actually play today: MP4 carrying AAC.
const AUDIO_CONTAINER: &str = "mp4";

/// One client identity on a shared session.
pub struct InnertubeSource {
    client: Client,
    session: Arc<Innertube>,
}

impl InnertubeSource {
    /// Bootstrap a session. Do this once per app launch: the session generates
    /// a fresh `visitor_data`, and reusing a stale one earns 403s.
    pub async fn session() -> Result<Arc<Innertube>, AppError> {
        Innertube::new()
            .await
            .map(Arc::new)
            .map_err(|error| classify("session bootstrap", error))
    }

    /// The best-quality client. Tried first.
    pub fn web_remix(session: Arc<Innertube>) -> Self {
        Self {
            client: Client::WebRemix,
            session,
        }
    }

    /// The SABR-free fallback client.
    pub fn android_vr(session: Arc<Innertube>) -> Self {
        Self {
            client: Client::AndroidVr,
            session,
        }
    }

    /// Both sources, in spec order, sharing one session.
    pub async fn sources() -> Result<Vec<Arc<dyn StreamSource>>, AppError> {
        let session = Self::session().await?;
        Ok(vec![
            Arc::new(Self::web_remix(session.clone())),
            Arc::new(Self::android_vr(session)),
        ])
    }

    /// The `clientName` YouTube expects, per the spec's table.
    pub const fn client_name(client: Client) -> Option<&'static str> {
        match client {
            Client::WebRemix => Some("WEB_REMIX"),
            Client::AndroidVr => Some("ANDROID_VR"),
            Client::YtDlp => None,
        }
    }

    /// Audio-only, highest quality, MP4/AAC.
    ///
    /// The decode engine is pure Rust (symphonia) and has no Opus codec, so an
    /// `audio/webm` URL would resolve fine and then fail to decode. AAC in MP4
    /// (itag 140/139/141) is served for every YouTube Music track. Opus
    /// becomes selectable again when the FFmpeg backend lands — see
    /// `docs/ERRORS.md` E-008 and `docs/API_DECISIONS.md` AD-12.
    fn filter() -> FormatFilter {
        FormatFilter {
            format_type: FormatType::AudioOnly,
            quality: QualityPreference::Highest,
            container: Some(AUDIO_CONTAINER.to_owned()),
        }
    }
}

impl StreamSource for InnertubeSource {
    fn client(&self) -> Client {
        self.client
    }

    fn resolve<'a>(&'a self, track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>> {
        Box::pin(async move {
            let resolved = match self.client {
                Client::WebRemix => {
                    self.session
                        .get_music_stream_url(track_id, &Self::filter())
                        .await
                }
                Client::AndroidVr => {
                    let options = FormatOptions {
                        client: Self::client_name(Client::AndroidVr).map(str::to_owned),
                        po_token: None,
                        itag: None,
                        quality: None,
                        format_type: Some(FormatType::AudioOnly),
                        // `choose_format` compares this against the mime
                        // type, so this keeps the fallback on AAC too.
                        format: Some(AUDIO_CONTAINER.to_owned()),
                        codec: None,
                        language: None,
                    };

                    self.session
                        .get_streaming_data_with_options(track_id, &options)
                        .await
                        .and_then(|format| {
                            format.url.ok_or_else(|| {
                                InnertubeError::Other(
                                    "resolved format carried no URL".to_owned(),
                                )
                            })
                        })
                }
                Client::YtDlp => {
                    return Err(AppError::permanent(
                        ErrorSource::Streaming,
                        "yt-dlp is not an InnerTube client",
                        None,
                    ))
                }
            };

            resolved.map_err(|error| classify(track_id, error))
        })
    }
}

/// Map an `innertube-rs` failure onto the four-way error model.
///
/// Transient: timeouts, connection resets, 5xx, undecodable payloads — the next
/// client may well succeed.
/// Permanent: geo-block, removed track, no audio format, bot wall — retrying
/// only wastes the user's time.
pub fn classify(track_id: &str, error: InnertubeError) -> AppError {
    match error {
        InnertubeError::Network(ref inner) => match inner.status() {
            Some(status) if status.as_u16() == 403 => geo_blocked(track_id),
            Some(status) if status.as_u16() == 404 => unavailable(track_id),
            _ => AppError::transient(ErrorSource::Streaming, inner.to_string()),
        },
        InnertubeError::Restricted(_) => geo_blocked(track_id),
        InnertubeError::NotFound(message) => classify_not_found(track_id, message),
        InnertubeError::Format(message) => no_aac_format(track_id, &message),
        InnertubeError::AuthenticationRequired(message) | InnertubeError::OAuth2(message) => {
            AppError::auth(ErrorSource::Streaming, message, AuthAction::None)
        }
        InnertubeError::Player(message) => classify_message(track_id, message),
        InnertubeError::Api { status, message } => {
            if status.to_ascii_uppercase().contains("NOT_FOUND") || is_unavailable(&message) {
                unavailable(track_id)
            } else if status.eq_ignore_ascii_case("fail") {
                classify_message(track_id, message)
            } else {
                AppError::transient(ErrorSource::Streaming, format!("{status}: {message}"))
            }
        }
        InnertubeError::Json(error) => {
            AppError::transient(ErrorSource::Streaming, error.to_string())
        }
        InnertubeError::Proto(error) => {
            AppError::transient(ErrorSource::Streaming, error.to_string())
        }
        InnertubeError::Other(message) => AppError::transient(ErrorSource::Streaming, message),
    }
}

/// A `NotFound` is either a removed track or "this client has no format I can
/// play". Only the second must advance the chain: proven live, an unmatchable
/// container answers
/// `NotFound("No streaming format matching the specified filter was found")`
/// (DECISION #2), not `Format`.
///
/// The two are told apart by **message text**, because `InnertubeError::NotFound`
/// carries no code and its sibling `Format` is not the variant the crate raises
/// here. That makes the wording of a vendored dependency load-bearing, so
/// [`tests::the_vendored_crate_still_produces_the_format_mismatch_not_found`]
/// builds the error through `innertube_rs::endpoints::player::select_format`
/// rather than re-typing the string: an `innertube-rs` bump that changes the
/// text fails that test instead of silently reclassifying a format mismatch as
/// "track removed". The format half is also narrower than the removal half on
/// purpose — a message that mentions both still counts as a mismatch.
fn classify_not_found(track_id: &str, message: String) -> AppError {
    if is_format_mismatch(&message) {
        no_aac_format(track_id, &message)
    } else {
        unavailable(track_id)
    }
}

fn is_format_mismatch(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("streaming format") || lower.contains("matching the specified filter")
}

/// YouTube reports "video unavailable" as prose, not a status code.
fn classify_message(track_id: &str, message: String) -> AppError {
    if is_unavailable(&message) {
        unavailable(track_id)
    } else {
        AppError::transient(ErrorSource::Streaming, message)
    }
}

fn is_unavailable(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("unavailable")
        || lower.contains("not available")
        || lower.contains("private")
        || lower.contains("removed")
        || lower.contains("age-restricted")
        || lower.contains("age restricted")
        || lower.contains("not found")
}

/// The alias used for the YouTube Music context, kept public for tests.
pub const fn ytmusic_alias() -> &'static str {
    YTMUSIC_ALIAS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricted_is_a_permanent_geo_block() {
        let error = classify("yt:abc", InnertubeError::Restricted("blocked".into()));
        assert!(matches!(error, AppError::Permanent { code: Some(403), .. }));
    }

    #[test]
    fn not_found_is_permanent() {
        let error = classify("yt:abc", InnertubeError::NotFound("gone".into()));
        assert!(matches!(error, AppError::Permanent { code: Some(404), .. }));
        assert_eq!(error.origin(), ErrorSource::Streaming);
    }

    #[test]
    fn a_removed_track_is_still_permanent() {
        let error = classify(
            "yt:abc",
            InnertubeError::NotFound("Video unavailable".into()),
        );
        assert!(matches!(
            error,
            AppError::Permanent { code: Some(404), .. }
        ));
    }

    #[test]
    fn api_not_found_status_is_permanent() {
        let error = classify(
            "yt:abc",
            InnertubeError::Api {
                status: "NOT_FOUND".into(),
                message: "Requested entity was not found.".into(),
            },
        );
        assert!(matches!(error, AppError::Permanent { .. }));
    }

    #[test]
    fn unavailable_prose_is_permanent() {
        let error = classify("yt:abc", InnertubeError::Player("Video unavailable".into()));
        assert!(matches!(error, AppError::Permanent { .. }));
        assert!(!error.is_transient());
    }

    #[test]
    fn player_errors_that_could_be_transient_are_transient() {
        let error = classify("yt:abc", InnertubeError::Player("decipher failed".into()));
        assert!(error.is_transient());
    }

    #[test]
    fn missing_audio_format_is_transient_so_the_chain_advances() {
        // The exact wording the live filter probe returned for an unmatchable
        // container (DECISION #2).
        let error = classify(
            "yt:abc",
            InnertubeError::NotFound(
                "No streaming format matching the specified filter was found".into(),
            ),
        );
        assert!(error.is_transient(), "{error:?}");
        assert!(error.to_string().contains("no AAC format"), "{error}");
        assert_eq!(error.origin(), ErrorSource::Streaming);
    }

    #[test]
    fn format_errors_also_advance_the_chain() {
        let error = classify("yt:abc", InnertubeError::Format("no audio".into()));
        assert!(error.is_transient());
        assert!(error.to_string().contains("no AAC format"));
    }

    /// Ask the vendored crate for the error, so this fails when a crate bump
    /// changes how it words "no format matched the filter".
    #[test]
    fn the_vendored_crate_still_produces_the_format_mismatch_not_found() {
        use innertube_rs::endpoints::player::select_format;
        use innertube_rs::models::format::{FormatFilter, FormatType, QualityPreference};
        use innertube_rs::models::video::PlayerResponse;

        // Opus only: the MP4 filter has nothing to match, which is the exact
        // situation DECISION #2 covers.
        let response: PlayerResponse = serde_json::from_str(
            r#"{
                "playabilityStatus": { "status": "OK" },
                "streamingData": {
                    "adaptiveFormats": [
                        {
                            "itag": 251,
                            "mimeType": "audio/webm; codecs=\"opus\"",
                            "bitrate": 128000
                        }
                    ]
                }
            }"#,
        )
        .expect("player response parses");

        let filter = FormatFilter {
            format_type: FormatType::AudioOnly,
            quality: QualityPreference::Highest,
            container: Some("mp4".to_owned()),
        };

        let real = select_format(&response, &filter).expect_err("no MP4 format");
        let message = match &real {
            InnertubeError::NotFound(message) => message.clone(),
            other => panic!("expected the crate's NotFound, got {other:?}"),
        };

        assert!(
            is_format_mismatch(&message),
            "innertube-rs no longer words the mismatch as expected: {message}"
        );

        let classified = classify("yt:abc", real);
        assert!(classified.is_transient(), "{classified:?}");
        assert!(
            classified.to_string().contains("no AAC format"),
            "{classified}"
        );
    }

    /// The crate's other `NotFound` (no `streamingData` at all) must stay a
    /// removed track, not a format mismatch.
    #[test]
    fn a_player_response_without_streaming_data_is_not_a_format_mismatch() {
        use innertube_rs::endpoints::player::select_format;
        use innertube_rs::models::format::{FormatFilter, FormatType, QualityPreference};
        use innertube_rs::models::video::PlayerResponse;

        let response: PlayerResponse =
            serde_json::from_str(r#"{ "playabilityStatus": { "status": "ERROR" } }"#)
                .expect("player response parses");

        let filter = FormatFilter {
            format_type: FormatType::AudioOnly,
            quality: QualityPreference::Highest,
            container: Some("mp4".to_owned()),
        };

        let real = select_format(&response, &filter).expect_err("no streamingData");
        let message = match &real {
            InnertubeError::NotFound(message) => message.clone(),
            other => panic!("expected the crate's NotFound, got {other:?}"),
        };

        assert!(!is_format_mismatch(&message), "{message}");
        assert!(matches!(
            classify("yt:abc", real),
            AppError::Permanent { code: Some(404), .. }
        ));
    }

    #[test]
    fn bot_wall_asks_for_auth_instead_of_retrying() {
        let error = classify(
            "yt:abc",
            InnertubeError::AuthenticationRequired("sign in to confirm".into()),
        );
        assert!(error.is_auth());
    }

    #[test]
    fn client_names_follow_the_spec_table() {
        assert_eq!(
            InnertubeSource::client_name(Client::WebRemix),
            Some("WEB_REMIX")
        );
        assert_eq!(
            InnertubeSource::client_name(Client::AndroidVr),
            Some("ANDROID_VR")
        );
        assert_eq!(InnertubeSource::client_name(Client::YtDlp), None);
        assert_eq!(ytmusic_alias(), "YTMUSIC");
    }
}
