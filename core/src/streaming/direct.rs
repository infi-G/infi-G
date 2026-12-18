//! Direct YouTube InnerTube source, in Riff 0.8.2's resolve order.
//!
//! Riff's `getVr` chain: VISIONOS first, then ANDROID_VR, then
//! TVHTML5_SIMPLY_EMBEDDED_PLAYER. Every candidate stream URL is verified
//! with a playback-like ranged GET before it is returned, so the playback
//! engine never receives a URL that googlevideo refuses (IOS URLs carry
//! `c=IOS` and always answer 403; Riff rejects them too).
//!
//! The player request sends the client's own context, headers
//! (`X-YouTube-Client-Name`, `X-YouTube-Client-Version`,
//! `X-Goog-Api-Format-Version: 2`) and a web-session `visitorData`.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::error::AppError;
use crate::streaming::resolve::{unavailable, BoxFuture, Client, StreamSource};

const WEB_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const ANDROID_VR_UA: &str = "com.google.android.apps.youtube.vr.oculus/1.61.48 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip";
const TV_UA: &str = "Mozilla/5.0 (SMART-TV; LINUX; Tizen 6.5) AppleWebKit/537.36 (KHTML, like Gecko) 85.0.4183.93/6.5 TV Safari/537.36";

const VISITOR_TTL: Duration = Duration::from_secs(25 * 60);

/// One InnerTube client description used to ask for a stream.
struct DirectClient {
    name: &'static str,
    client_id: &'static str,
    version: &'static str,
    user_agent: &'static str,
    device_make: Option<&'static str>,
    device_model: Option<&'static str>,
    os_name: Option<&'static str>,
    os_version: Option<&'static str>,
    android_sdk: Option<i64>,
    embedded: bool,
}

const VISIONOS: DirectClient = DirectClient {
    name: "VISIONOS",
    client_id: "101",
    version: "1.02",
    user_agent: VISIONOS_UA,
    device_make: Some("Apple"),
    device_model: Some("RealityDevice17,1"),
    os_name: Some("visionOS"),
    os_version: Some("26.5.23O471"),
    android_sdk: None,
    embedded: false,
};

const ANDROID_VR: DirectClient = DirectClient {
    name: "ANDROID_VR",
    client_id: "28",
    version: "1.61.48",
    user_agent: ANDROID_VR_UA,
    device_make: Some("Oculus"),
    device_model: Some("Quest 3"),
    os_name: Some("Android"),
    os_version: Some("12L"),
    android_sdk: Some(32),
    embedded: false,
};

const TV_EMBEDDED: DirectClient = DirectClient {
    name: "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
    client_id: "85",
    version: "2.0",
    user_agent: TV_UA,
    device_make: None,
    device_model: None,
    os_name: None,
    os_version: None,
    android_sdk: None,
    embedded: true,
};

/// Direct InnerTube resolve source (Riff 0.8.2 `getVr` order).
pub struct DirectYtSource {
    client: reqwest::Client,
    base_url: String,
    visitor: tokio::sync::Mutex<Option<(String, Instant)>>,
    verify_streams: bool,
}

