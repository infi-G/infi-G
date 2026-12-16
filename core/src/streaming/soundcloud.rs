//! SoundCloud stream source (additive, default-off — DECISION #31
//! follow-up item 3, Riff pattern).
//!
//! Not in `Client::CHAIN`: appended by `default_sources_with_ytdlp`
//! only when `INFI_G_SOUNDSCLOUD=1`. Accepts a SoundCloud URL, a
//! numeric track id, or a free-text search query (`"Artist Title"`)
//! as its `track_id`. A bare 11-character YouTube id is refused
//! instantly (transient) so the chain advances without a wasted
//! search.
//!
//! The web `client_id` is scraped from soundcloud.com's JS bundles
//! (30-minute cache, refresh-and-retry once on 401/403) — no borrowed
//! or hardcoded credential is shipped. Preview/DRM transcoding URLs
//! are rejected. Error strings never contain URLs or credentials.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::error::{AppError, ErrorSource};
use crate::lyrics::providers::http_client;
use crate::streaming::resolve::{BoxFuture, Client, StreamSource};

const CLIENT_ID_TTL: Duration = Duration::from_secs(30 * 60);

struct CachedClientId {
    id: String,
    fetched_at: Instant,
}

/// SoundCloud resolve source (api-v2).
pub struct SoundCloudSource {
    client: reqwest::Client,
    base_url: String,
    web_url: String,
    client_id: Arc<Mutex<Option<CachedClientId>>>,
    /// When false, never scrape (tests inject a client id instead).
    scrape: bool,
}

impl SoundCloudSource {
    pub fn new() -> Self {
        Self::with_bases("https://api-v2.soundcloud.com".to_owned(), "https://soundcloud.com".to_owned(), None)
    }

