//! Lyrics providers (DECISION #27, B4.1): one adapter per usable
//! provider from the research in `docs/API_DECISIONS.md`. Each adapter
//! makes at most one request per track; a provider may return several
//! candidates from that one request (at most 5 kept).

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use innertube_rs::Innertube;
use serde_json::Value;

use crate::lyrics::model::{compute_granularity, Lyrics, LyricsProvenance};
use crate::lyrics::parsers::{parse_lrc, parse_plain, parse_ttml};
use crate::lyrics::score::{LyricsCandidate, LyricsQuery};
use crate::streaming::BoxFuture;

/// How long a rate-limited provider stays skipped when it sends no
/// `Retry-After` (DECISION #27).
pub const DEFAULT_RETRY_AFTER_SECS: u64 = 60;
/// Candidates kept per provider at most.
pub const MAX_CANDIDATES_PER_PROVIDER: usize = 5;

/// Descriptive User-Agent sent to every provider.
pub fn user_agent() -> String {
    format!("infi-G/{} (https://github.com/infi-G/infi-G)", crate::APP_VERSION)
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// Why a provider fetch failed. Rate limiting is not a failure: the
/// service skips the provider for the stated window.
#[derive(Debug, Clone, PartialEq)]
pub enum ProviderError {
    RateLimited { retry_after_secs: u64 },
    Failed(String),
}

/// One lyrics provider behind a trait, so the fan-out can be tested with
/// scripted providers and a new provider is one adapter.
pub trait LyricsProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn fetch<'a>(&'a self, query: &'a LyricsQuery) -> BoxFuture<'a, Result<Vec<LyricsCandidate>, ProviderError>>;
}

pub(crate) fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(user_agent())
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn retry_after_secs(headers: &reqwest::header::HeaderMap) -> u64 {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_RETRY_AFTER_SECS)
}

/// GET `url`: body text on 2xx, empty-ok on 404, rate-limit on 429.
pub(crate) async fn get_text(
    client: &reqwest::Client,
    url: &str,
) -> Result<Option<String>, ProviderError> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| ProviderError::Failed(format!("request failed: {error}")))?;
    let status = response.status();
    if status.as_u16() == 429 {
        return Err(ProviderError::RateLimited {
            retry_after_secs: retry_after_secs(response.headers()),
        });
    }
    if status.as_u16() == 404 {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(ProviderError::Failed(format!("http {}", status.as_u16())));
    }
    let body = response
        .text()
        .await
        .map_err(|error| ProviderError::Failed(format!("body read failed: {error}")))?;
    Ok(Some(body))
}

fn provenance(provider: &str, stated_duration_ms: Option<i64>, attribution: String) -> LyricsProvenance {
    LyricsProvenance {
        provider: provider.to_owned(),
        provider_duration_ms: stated_duration_ms,
        retrieved_at: now_unix(),
        attribution,
    }
}

fn build_lyrics(
    lines: Vec<crate::lyrics::model::LyricsLine>,
    instrumental: bool,
    provenance: LyricsProvenance,
) -> Lyrics {
    let granularity = compute_granularity(&lines);
    Lyrics {
        granularity,
        language: None,
        instrumental,
        lines,
        provenance,
        score: None,
    }
}

fn video_id_of(track_id: &str) -> Option<&str> {
    track_id.strip_prefix("yt:")
}

/// First credited artist, split out of combined strings like "A, B & C".
fn search_artist(query: &LyricsQuery) -> Option<String> {
    query
        .artists
        .iter()
        .flat_map(|artist| crate::lyrics::text::split_artists(artist))
        .map(|artist| artist.trim().to_owned())
        .find(|artist| !artist.is_empty())
}

