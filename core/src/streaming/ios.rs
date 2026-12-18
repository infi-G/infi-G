//! Direct IOS InnerTube client source (additive, default-off —
//! DECISION #31 follow-up item 3, Riff pattern).
//!
//! Hand-rolled `youtubei/v1/player` POST with an IOS client context
//! (no vendored-session involvement), picking URL-only audio formats
//! with AAC/MP4 preferred (DECISION #16 spirit) and highest bitrate
//! within the preferred family. Prepended by `default_sources_with_ytdlp`
//! ahead of the crate clients, matching Riff's resolve order.
//! The Opus second pass keeps the trait default (`no_opus_format`).

use serde_json::{json, Value};

use crate::error::AppError;
use crate::streaming::resolve::{unavailable, BoxFuture, Client, StreamSource};

const IOS_USER_AGENT: &str = "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";

/// Direct IOS player-API resolve source.
pub struct IosSource {
    client: reqwest::Client,
    base_url: String,
}

impl IosSource {
    pub fn new() -> Self {
        Self::with_base_url("https://www.youtube.com".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: reqwest::Client::builder()
                .user_agent(IOS_USER_AGENT)
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }

    fn transient(track_id: &str, detail: &str) -> AppError {
        AppError::transient(
            crate::error::ErrorSource::Streaming,
            format!("ios: {track_id} ({detail})"),
        )
    }
}

impl Default for IosSource {
    fn default() -> Self {
        Self::new()
    }
}

fn video_id_of(track_id: &str) -> Option<&str> {
    let candidate = track_id.strip_prefix("yt:").unwrap_or(track_id);
    if candidate.len() == 11
        && candidate
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        Some(candidate)
    } else {
        None
    }
}

/// Pick the audio URL from a player response: URL-only audio formats,
/// MP4/AAC family preferred, highest bitrate within the family,
/// itag-18 muxed last. Pure, tested.
pub fn pick_audio_url(player: &Value) -> Option<String> {
    let status = player
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        .unwrap_or("");
    if status != "OK" {
        return None;
    }
    let mut audio: Vec<&Value> = Vec::new();
    for key in ["streamingData/adaptiveFormats", "streamingData/formats"] {
        if let Some(formats) = player.pointer(&format!("/{key}")).and_then(Value::as_array) {
            for format in formats {
                let has_url = format.get("url").and_then(Value::as_str).is_some_and(|u| !u.is_empty());
                let no_cipher = format.get("signatureCipher").is_none()
                    && format.get("cipher").is_none();
                let is_audio = format
                    .get("mimeType")
                    .and_then(Value::as_str)
                    .is_some_and(|mime| mime.starts_with("audio/"));
                if has_url && no_cipher && is_audio {
                    audio.push(format);
                }
            }
        }
    }
    let by_bitrate = |a: &&Value, b: &&Value| {
        b.get("bitrate")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .cmp(&a.get("bitrate").and_then(Value::as_i64).unwrap_or(0))
    };
    let is_mp4 = |format: &Value| {
        format
            .get("mimeType")
            .and_then(Value::as_str)
            .unwrap_or("")
            .contains("mp4")
    };
    let mut mp4: Vec<&Value> = audio.iter().filter(|f| is_mp4(f)).copied().collect();
    if !mp4.is_empty() {
        mp4.sort_by(by_bitrate);
        return mp4[0].get("url").and_then(Value::as_str).map(str::to_owned);
    }
    audio.sort_by(by_bitrate);
    if let Some(best) = audio.first() {
        return best.get("url").and_then(Value::as_str).map(str::to_owned);
    }
    player
        .pointer("/streamingData/formats")
        .and_then(Value::as_array)
        .iter()
        .flat_map(|formats| formats.iter())
        .find(|format| format.get("itag").and_then(Value::as_i64) == Some(18))
        .and_then(|format| format.get("url"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

impl StreamSource for IosSource {
    fn client(&self) -> Client {
        Client::Ios
    }

    fn resolve<'a>(
        &'a self,
        track_id: &'a str,
    ) -> BoxFuture<'a, Result<String, AppError>> {
        Box::pin(async move {
            let Some(video_id) = video_id_of(track_id) else {
                return Err(Self::transient(track_id, "not a youtube id"));
            };
            let body = json!({
                "videoId": video_id,
                "context": {
                    "client": {
                        "clientName": "IOS",
                        "clientVersion": "20.10.4",
                        "deviceMake": "Apple",
                        "deviceModel": "iPhone16,2",
                        "osName": "iOS",
                        "osVersion": "18.3.2.22D60",
                        "hl": "en",
                        "gl": "US",
                    }
                },
                "contentCheckOk": true,
                "racyCheckOk": true,
            });
            let response = self
                .client
                .post(format!("{}/youtubei/v1/player?prettyPrint=false", self.base_url))
                .header("X-Goog-Api-Format-Version", "2")
                .header("User-Agent", IOS_USER_AGENT)
                .json(&body)
                .send()
                .await
                .map_err(|_| Self::transient(track_id, "request failed"))?;
            if !response.status().is_success() {
                let status = response.status().as_u16();
                return Err(Self::transient(track_id, &format!("http {status}")));
            }
            let player: Value = response
                .json()
                .await
                .map_err(|_| Self::transient(track_id, "invalid response"))?;
            let status = player
                .pointer("/playabilityStatus/status")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            match pick_audio_url(&player) {
                Some(url) => Ok(url),
                None if status == "UNPLAYABLE" || status == "ERROR" => {
                    Err(unavailable(track_id))
                }
                None => Err(Self::transient(track_id, "no playable audio format")),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::http::serve_sequence;

    #[test]
    fn pick_prefers_mp4_aac_over_higher_bitrate_opus() {
        let player = json!({
            "playabilityStatus": {"status": "OK"},
            "streamingData": {
                "adaptiveFormats": [
                    {"mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 160000, "url": "https://x/opus"},
                    {"mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 128000, "url": "https://x/aac"},
                    {"mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 48000, "url": "https://x/aac-low"},
                    {"mimeType": "audio/mp4", "bitrate": 999000, "signatureCipher": "ciphered", "url": "https://x/bad"}
                ],
                "formats": []
            }
        });
        assert_eq!(pick_audio_url(&player).as_deref(), Some("https://x/aac"));
    }

    #[tokio::test]
    async fn resolve_posts_player_and_returns_aac_url() {
        let body = br#"{"playabilityStatus":{"status":"OK"},"streamingData":{"adaptiveFormats":[{"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":128000,"url":"https://x/aac"}],"formats":[]}}"#;
        let server = serve_sequence(vec![body.to_vec()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let source = IosSource::with_base_url(base);
        let url = source.resolve("yt:dQw4w9WgXcQ").await.expect("resolve");
        assert_eq!(url, "https://x/aac");
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1);
    }

    #[tokio::test]
    async fn unplayable_is_permanent_unavailable() {
        let body = br#"{"playabilityStatus":{"status":"UNPLAYABLE"},"streamingData":{}}"#;
        let server = serve_sequence(vec![body.to_vec()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let source = IosSource::with_base_url(base);
        let error = source.resolve("dQw4w9WgXcQ").await.expect_err("must fail");
        assert!(matches!(error, AppError::Permanent { .. }), "{error:?}");
    }
}
