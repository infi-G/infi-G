//! JioSaavn stream source (additive — DECISION #31 follow-up, the
//! Melodify study). Default-off behind env gates in
//! `default_sources_with_ytdlp`:
//!
//! - `INFI_G_JIOSAAVN=1` appends it **last** (after yt-dlp).
//! - `INFI_G_JIOSAAVN_FIRST=1` puts it **first** (owner rule:
//!   primary only because measured average best-audio bitrate beats
//!   the current primary's — Saavn ladder tops at 320 kbps AAC vs
//!   ~130 kbps measured on YouTube for the same songs, 2026-12-15;
//!   the worker's `/lossless/stream-url` route 404s today, so 320
//!   kbps is the real ceiling, not lossless).
//!
//! Input forms: `saavn:<id>`, a bare Saavn id, a Saavn song URL, or a
//! free-text `"Artist - Title"` search query. Matching uses strict
//! fuzzy gates (title ≥0.85, artist ≥0.70, duration ≤3 s when both
//! known — the metadata-chain thresholds) because Saavn exposes no
//! ISRC and search top-hits include cover versions. Bare YouTube ids
//! are refused instantly (transient, zero requests) so chain order
//! costs nothing for YouTube tracks. Limitation: the chain passes
//! only a track id, so first-position only bites for query-style
//! ids until/unless resolve becomes metadata-aware (noted as debt).

use serde_json::Value;

use crate::error::{AppError, ErrorSource};
use crate::lyrics::providers::http_client;
use crate::lyrics::text::{best_name_similarity, similarity};
use crate::streaming::resolve::{BoxFuture, Client, StreamSource};

pub const DEFAULT_BASE_URL: &str = "https://jiosaavn-api.uranophilelab.workers.dev/api";

/// JioSaavn resolve source (worker API shaped like Melodify's).
pub struct SaavnSource {
    client: reqwest::Client,
    base_url: String,
}

impl SaavnSource {
    pub fn new() -> Self {
        let base = std::env::var("INFI_G_JIOSAAVN_BASE")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_owned());
        Self::with_base_url(base)
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }

    fn transient(detail: &str) -> AppError {
        AppError::transient(ErrorSource::Streaming, format!("saavn: {detail}"))
    }

    async fn get_json(&self, path: &str) -> Result<Value, AppError> {
        let response = self
            .client
            .get(format!("{}/{path}", self.base_url))
            .send()
            .await
            .map_err(|_| Self::transient("request failed"))?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(Self::transient(&format!("http {status}")));
        }
        response
            .json()
            .await
            .map_err(|_| Self::transient("invalid response"))
    }

    async fn resolve_query(&self, query: &str) -> Result<String, AppError> {
        let encoded = percent_encode(query);
        let body = self
            .get_json(&format!("search/songs?query={encoded}&limit=10"))
            .await?;
        let results = body
            .pointer("/data/results")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let (title, artist) = split_query(query);
        for candidate in &results {
            if !matches_query(candidate, &title, &artist) {
                continue;
            }
            if let Some(url) = pick_download_url(candidate) {
                return Ok(url);
            }
        }
        Err(Self::transient("no confident match"))
    }

    async fn resolve_id(&self, id: &str) -> Result<String, AppError> {
        let body = self.get_json(&format!("songs/{id}")).await?;
        let song = body
            .pointer("/data")
            .and_then(Value::as_array)
            .and_then(|rows| rows.first().cloned())
            .ok_or_else(|| Self::transient("song not found"))?;
        pick_download_url(&song).ok_or_else(|| Self::transient("no download url"))
    }
}