/// Search-friendly title: drop bracketed feature/production/version notes
/// ("60 Lakh (feat. X)" -> "60 Lakh") so provider search can match it.
fn search_title(query: &LyricsQuery) -> String {
    const NOISE: [&str; 16] = [
        "feat", "ft.", "ft ", "prod", "official", "audio", "video", "lyric", "remix",
        "version", "slowed", "reverb", "sped up", "nightcore", "visualizer", "edit",
    ];
    let mut out = String::new();
    let mut depth = 0i32;
    let mut segment = String::new();
    for ch in query.title.chars() {
        match ch {
            '(' | '[' | '{' => {
                if depth == 0 {
                    segment.clear();
                } else {
                    segment.push(ch);
                }
                depth += 1;
            }
            ')' | ']' | '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    let lower = segment.to_lowercase();
                    if !NOISE.iter().any(|marker| lower.contains(marker)) {
                        out.push_str(&segment);
                    }
                    segment.clear();
                } else {
                    segment.push(ch);
                }
            }
            _ if depth > 0 => segment.push(ch),
            _ => out.push(ch),
        }
    }
    if depth > 0 {
        out.push_str(&segment);
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        query.title.clone()
    } else {
        trimmed.to_owned()
    }
}

/// LRCLIB: `GET /api/search` (docs/API_DECISIONS.md).
pub struct LrclibProvider {
    client: reqwest::Client,
    base_url: String,
}

impl LrclibProvider {
    pub fn new() -> Self {
        Self::with_base_url("https://lrclib.net".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for LrclibProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl LyricsProvider for LrclibProvider {
    fn id(&self) -> &'static str {
        "lrclib"
    }

    fn fetch<'a>(&'a self, query: &'a LyricsQuery) -> BoxFuture<'a, Result<Vec<LyricsCandidate>, ProviderError>> {
        Box::pin(async move {
            let mut url = reqwest::Url::parse(&format!("{}/api/search", self.base_url))
                .map_err(|error| ProviderError::Failed(format!("bad url: {error}")))?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("track_name", &search_title(query));
                if let Some(artist) = search_artist(query) {
                    pairs.append_pair("artist_name", &artist);
                }
                if let Some(album) = &query.album {
                    pairs.append_pair("album_name", album);
                }
                if let Some(audio_ms) = query.effective_audio_ms() {
                    pairs.append_pair("duration", &(audio_ms / 1_000).to_string());
                }
            }
            let Some(body) = get_text(&self.client, url.as_str()).await? else {
                return Ok(Vec::new());
            };
            parse_lrclib_records(&body)
        })
    }
}

/// Parse LRCLIB `/api/search` records into candidates (pure, tested).
pub fn parse_lrclib_records(body: &str) -> Result<Vec<LyricsCandidate>, ProviderError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| ProviderError::Failed(format!("lrclib json: {error}")))?;
    let mut candidates = Vec::new();
    let Some(records) = value.as_array() else {
        return Ok(candidates);
    };
    for record in records {
        if candidates.len() >= MAX_CANDIDATES_PER_PROVIDER {
            break;
        }
        let instrumental = record.get("instrumental").and_then(Value::as_bool).unwrap_or(false);
        let synced = record.get("syncedLyrics").and_then(Value::as_str).unwrap_or("");
        let plain = record.get("plainLyrics").and_then(Value::as_str).unwrap_or("");
        if synced.trim().is_empty() && plain.trim().is_empty() && !instrumental {
            continue;
        }
        let stated_duration_ms = record
            .get("duration")
            .and_then(Value::as_f64)
            .map(|seconds| (seconds * 1_000.0).round() as i64);
        let lines = if synced.trim().is_empty() {
            parse_plain(plain)
        } else {
            parse_lrc(synced)
        };
        candidates.push(LyricsCandidate {
            provider: "lrclib".to_owned(),
            title: record.get("trackName").and_then(Value::as_str).map(str::to_owned),
            artist: record.get("artistName").and_then(Value::as_str).map(str::to_owned),
            album: record.get("albumName").and_then(Value::as_str).map(str::to_owned),
            stated_duration_ms,
            instrumental,
            lyrics: build_lyrics(
                lines,
                instrumental,
                provenance(
                    "lrclib",
                    stated_duration_ms,
                    "LRCLIB (lrclib.net)".to_owned(),
                ),
            ),
        });
    }
    Ok(candidates)
}

/// lrcmux: `GET /get` word-level JSON (docs/API_DECISIONS.md).
pub struct LrcmuxProvider {
    client: reqwest::Client,
    base_url: String,
}