impl DirectYtSource {
    pub fn new() -> Self {
        Self::with_base_url("https://www.youtube.com".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(20))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            base_url: base_url.trim_end_matches('/').to_owned(),
            visitor: tokio::sync::Mutex::new(None),
            verify_streams: true,
        }
    }

    /// Test helper: skip the ranged stream check for canned stream URLs.
    #[cfg(test)]
    fn skip_verification(mut self) -> Self {
        self.verify_streams = false;
        self
    }

    fn transient(track_id: &str, detail: &str) -> AppError {
        AppError::transient(
            crate::error::ErrorSource::Streaming,
            format!("direct: {track_id} ({detail})"),
        )
    }

    async fn visitor_data(&self, force: bool) -> Option<String> {
        let mut guard = self.visitor.lock().await;
        if !force {
            if let Some((data, at)) = guard.as_ref() {
                if at.elapsed() < VISITOR_TTL {
                    return Some(data.clone());
                }
            }
        }
        let url = format!(
            "{}/watch?bpctr=9999999999&has_verified=1&v=dQw4w9WgXcQ",
            self.base_url
        );
        let response = self
            .client
            .get(url)
            .header(reqwest::header::USER_AGENT, WEB_UA)
            .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return guard.as_ref().map(|(data, _)| data.clone());
        }
        let html = response.text().await.ok()?;
        let data = extract_visitor_data(&html)?;
        *guard = Some((data.clone(), Instant::now()));
        Some(data)
    }

    /// Ask one client for stream URLs and return the first one that answers
    /// a playback-like ranged GET with 200/206.
    async fn try_client(
        &self,
        _track_id: &str,
        video_id: &str,
        client: &DirectClient,
        visitor: Option<&str>,
    ) -> Result<String, AttemptError> {
        let mut ctx_client = json!({
            "clientName": client.name,
            "clientVersion": client.version,
            "userAgent": client.user_agent,
            "hl": "en",
            "gl": "US",
        });
        if let Some(vd) = visitor {
            ctx_client["visitorData"] = json!(vd);
        }
        if let Some(value) = client.device_make {
            ctx_client["deviceMake"] = json!(value);
        }
        if let Some(value) = client.device_model {
            ctx_client["deviceModel"] = json!(value);
        }
        if let Some(value) = client.os_name {
            ctx_client["osName"] = json!(value);
        }
        if let Some(value) = client.os_version {
            ctx_client["osVersion"] = json!(value);
        }
        if let Some(value) = client.android_sdk {
            ctx_client["androidSdkVersion"] = json!(value);
        }
        let mut context = json!({ "client": ctx_client });
        if client.embedded {
            context["thirdParty"] = json!({ "embedUrl": "https://www.youtube.com/" });
        }
        let body = json!({
            "videoId": video_id,
            "context": context,
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        let url = format!(
            "{}/youtubei/v1/player?prettyPrint=false",
            self.base_url
        );
        let mut request = self
            .client
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::USER_AGENT, client.user_agent)
            .header("X-Goog-Api-Format-Version", "2")
            .header("X-YouTube-Client-Name", client.client_id)
            .header("X-YouTube-Client-Version", client.version);
        if let Some(vd) = visitor {
            request = request.header("X-Goog-Visitor-Id", vd);
        }
        let response = request
            .json(&body)
            .send()
            .await
            .map_err(|_| AttemptError::Transient("request failed".to_owned()))?;
        if !response.status().is_success() {
            return Err(AttemptError::Transient(format!(
                "http {}",
                response.status().as_u16()
            )));
        }
        let player: Value = response
            .json()
            .await
            .map_err(|_| AttemptError::Transient("invalid response".to_owned()))?;

        let status = player
            .pointer("/playabilityStatus/status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let reason = player
            .pointer("/playabilityStatus/reason")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let candidates = audio_urls(&player);
        if candidates.is_empty() {
            if status == "UNPLAYABLE" || status == "ERROR" {
                return Err(AttemptError::Unavailable);
            }
            if status == "LOGIN_REQUIRED" || status.is_empty() {
                return Err(AttemptError::Transient(format!(
                    "{status} {reason}",
                    status = client.name,
                    reason = if reason.is_empty() { "login required" } else { reason.as_str() }
                )));
            }
            return Err(AttemptError::Transient(format!("no audio formats ({status})")));
        }

        if !self.verify_streams {
            return Ok(candidates[0].clone());
        }
        for candidate in candidates {
            if self.stream_ok(&candidate, client.user_agent).await {
                return Ok(candidate);
            }
        }
        Err(AttemptError::Transient("stream refused".to_owned()))
    }

    async fn stream_ok(&self, url: &str, user_agent: &str) -> bool {
        if url.contains(".m3u8") {
            return true;
        }
        let parsed = reqwest::Url::parse(url).ok();
        let is_googlevideo = parsed
            .as_ref()
            .and_then(|parsed| parsed.host_str().map(str::to_ascii_lowercase))
            .is_some_and(|host| host == "googlevideo.com" || host.ends_with(".googlevideo.com"));
        if is_googlevideo && is_ios_googlevideo(url) {
            return false;
        }
        // Probe the same open-ended request playback starts with. Some
        // googlevideo URLs still answer a tiny bytes=0-1023 probe with 206 and
        // then refuse every byte of real playback with 403.
        match self
            .client
            .get(url)
            .header(reqwest::header::RANGE, "bytes=0-")
            .header(reqwest::header::USER_AGENT, user_agent)
            .header(reqwest::header::ACCEPT, "*/*")
            .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(response) => matches!(
                response.status(),
                reqwest::StatusCode::OK | reqwest::StatusCode::PARTIAL_CONTENT
            ),
            Err(_) => false,
        }
    }
}