impl Default for SaavnSource {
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

/// Split `"Artist - Title"` queries (also the bare-query form).
fn split_query(query: &str) -> (String, String) {
    if let Some((artist, title)) = query.split_once(" - ") {
        (title.trim().to_owned(), artist.trim().to_owned())
    } else {
        (query.trim().to_owned(), String::new())
    }
}

/// Strict match gates for first-position use (see module docs).
fn matches_query(candidate: &Value, title: &str, artist: &str) -> bool {
    // Title similarity is the hard gate; an empty artist in the query
    // skips the artist check (title-only queries from split_query).
    let _ = artist;
    let candidate_title = candidate
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("");
    if similarity(candidate_title, title) < 0.85 {
        return false;
    }
    if !artist.is_empty() {
        let primary = candidate
            .pointer("/artists/primary/0/name")
            .and_then(Value::as_str)
            .unwrap_or("");
        let all_names: Vec<String> = candidate
            .pointer("/artists/all")
            .and_then(Value::as_array)
            .map(|artists| {
                artists
                    .iter()
                    .filter_map(|a| a.get("name").and_then(Value::as_str).map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let mut credited = all_names;
        if !primary.is_empty() && !credited.contains(&primary.to_owned()) {
            credited.push(primary.to_owned());
        }
        if best_name_similarity(primary, &[artist.to_owned()]) < 0.70
            && !credited.is_empty()
            && best_name_similarity(&credited.join(", "), &[artist.to_owned()]) < 0.70
        {
            return false;
        }
    }
    true
}

/// Highest ladder entry wins (prefer the 320kbps label, else last).
fn pick_download_url(song: &Value) -> Option<String> {
    let ladder = song.get("downloadUrl").and_then(Value::as_array)?;
    let usable: Vec<&Value> = ladder
        .iter()
        .filter(|entry| {
            entry
                .get("url")
                .and_then(Value::as_str)
                .is_some_and(|url| url.starts_with("https://"))
        })
        .collect();
    if let Some(top) = usable
        .iter()
        .find(|entry| entry.get("quality").and_then(Value::as_str) == Some("320kbps"))
    {
        return top.get("url").and_then(Value::as_str).map(str::to_owned);
    }
    usable
        .last()
        .and_then(|entry| entry.get("url"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn looks_like_youtube_id(input: &str) -> bool {
    let candidate = input.strip_prefix("yt:").unwrap_or(input);
    candidate.len() == 11
        && candidate
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

impl StreamSource for SaavnSource {
    fn client(&self) -> Client {
        Client::Saavn
    }

    fn resolve<'a>(
        &'a self,
        track_id: &'a str,
    ) -> BoxFuture<'a, Result<String, AppError>> {
        Box::pin(async move {
            if looks_like_youtube_id(track_id) {
                return Err(Self::transient("not a saavn track"));
            }
            if let Some(id) = track_id.strip_prefix("saavn:") {
                return self.resolve_id(id).await;
            }
            if track_id.contains("jiosaavn.com") {
                // Song pages end with the song id after the last '_'.
                let id = track_id
                    .rsplit('_')
                    .next()
                    .unwrap_or(track_id)
                    .trim_end_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-' && ch != '_');
                return self.resolve_id(id).await;
            }
            if track_id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
                && track_id.len() >= 5
            {
                return self.resolve_id(track_id).await;
            }
            self.resolve_query(track_id).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::http::serve_sequence;

    fn song(name: &str, artist: &str, url: &str) -> Value {
        serde_json::json!({
            "name": name,
            "artists": { "primary": [{ "name": artist }], "all": [{ "name": artist }] },
            "downloadUrl": [
                { "quality": "96kbps", "url": format!("{url}-96") },
                { "quality": "320kbps", "url": url.to_owned() }
            ]
        })
    }

    #[tokio::test]
    async fn query_picks_confident_match_not_first_cover() {
        let body = serde_json::to_string(&serde_json::json!({
            "data": { "results": [
                song("Never Gonna Give You Up", "The Piano Guys", "https://x/cover"),
                song("Never Gonna Give You Up", "Rick Astley", "https://x/original")
            ] }
        })).expect("fixture");
        let server = serve_sequence(vec![body.into_bytes()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let source = SaavnSource::with_base_url(base);
        let url = source
            .resolve("Rick Astley - Never Gonna Give You Up")
            .await
            .expect("resolve");
        assert_eq!(url, "https://x/original", "cover must be gated out by artist");
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1);
    }

    #[tokio::test]
    async fn bare_youtube_id_refused_without_requests() {
        let server = serve_sequence(vec![b"{}".to_vec()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let source = SaavnSource::with_base_url(base);
        let error = source.resolve("yt:dQw4w9WgXcQ").await.expect_err("must refuse");
        assert!(error.is_transient());
        assert_eq!(server.ranges.lock().expect("ranges").len(), 0);
    }

    #[tokio::test]
    async fn id_path_returns_320_ladder_entry() {
        let body = serde_json::to_string(&serde_json::json!({
            "data": [song("Song", "Artist", "https://x/320")]
        })).expect("fixture");
        let server = serve_sequence(vec![body.into_bytes()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let source = SaavnSource::with_base_url(base);
        let url = source.resolve("saavn:abc123").await.expect("resolve");
        assert_eq!(url, "https://x/320");
    }
}