impl LrcmuxProvider {
    pub fn new() -> Self {
        Self::with_base_url("https://api.lrcmux.dev".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for LrcmuxProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl LyricsProvider for LrcmuxProvider {
    fn id(&self) -> &'static str {
        "lrcmux"
    }

    fn fetch<'a>(&'a self, query: &'a LyricsQuery) -> BoxFuture<'a, Result<Vec<LyricsCandidate>, ProviderError>> {
        Box::pin(async move {
            let mut url = reqwest::Url::parse(&format!("{}/get", self.base_url))
                .map_err(|error| ProviderError::Failed(format!("bad url: {error}")))?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("title", &search_title(query));
                if let Some(artist) = search_artist(query) {
                    pairs.append_pair("artist", &artist);
                }
                if let Some(album) = &query.album {
                    pairs.append_pair("album", album);
                }
                if let Some(audio_ms) = query.effective_audio_ms() {
                    pairs.append_pair("duration", &(audio_ms / 1_000).to_string());
                }
            }
            let Some(body) = get_text(&self.client, url.as_str()).await? else {
                return Ok(Vec::new());
            };
            parse_lrcmux_response(&body)
        })
    }
}

/// Parse a lrcmux `/get` response into at most one candidate (pure).
pub fn parse_lrcmux_response(body: &str) -> Result<Vec<LyricsCandidate>, ProviderError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| ProviderError::Failed(format!("lrcmux json: {error}")))?;
    let Some(lines_json) = value.get("lines").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    if lines_json.is_empty() {
        return Ok(Vec::new());
    }
    let track = value.get("track");
    let stated_duration_ms = track
        .and_then(|track| track.get("duration"))
        .and_then(Value::as_i64)
        .map(|seconds| seconds * 1_000);
    let mut lines = Vec::with_capacity(lines_json.len());
    for line in lines_json {
        let words = line
            .get("words")
            .and_then(Value::as_array)
            .map(|words| {
                words
                    .iter()
                    .filter_map(|word| {
                        Some(crate::lyrics::model::LyricsWord {
                            start_ms: word.get("start")?.as_i64()?,
                            end_ms: word.get("end")?.as_i64()?,
                            text: word.get("text")?.as_str()?.to_owned(),
                            syllables: Vec::new(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        lines.push(crate::lyrics::model::LyricsLine {
            start_ms: line.get("start").and_then(Value::as_i64),
            end_ms: line.get("end").and_then(Value::as_i64),
            text: line.get("text").and_then(Value::as_str).unwrap_or("").to_owned(),
            words,
        });
    }
    let source_name = value
        .pointer("/meta/source/name")
        .and_then(Value::as_str)
        .unwrap_or("lrcmux");
    Ok(vec![LyricsCandidate {
        provider: "lrcmux".to_owned(),
        title: track.and_then(|track| track.get("title")).and_then(Value::as_str).map(str::to_owned),
        artist: track.and_then(|track| track.get("artist")).and_then(Value::as_str).map(str::to_owned),
        album: track.and_then(|track| track.get("album")).and_then(Value::as_str).map(str::to_owned),
        stated_duration_ms,
        instrumental: false,
        lyrics: build_lyrics(
            lines,
            false,
            provenance(
                "lrcmux",
                stated_duration_ms,
                format!("lrcmux via {source_name} (lrcmux.dev)"),
            ),
        ),
    }])
}

/// Unison: `GET /lyrics?v=<video_id>` TTML (docs/API_DECISIONS.md).
/// Terms: open-source use with attribution is allowed; the attribution
/// names Unison and the submitter.
pub struct UnisonProvider {
    client: reqwest::Client,
    base_url: String,
}

impl UnisonProvider {
    pub fn new() -> Self {
        Self::with_base_url("https://unison.betterlyrics.org".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for UnisonProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl LyricsProvider for UnisonProvider {
    fn id(&self) -> &'static str {
        "unison"
    }

    fn fetch<'a>(&'a self, query: &'a LyricsQuery) -> BoxFuture<'a, Result<Vec<LyricsCandidate>, ProviderError>> {
        Box::pin(async move {
            let Some(video_id) = video_id_of(&query.track_id) else {
                return Ok(Vec::new());
            };
            let url = format!("{}/lyrics?v={}", self.base_url, video_id);
            let Some(body) = get_text(&self.client, &url).await? else {
                return Ok(Vec::new());
            };
            parse_unison_response(&body)
        })
    }
}

/// Parse a Unison response into at most one candidate (pure).
pub fn parse_unison_response(body: &str) -> Result<Vec<LyricsCandidate>, ProviderError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| ProviderError::Failed(format!("unison json: {error}")))?;
    if value.get("success").and_then(Value::as_bool) == Some(false) {
        return Ok(Vec::new());
    }
    let Some(data) = value.get("data") else {
        return Ok(Vec::new());
    };
    let ttml = data.get("lyrics").and_then(Value::as_str).unwrap_or("");
    let lines = parse_ttml(ttml);
    if lines.is_empty() {
        return Ok(Vec::new());
    }
    let submitter = data
        .pointer("/submitter/displayName")
        .and_then(Value::as_str)
        .unwrap_or("a contributor");
    Ok(vec![LyricsCandidate {
        provider: "unison".to_owned(),
        title: data.get("song").and_then(Value::as_str).map(str::to_owned),
        artist: data.get("artist").and_then(Value::as_str).map(str::to_owned),
        album: data.get("album").and_then(Value::as_str).map(str::to_owned),
        stated_duration_ms: None,
        instrumental: false,
        lyrics: build_lyrics(
            lines,
            false,
            provenance(
                "unison",
                None,
                format!(
                    "Lyrics from Unison (unison.betterlyrics.org), submitted by {submitter}"
                ),
            ),
        ),
    }])
}

/// Plain text: lyrics.ovh `GET /v1/{artist}/{title}` (docs/API_DECISIONS.md).
pub struct PlainProvider {
    client: reqwest::Client,
    base_url: String,
}

impl PlainProvider {
    pub fn new() -> Self {
        Self::with_base_url("https://api.lyrics.ovh".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for PlainProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl LyricsProvider for PlainProvider {
    fn id(&self) -> &'static str {
        "plain"
    }

    fn fetch<'a>(&'a self, query: &'a LyricsQuery) -> BoxFuture<'a, Result<Vec<LyricsCandidate>, ProviderError>> {
        Box::pin(async move {
            let Some(artist) = search_artist(query) else {
                return Ok(Vec::new());
            };
            let title = search_title(query);
            let mut url = reqwest::Url::parse(&self.base_url)
                .map_err(|error| ProviderError::Failed(format!("bad url: {error}")))?;
            url.path_segments_mut()
                .map_err(|_| ProviderError::Failed("bad base url".to_owned()))?
                .extend(["v1", artist.as_str(), title.as_str()]);
            let Some(body) = get_text(&self.client, url.as_str()).await? else {
                return Ok(Vec::new());
            };
            parse_plain_response(&body)
        })
    }
}

/// Parse a lyrics.ovh response into at most one candidate (pure).
pub fn parse_plain_response(body: &str) -> Result<Vec<LyricsCandidate>, ProviderError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| ProviderError::Failed(format!("plain json: {error}")))?;
    let Some(text) = value.get("lyrics").and_then(Value::as_str) else {
        return Ok(Vec::new());
    };
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    Ok(vec![LyricsCandidate {
        provider: "plain".to_owned(),
        title: None,
        artist: None,
        album: None,
        stated_duration_ms: None,
        instrumental: false,
        lyrics: build_lyrics(
            parse_plain(text),
            false,
            provenance("plain", None, "lyrics.ovh (lyrics.ovh)".to_owned()),
        ),
    }])
}

/// YouTube Music lyrics through the vendored session
/// (`Innertube::get_music_lyrics`). Plain text; needs a `yt:` track id.
pub struct YtmProvider {
    session: Arc<Innertube>,
}

impl YtmProvider {
    pub fn new(session: Arc<Innertube>) -> Self {
        Self { session }
    }
}

impl LyricsProvider for YtmProvider {
    fn id(&self) -> &'static str {
        "ytm"
    }

    fn fetch<'a>(&'a self, query: &'a LyricsQuery) -> BoxFuture<'a, Result<Vec<LyricsCandidate>, ProviderError>> {
        Box::pin(async move {
            let Some(video_id) = video_id_of(&query.track_id) else {
                return Ok(Vec::new());
            };
            let lyrics = self
                .session
                .get_music_lyrics(video_id)
                .await
                .map_err(|error| ProviderError::Failed(format!("ytm lyrics: {error}")))?;
            Ok(candidate_from_music_lyrics(&lyrics))
        })
    }
}

/// Convert the vendored `MusicLyrics` value into a candidate (pure).
pub fn candidate_from_music_lyrics(
    lyrics: &innertube_rs::models::music::MusicLyrics,
) -> Vec<LyricsCandidate> {
    if lyrics.lyrics_text.trim().is_empty() {
        return Vec::new();
    }
    vec![LyricsCandidate {
        provider: "ytm".to_owned(),
        title: lyrics.title.clone(),
        artist: None,
        album: None,
        stated_duration_ms: None,
        instrumental: false,
        lyrics: build_lyrics(
            parse_plain(&lyrics.lyrics_text),
            false,
            provenance(
                "ytm",
                None,
                "YouTube Music (music.youtube.com)".to_owned(),
            ),
        ),
    }]
}

/// The production provider set in chain order: YTM (session-bound),
/// Unison, LRCLIB, lrcmux, plain. lrc.red is recorded unavailable (see
/// `docs/API_DECISIONS.md`) and is not built.
pub fn default_providers(session: Arc<Innertube>) -> Vec<Arc<dyn LyricsProvider>> {
    vec![
        Arc::new(YtmProvider::new(session)) as Arc<dyn LyricsProvider>,
        Arc::new(UnisonProvider::new()),
        Arc::new(LrclibProvider::new()),
        Arc::new(LrcmuxProvider::new()),
        Arc::new(PlainProvider::new()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lrclib_records_with_enhanced_sync() {
        let body = r#"[{"trackName":"Song","artistName":"Artist","albumName":"Album","duration":213.5,"instrumental":false,"plainLyrics":"one\ntwo","syncedLyrics":"[00:01.00]<00:01.00>one <00:01.50>two\n[00:03.00]next"}]"#;
        let candidates = parse_lrclib_records(body).expect("parse");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].stated_duration_ms, Some(213_500));
        assert_eq!(candidates[0].lyrics.lines[0].words.len(), 2);
        assert_eq!(candidates[0].lyrics.granularity, crate::lyrics::model::LyricsGranularity::Word);
    }

    #[test]
    fn parses_lrcmux_word_json() {
        let body = r#"{"track":{"title":"Song","artist":"Artist","album":"Album","duration":213},"meta":{"source":{"id":"kugou","name":"KuGou"},"level":"word"},"lines":[{"text":"one two","start":1000,"end":3000,"words":[{"text":"one ","start":1000,"end":2000},{"text":"two","start":2000,"end":3000}]}]}"#;
        let candidates = parse_lrcmux_response(body).expect("parse");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].stated_duration_ms, Some(213_000));
        assert_eq!(candidates[0].lyrics.lines[0].words[1].text, "two");
        assert!(candidates[0].lyrics.provenance.attribution.contains("KuGou"));
    }

    #[test]
    fn parses_unison_ttml_with_attribution() {
        let body = r#"{"success":true,"data":{"song":"Explorer","artist":"Justice","album":"Hyperdrama","lyrics":"<tt><body><div><p begin=\"0:01.000\" end=\"0:02.000\"><span begin=\"0:01.000\" end=\"0:02.000\">step</span></p></div></body></tt>","submitter":{"displayName":"boidu"}}}"#;
        let candidates = parse_unison_response(body).expect("parse");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].lyrics.lines[0].text, "step");
        assert!(candidates[0].lyrics.provenance.attribution.contains("boidu"));
    }

    #[test]
    fn plain_and_ytm_conversions() {
        let candidates = parse_plain_response(r#"{"lyrics":"one\ntwo"}"#).expect("parse");
        assert_eq!(candidates[0].lyrics.granularity, crate::lyrics::model::LyricsGranularity::Static);
        assert!(parse_plain_response(r#"{"error":"No lyrics found"}"#).expect("parse").is_empty());

        let music = innertube_rs::models::music::MusicLyrics {
            lyrics_text: "one\ntwo".to_owned(),
            footer: None,
            title: Some("Song".to_owned()),
            is_synced: false,
        };
        let candidates = candidate_from_music_lyrics(&music);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].provider, "ytm");
    }
}