    pub fn with_bases(base_url: String, web_url: String, injected_client_id: Option<String>) -> Self {
        let cached = injected_client_id.map(|id| CachedClientId {
            id,
            fetched_at: Instant::now(),
        });
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            web_url: web_url.trim_end_matches('/').to_owned(),
            client_id: Arc::new(Mutex::new(cached)),
            scrape: true,
        }
    }

    /// Test constructor: injected client id, scraping disabled.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn with_client_id(base_url: String, client_id: &str) -> Self {
        let mut source = Self::with_bases(base_url, String::new(), Some(client_id.to_owned()));
        source.scrape = false;
        source
    }

    fn transient(detail: &str) -> AppError {
        AppError::transient(ErrorSource::Streaming, format!("soundcloud: {detail}"))
    }

    async fn ensure_client_id(&self, force_refresh: bool) -> Result<String, AppError> {
        {
            let held = self.client_id.lock().expect("client id lock");
            if !force_refresh {
                if let Some(cached) = held.as_ref() {
                    if cached.fetched_at.elapsed() < CLIENT_ID_TTL {
                        return Ok(cached.id.clone());
                    }
                }
            }
        }
        if !self.scrape {
            // Injected id is stale by age, but tests pin it; reuse it.
            let held = self.client_id.lock().expect("client id lock");
            return held
                .as_ref()
                .map(|cached| cached.id.clone())
                .ok_or_else(|| Self::transient("no client id available"));
        }
        let scraped = self.scrape_client_id().await?;
        *self.client_id.lock().expect("client id lock") = Some(CachedClientId {
            id: scraped.clone(),
            fetched_at: Instant::now(),
        });
        Ok(scraped)
    }

    async fn scrape_client_id(&self) -> Result<String, AppError> {
        let html = self
            .client
            .get(&self.web_url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0.0.0 Safari/537.36")
            .send()
            .await
            .map_err(|_| Self::transient("web page fetch failed"))?
            .text()
            .await
            .map_err(|_| Self::transient("web page read failed"))?;
        // Script URLs are the quoted strings around each asset marker.
        let mut urls: Vec<String> = Vec::new();
        let mut rest = html.as_str();
        while let Some(pos) = rest.find("a-v2.sndcdn.com/assets/") {
            let start = rest[..pos].rfind('"').map(|q| q + 1).unwrap_or(pos);
            let after = &rest[pos..];
            let end = after.find('"').unwrap_or(after.len());
            urls.push(format!("https://{}", &after[..end]));
            let _ = start;
            rest = &after[end..];
        }
        for url in urls.iter().rev().take(5) {
            let Ok(js) = self.client.get(url).send().await else { continue };
            let Ok(js) = js.text().await else { continue };
            if let Some(id) = extract_client_id(&js) {
                return Ok(id);
            }
        }
        Err(Self::transient("could not discover client id"))
    }

    async fn get_json(&self, url: &str) -> Result<Value, AppError> {
        let response = self
            .client
            .get(url)
            .header("User-Agent", "Mozilla/5.0")
            .send()
            .await
            .map_err(|_| Self::transient("request failed"))?;
        let status = response.status().as_u16();
        if status == 401 || status == 403 {
            return Err(AppError::auth(
                ErrorSource::Streaming,
                "soundcloud: client id rejected".to_owned(),
                crate::error::AuthAction::EnableProxy,
            ));
        }
        if !(200..300).contains(&status) {
            return Err(Self::transient(&format!("http {status}")));
        }
        response
            .json()
            .await
            .map_err(|_| Self::transient("invalid response"))
    }

    async fn api_get(&self, path_and_query_tail: String) -> Result<Value, AppError> {
        for attempt in 0..2 {
            let client_id = self.ensure_client_id(attempt > 0).await?;
            let separator = if path_and_query_tail.contains('?') { '&' } else { '?' };
            let url = format!(
                "{}/{}{}client_id={}",
                self.base_url, path_and_query_tail, separator, client_id
            );
            match self.get_json(&url).await {
                Ok(value) => return Ok(value),
                Err(error) if attempt == 0 && error.is_auth() => continue,
                Err(error) => return Err(error),
            }
        }
        Err(Self::transient("client id rejected"))
    }

    async fn resolve_track(&self, track_id: &str) -> Result<Value, AppError> {
        if track_id.contains("soundcloud.com") {
            let encoded = percent_encode(track_id);
            return self.api_get(format!("resolve?url={encoded}")).await;
        }
        if track_id.chars().all(|ch| ch.is_ascii_digit()) && track_id.len() >= 6 {
            return self.api_get(format!("tracks/{track_id}")).await;
        }
        // Free-text search (the cross-platform fallback shape).
        let encoded = percent_encode(track_id);
        let search = self
            .api_get(format!("search/tracks?q={encoded}&limit=5"))
            .await?;
        let collection = search
            .get("collection")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let pick = collection
            .iter()
            .find(|track| {
                track.get("policy").and_then(Value::as_str) != Some("SNIP")
                    && track.get("duration").and_then(Value::as_i64).unwrap_or(0) > 30_000
                    && track.get("snipped").and_then(Value::as_bool) != Some(true)
            })
            .or_else(|| collection.first())
            .ok_or_else(|| Self::transient("no matching track"))?;
        Ok(pick.clone())
    }

    async fn resolve_transcoding(&self, track: &Value) -> Result<String, AppError> {
        let transcodings = track
            .pointer("/media/transcodings")
            .and_then(Value::as_array)
            .ok_or_else(|| Self::transient("no transcodings"))?;
        let usable: Vec<&Value> = transcodings
            .iter()
            .filter(|t| t.get("snipped").and_then(Value::as_bool) != Some(true))
            .collect();
        let chosen = usable
            .iter()
            .find(|t| t.pointer("/format/protocol").and_then(Value::as_str) == Some("progressive"))
            .or_else(|| {
                usable.iter().find(|t| {
                    t.pointer("/format/protocol").and_then(Value::as_str) == Some("hls")
                        && !t.pointer("/format/mime_type")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains("encrypted")
                })
            })
            .or_else(|| usable.first())
            .ok_or_else(|| Self::transient("no usable transcoding"))?;
        let transcoding_url = chosen
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| Self::transient("transcoding has no url"))?
            .to_owned();
        let client_id = self.ensure_client_id(false).await?;
        let separator = if transcoding_url.contains('?') { '&' } else { '?' };
        let mut full = format!("{transcoding_url}{separator}client_id={client_id}");
        if let Some(auth) = track.get("track_authorization").and_then(Value::as_str) {
            full.push_str(&format!("&track_authorization={}", percent_encode(auth)));
        }
        let resolved = self.get_json(&full).await?;
        let url = resolved
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| Self::transient("no stream url"))?;
        if url.contains("/preview/") || url.contains("cf-preview-media") {
            return Err(Self::transient("preview stream rejected"));
        }
        Ok(url.to_owned())
    }
}