impl Default for DirectYtSource {
    fn default() -> Self {
        Self::new()
    }
}

enum AttemptError {
    /// The video itself is gone: every client agrees it is unavailable.
    Unavailable,
    /// Network, bot wall, or a refused stream: the chain may still try the
    /// next source (yt-dlp).
    Transient(String),
}

/// Riff rejects googlevideo URLs signed for the IOS client outright: they
/// always answer 403 to playback requests.
fn is_ios_googlevideo(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    let is_googlevideo = parsed
        .host_str()
        .map(str::to_ascii_lowercase)
        .is_some_and(|host| host == "googlevideo.com" || host.ends_with(".googlevideo.com"));
    is_googlevideo
        && parsed
            .query_pairs()
            .any(|(key, value)| key == "c" && value.eq_ignore_ascii_case("IOS"))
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

/// Find the `visitorData` value in a YouTube watch page.
fn extract_visitor_data(html: &str) -> Option<String> {
    let marker = "\"visitorData\"";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    let value = &rest[..end];
    if value.len() >= 80 && !value.contains('\\') {
        Some(value.to_owned())
    } else {
        None
    }
}

/// Audio URLs from a player response, best first. AAC/MP4 is preferred over
/// Opus (DECISION #16 spirit), highest bitrate first inside each family;
/// URL-only formats that carry no cipher only. Muxed itag 18 is last.
pub fn audio_urls(player: &Value) -> Vec<String> {
    let status = player
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        .unwrap_or("");
    if status != "OK" {
        return Vec::new();
    }
    let mut audio: Vec<&Value> = Vec::new();
    if let Some(formats) = player
        .pointer("/streamingData/adaptiveFormats")
        .and_then(Value::as_array)
    {
        for format in formats {
            let has_url = format
                .get("url")
                .and_then(Value::as_str)
                .is_some_and(|u| !u.is_empty());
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
    mp4.sort_by(by_bitrate);
    let mut other: Vec<&Value> = audio.iter().filter(|f| !is_mp4(f)).copied().collect();
    other.sort_by(by_bitrate);

    let mut urls: Vec<String> = Vec::new();
    for format in mp4.into_iter().chain(other) {
        if let Some(url) = format.get("url").and_then(Value::as_str) {
            urls.push(url.to_owned());
        }
    }
    if let Some(formats) = player
        .pointer("/streamingData/formats")
        .and_then(Value::as_array)
    {
        for format in formats {
            if format.get("itag").and_then(Value::as_i64) == Some(18)
                && format.get("signatureCipher").is_none()
                && format.get("cipher").is_none()
            {
                if let Some(url) = format.get("url").and_then(Value::as_str) {
                    urls.push(url.to_owned());
                }
            }
        }
    }
    urls
}

/// Pick the first audio URL from a player response. Pure, tested.
#[cfg(test)]
pub fn pick_audio_url(player: &Value) -> Option<String> {
    audio_urls(player).into_iter().next()
}

impl StreamSource for DirectYtSource {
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
            let mut visitor = self.visitor_data(false).await;
            let mut failures: Vec<String> = Vec::new();
            let mut all_unavailable = true;
            for client in [&VISIONOS, &ANDROID_VR, &TV_EMBEDDED] {
                let mut attempt = self
                    .try_client(track_id, video_id, client, visitor.as_deref())
                    .await;
                // A stale visitor can turn VISIONOS into a bot wall, and the
                // CDN can refuse the verified stream with 403. Get a fresh
                // visitor and try the same client once more before falling
                // through to the next client.
                if client.name == VISIONOS.name {
                    if let Err(AttemptError::Transient(msg)) = &attempt {
                        if msg.contains("LOGIN_REQUIRED")
                            || msg.to_ascii_lowercase().contains("bot")
                            || msg.contains("stream refused")
                        {
                            visitor = self.visitor_data(true).await;
                            attempt = self
                                .try_client(track_id, video_id, client, visitor.as_deref())
                                .await;
                        }
                    }
                }
                match attempt {
                    Ok(url) => return Ok(url),
                    Err(AttemptError::Unavailable) => {
                        failures.push(format!("{}: unavailable", client.name));
                    }
                    Err(AttemptError::Transient(msg)) => {
                        all_unavailable = false;
                        failures.push(format!("{}: {msg}", client.name));
                    }
                }
            }
            if all_unavailable {
                Err(unavailable(track_id))
            } else {
                Err(Self::transient(track_id, &failures.join("; ")))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::http::serve_sequence;
    use std::sync::Arc;

    fn visitor_page() -> Vec<u8> {
        let data = "A".repeat(96);
        format!("\"visitorData\":\"{data}\"").into_bytes()
    }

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
        assert_eq!(audio_urls(&player), vec![
            "https://x/aac".to_owned(),
            "https://x/aac-low".to_owned(),
            "https://x/opus".to_owned()
        ]);
    }

    #[test]
    fn visitor_data_is_extracted_from_watch_page() {
        let data = "B".repeat(100);
        let html = format!("prefix \"visitorData\" : \"{data}\" suffix");
        assert_eq!(extract_visitor_data(&html), Some(data));
        assert_eq!(extract_visitor_data("\"visitorData\":\"short\""), None);
    }

    #[tokio::test]
    async fn resolve_gets_visitor_posts_player_and_returns_aac_url() {
        let player = br#"{"playabilityStatus":{"status":"OK"},"streamingData":{"adaptiveFormats":[{"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":128000,"url":"https://x/aac"}],"formats":[]}}"#;
        let server = serve_sequence(vec![visitor_page(), player.to_vec()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let source = DirectYtSource::with_base_url(base).skip_verification();
        let url = source.resolve("yt:dQw4w9WgXcQ").await.expect("resolve");
        assert_eq!(url, "https://x/aac");
        assert_eq!(server.ranges.lock().expect("ranges").len(), 2);
    }

    #[tokio::test]
    async fn unplayable_is_permanent_unavailable() {
        let body = br#"{"playabilityStatus":{"status":"UNPLAYABLE"},"streamingData":{}}"#;
        let server = serve_sequence(vec![b"no visitor here".to_vec(), body.to_vec()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let source = DirectYtSource::with_base_url(base);
        let error = source.resolve("dQw4w9WgXcQ").await.expect_err("must fail");
        assert!(matches!(error, AppError::Permanent { .. }), "{error:?}");
    }

    #[test]
    fn googlevideo_c_ios_is_rejected_even_if_a_probe_would_answer() {
        assert!(is_ios_googlevideo("https://rr1---sn.googlevideo.com/videoplayback?c=IOS&itag=140"));
        assert!(is_ios_googlevideo("https://rr1---sn.googlevideo.com/videoplayback?c=ios"));
        assert!(!is_ios_googlevideo("https://rr1---sn.googlevideo.com/videoplayback?c=VISIONOS"));
    }

    #[derive(Default)]
    struct DirectHits {
        visitor_requests: u32,
        player_requests: u32,
        stream_ranges: Vec<String>,
    }

    fn scripted_direct_server() -> (String, Arc<std::sync::Mutex<DirectHits>>) {
        use std::io::{Read, Write};
        use std::net::{TcpListener, TcpStream};
        use std::sync::Mutex;

        fn read_request(stream: &mut TcpStream) -> String {
            let mut bytes = Vec::new();
            let mut byte = [0u8; 1];
            while !bytes.ends_with(b"\r\n\r\n") {
                match stream.read(&mut byte) {
                    Ok(1) => bytes.push(byte[0]),
                    _ => break,
                }
            }
            let request = String::from_utf8_lossy(&bytes).into_owned();
            let content_length: usize = request
                .lines()
                .find_map(|line| {
                    let lower = line.to_ascii_lowercase();
                    lower
                        .strip_prefix("content-length:")
                        .and_then(|value| value.trim().parse().ok())
                })
                .unwrap_or(0);
            if content_length > 0 {
                let mut body = vec![0u8; content_length];
                let _ = stream.read_exact(&mut body);
            }
            request
        }

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind scripted direct server");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let hits = Arc::new(Mutex::new(DirectHits::default()));
        let shared = Arc::clone(&hits);
        let server_base = base.clone();
        std::thread::spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else { break };
                let request = read_request(&mut stream);
                let target = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_owned();
                let range = request
                    .lines()
                    .find(|line| line.to_ascii_lowercase().starts_with("range:"))
                    .unwrap_or("")
                    .to_ascii_lowercase();

                let (status, content_type, body) = if target.starts_with("/watch") {
                    let number = {
                        let mut hits = shared.lock().expect("hits");
                        hits.visitor_requests += 1;
                        hits.visitor_requests
                    };
                    let data = if number == 1 {
                        "A".repeat(96)
                    } else {
                        "B".repeat(96)
                    };
                    (
                        200,
                        "text/html",
                        format!("\"visitorData\":\"{data}\""),
                    )
                } else if target.starts_with("/youtubei/v1/player") {
                    let number = {
                        let mut hits = shared.lock().expect("hits");
                        hits.player_requests += 1;
                        hits.player_requests
                    };
                    let stream = if number == 1 { "bad" } else { "good" };
                    let url = format!("{server_base}/stream?c=VISIONOS&{stream}=1");
                    (
                        200,
                        "application/json",
                        format!(
                            r#"{{"playabilityStatus":{{"status":"OK"}},"streamingData":{{"adaptiveFormats":[{{"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":128000,"url":"{url}"}}],"formats":[]}}}}"#
                        ),
                    )
                } else if target.starts_with("/stream") {
                    shared
                        .lock()
                        .expect("hits")
                        .stream_ranges
                        .push(range.clone());
                    let refused = target.contains("bad=1") && range != "range: bytes=0-1023";
                    if refused {
                        (403, "text/plain", String::new())
                    } else {
                        (206, "audio/mp4", "audio".to_owned())
                    }
                } else {
                    (404, "text/plain", String::new())
                };

                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} Scripted\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(body.as_bytes());
            }
        });
        (base, hits)
    }

    #[tokio::test]
    async fn restricted_stream_is_rejected_and_retried_with_fresh_visitor() {
        let (base, hits) = scripted_direct_server();
        let source = DirectYtSource::with_base_url(base);

        let url = source.resolve("yt:dQw4w9WgXcQ").await.expect("resolve");

        assert!(url.ends_with("/stream?c=VISIONOS&good=1"), "resolved {url}");
        let hits = hits.lock().expect("hits");
        assert_eq!(hits.visitor_requests, 2, "a fresh visitorData was fetched");
        assert_eq!(hits.player_requests, 2, "VISIONOS was retried once");
        assert!(
            hits.stream_ranges.iter().any(|range| range == "range: bytes=0-"),
            "verification must probe the playback range: {:?}",
            hits.stream_ranges
        );
    }
}