impl Default for SoundCloudSource {
    fn default() -> Self {
        Self::new()
    }
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Find a 32-char `client_id` value in bundle JS (no regex crate).
fn extract_client_id(js: &str) -> Option<String> {
    let mut rest = js;
    while let Some(pos) = rest.find("client_id") {
        let after = &rest[pos + "client_id".len()..];
        let trimmed = after.trim_start_matches([':', '=', ' ', '\t']);
        let quoted = trimmed.strip_prefix('"').or_else(|| trimmed.strip_prefix('\''))?;
        let candidate: String = quoted.chars().take(40).collect();
        let token: String = candidate
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric())
            .collect();
        if token.len() == 32 {
            return Some(token);
        }
        rest = &rest[pos + "client_id".len()..];
    }
    None
}

fn looks_like_youtube_id(input: &str) -> bool {
    let candidate = input.strip_prefix("yt:").unwrap_or(input);
    candidate.len() == 11
        && candidate
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

impl StreamSource for SoundCloudSource {
    fn client(&self) -> Client {
        Client::SoundCloud
    }

    fn resolve<'a>(
        &'a self,
        track_id: &'a str,
    ) -> BoxFuture<'a, Result<String, AppError>> {
        Box::pin(async move {
            if looks_like_youtube_id(track_id) {
                // A bare YouTube id means nothing to SoundCloud; fail
                // transiently at once so the chain advances cleanly.
                return Err(Self::transient("not a soundcloud track"));
            }
            let track = self.resolve_track(track_id).await?;
            self.resolve_transcoding(&track).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::http::serve_sequence;

    const CID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn client_id_extraction_from_bundle_js() {
        let js = "const x={client_id:\"0123456789abcdef0123456789abcdef\",other:1}";
        assert_eq!(extract_client_id(js).as_deref(), Some(CID));
        assert_eq!(extract_client_id("var client_id='short';"), None);
        assert_eq!(extract_client_id("nothing here"), None);
    }

    #[tokio::test]
    async fn youtube_ids_are_refused_without_requests() {
        let server = serve_sequence(vec![b"{}".to_vec()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let source = SoundCloudSource::with_client_id(base, CID);
        let error = source.resolve("dQw4w9WgXcQ").await.expect_err("must refuse");
        assert!(error.is_transient(), "{error:?}");
        assert_eq!(server.ranges.lock().expect("ranges").len(), 0);
    }

    #[tokio::test]
    async fn search_then_transcoding_resolution() {
        // The transcoding URL in the search fixture must point back
        // at a test server (it is fetched for real by the resolver).
        let transcode_body = br#"{"url":"https://example.test/stream.mp3"}"#;
        let final_server = serve_sequence(vec![transcode_body.to_vec()]);
        let final_base = final_server.url.trim_end_matches("/audio").to_owned();
        let full_search = serde_json::to_string(&serde_json::json!({
            "collection": [{
                "policy": "ALLOW",
                "duration": 213000,
                "snipped": false,
                "track_authorization": "tok123",
                "media": { "transcodings": [{
                    "url": format!("{final_base}/transcoding"),
                    "format": { "protocol": "progressive", "mime_type": "audio/mpeg" }
                }] }
            }]
        })).expect("fixture json");
        let server = serve_sequence(vec![full_search.into_bytes()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let source = SoundCloudSource::with_client_id(base, CID);
        let url = source.resolve("Some Artist Some Title").await.expect("resolve");
        assert_eq!(url, "https://example.test/stream.mp3");
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1, "search");
        assert_eq!(final_server.ranges.lock().expect("ranges").len(), 1, "transcoding");
    }
}
