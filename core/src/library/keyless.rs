//! Keyless/token imports (B5 completion, Riff patterns): YouTube Data
//! API v3 library import with a user-supplied access token, Spotify
//! public-playlist import via the embed page (no developer app), and
//! Apple Music import via iTunes lookup / page scrape (no MusicKit
//! token). All sit behind the same account-status machinery as the
//! credentialed adapters in `imports.rs`; credentials/tokens are
//! per-call only, never stored or logged.

use serde_json::Value;

use crate::library::imports::{
    ImportCredentials, ImportError, ImportSource, ImportTarget, ImportedCandidate,
};
use crate::lyrics::providers::http_client;
use crate::streaming::BoxFuture;
use crate::AccountKind;

fn opt_text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

async fn get_json_auth(
    client: &reqwest::Client,
    url: &str,
    bearer: &str,
) -> Result<Value, ImportError> {
    let response = client
        .get(url)
        .bearer_auth(bearer)
        .send()
        .await
        .map_err(|_| ImportError::Failed("request failed".to_owned()))?;
    let status = response.status().as_u16();
    if status == 429 {
        return Err(ImportError::RateLimited { retry_after_secs: 60 });
    }
    if !(200..300).contains(&status) {
        return Err(ImportError::Failed(format!("http {status}")));
    }
    response
        .json()
        .await
        .map_err(|_| ImportError::Failed("invalid response".to_owned()))
}

// ---------------------------------------------------------------------
// YouTube Data API v3 library import (user OAuth access token).

/// Imports the signed-in user's liked videos + playlists via the
/// official YouTube Data API v3. The access token is supplied per
/// call (`credentials.secret`); the browser OAuth dance that mints
/// it belongs to the future UI shell.
pub struct YtmLibraryImport {
    client: reqwest::Client,
    base_url: String,
}

impl YtmLibraryImport {
    pub fn new() -> Self {
        Self::with_base_url("https://www.googleapis.com/youtube/v3".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .unwrap_or_else(|_| http_client()),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }

    async fn list_all(
        &self,
        path: &str,
        params: &[(&str, String)],
        token: &str,
    ) -> Result<Vec<Value>, ImportError> {
        let mut items: Vec<Value> = Vec::new();
        let mut page_token = String::new();
        let mut seen_tokens: std::collections::HashSet<String> = std::collections::HashSet::new();
        loop {
            let mut url = reqwest::Url::parse(&format!("{}/{path}", self.base_url))
                .map_err(|_| ImportError::Failed("bad api url".to_owned()))?;
            {
                let mut pairs = url.query_pairs_mut();
                for (key, value) in params {
                    pairs.append_pair(key, value);
                }
                if !page_token.is_empty() {
                    pairs.append_pair("pageToken", &page_token);
                }
            }
            let page = get_json_auth(&self.client, url.as_str(), token).await?;
            if let Some(rows) = page.get("items").and_then(Value::as_array) {
                items.extend(rows.iter().cloned());
            }
            page_token = page
                .get("nextPageToken")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if page_token.is_empty() {
                break;
            }
            if !seen_tokens.insert(page_token.clone()) {
                return Err(ImportError::Failed("repeated page token".to_owned()));
            }
        }
        Ok(items)
    }

    async fn durations(
        &self,
        ids: &[String],
        token: &str,
    ) -> Result<std::collections::HashMap<String, i64>, ImportError> {
        let mut durations = std::collections::HashMap::new();
        for chunk in ids.chunks(50) {
            let url = format!(
                "{}/videos?part=contentDetails&id={}",
                self.base_url,
                chunk.join(",")
            );
            let page = get_json_auth(&self.client, &url, token).await?;
            if let Some(rows) = page.get("items").and_then(Value::as_array) {
                for row in rows {
                    if let (Some(id), Some(iso)) = (
                        opt_text(row, "id"),
                        row.pointer("/contentDetails/duration")
                            .and_then(Value::as_str),
                    ) {
                        durations.insert(id, parse_iso8601_duration(iso));
                    }
                }
            }
        }
        Ok(durations)
    }
}

impl Default for YtmLibraryImport {
    fn default() -> Self {
        Self::new()
    }
}

/// `PT1H2M3S` → seconds (0 when unparseable).
pub fn parse_iso8601_duration(value: &str) -> i64 {
    fn part(value: &str, marker: char) -> i64 {
        let Some(pos) = value.find(marker) else { return 0 };
        let digits: String = value[..pos]
            .chars()
            .rev()
            .take_while(|ch| ch.is_ascii_digit())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        digits.parse().unwrap_or(0)
    }
    if !value.starts_with('P') {
        return 0;
    }
    part(value, 'H') * 3600 + part(value, 'M') * 60 + part(value, 'S')
}

fn yt_thumb(item: &Value) -> Option<String> {
    let thumbs = item.pointer("/snippet/thumbnails")?;
    for key in ["maxres", "standard", "high", "medium", "default"] {
        if let Some(url) = thumbs.pointer(&format!("/{key}/url")).and_then(Value::as_str) {
            return Some(url.to_owned());
        }
    }
    None
}

/// Map a Data API video item to a candidate (pure).
pub fn candidate_from_yt_video(item: &Value, durations: &std::collections::HashMap<String, i64>) -> Option<ImportedCandidate> {
    let video_id = opt_text(item, "id")
        .or_else(|| item.pointer("/snippet/resourceId/videoId").and_then(Value::as_str).map(str::to_owned))?;
    let title = item
        .pointer("/snippet/title")
        .and_then(Value::as_str)
        .map(|title| title.replace(['\n', '\r'], " "))
        .filter(|title| !title.trim().is_empty())?;
    let artist = item
        .pointer("/snippet/videoOwnerChannelTitle")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .or_else(|| item.pointer("/snippet/channelTitle").and_then(Value::as_str))
        .unwrap_or("")
        .to_owned();
    let duration_ms = item
        .pointer("/contentDetails/duration")
        .and_then(Value::as_str)
        .map(parse_iso8601_duration)
        .filter(|secs| *secs > 0)
        .or_else(|| durations.get(&video_id).copied())
        .unwrap_or(0)
        * 1_000;
    Some(ImportedCandidate {
        source_id: video_id.clone(),
        title,
        artist,
        album: None,
        duration_ms,
        isrc: None,
        artwork_url: yt_thumb(item),
        video_id: Some(video_id),
    })
}

impl ImportSource for YtmLibraryImport {
    fn kind(&self) -> AccountKind {
        AccountKind::Ytm
    }

    fn capabilities(&self) -> Vec<String> {
        vec!["library".to_owned(), "playlists".to_owned()]
    }

    fn import<'a>(
        &'a self,
        credentials: &'a ImportCredentials,
        _target: &'a ImportTarget,
    ) -> BoxFuture<'a, Result<Vec<ImportedCandidate>, ImportError>> {
        Box::pin(async move {
            let Some(token) = credentials.secret.as_deref().filter(|t| !t.trim().is_empty()) else {
                return Err(ImportError::NotConfigured);
            };
            let liked = self
                .list_all(
                    "videos",
                    &[("part", "snippet,contentDetails".into()), ("myRating", "like".into()), ("maxResults", "50".into())],
                    token,
                )
                .await?;
            let playlists = self
                .list_all(
                    "playlists",
                    &[("part", "snippet,contentDetails".into()), ("mine", "true".into()), ("maxResults", "50".into())],
                    token,
                )
                .await?;

            let mut candidates: Vec<ImportedCandidate> = Vec::new();
            let mut playlist_track_items: Vec<Value> = Vec::new();
            for playlist in &playlists {
                let Some(playlist_id) = opt_text(playlist, "id") else { continue };
                let items = self
                    .list_all(
                        "playlistItems",
                        &[
                            ("part", "snippet,contentDetails".into()),
                            ("playlistId", playlist_id),
                            ("maxResults", "50".into()),
                        ],
                        token,
                    )
                    .await?;
                playlist_track_items.extend(items);
            }
            // Durations for playlist tracks (playlistItems carry none).
            let mut wanted: Vec<String> = Vec::new();
            for item in &playlist_track_items {
                if let Some(id) = item.pointer("/snippet/resourceId/videoId").and_then(Value::as_str) {
                    wanted.push(id.to_owned());
                }
            }
            wanted.sort();
            wanted.dedup();
            let durations = if wanted.is_empty() {
                std::collections::HashMap::new()
            } else {
                self.durations(&wanted, token).await?
            };

            for item in &liked {
                if let Some(candidate) = candidate_from_yt_video(item, &durations) {
                    candidates.push(candidate);
                }
            }
            for item in &playlist_track_items {
                if let Some(candidate) = candidate_from_yt_video(item, &durations) {
                    candidates.push(candidate);
                }
            }
            Ok(candidates)
        })
    }
}

// ---------------------------------------------------------------------
// Spotify public playlist import via the embed page (keyless).

/// Extract `__NEXT_DATA__` JSON from an embed page (pure).
pub fn spotify_embed_next_data(html: &str) -> Option<Value> {
    let marker = "<script id=\"__NEXT_DATA__\"";
    let start = html.find(marker)?;
    let json_start = html[start..].find('>')? + start + 1;
    let json_end = html[json_start..].find("</script>")? + json_start;
    serde_json::from_str(&html[json_start..json_end]).ok()
}

/// Candidates + session token from parsed embed data (pure).
pub fn parse_spotify_embed(data: &Value) -> (Vec<ImportedCandidate>, Option<String>) {
    let token = data
        .pointer("/props/pageProps/state/settings/session/accessToken")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_owned);
    let items = data
        .pointer("/props/pageProps/state/data/entity/trackList/items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut candidates = Vec::new();
    for item in &items {
        let track = item.get("track").unwrap_or(item);
        if let Some(candidate) = candidate_from_spotify_track(track) {
            candidates.push(candidate);
        }
    }
    (candidates, token)
}

fn candidate_from_spotify_track(track: &Value) -> Option<ImportedCandidate> {
    let artists = track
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
        source_id: opt_text(track, "id")?,
        title: opt_text(track, "name")?,
        artist: artists,
        album: track.pointer("/album/name").and_then(Value::as_str).map(str::to_owned),
        duration_ms: track.get("duration_ms").and_then(Value::as_i64).unwrap_or(0),
        isrc: track.pointer("/external_ids/isrc").and_then(Value::as_str).map(str::to_owned),
        artwork_url: track.pointer("/album/images/0/url").and_then(Value::as_str).map(str::to_owned),
        video_id: None,
    })
}

/// Public-playlist import without developer credentials: embed page
/// scrape, then the session token it carries fetches the full list.
pub struct SpotifyEmbedProvider {
    client: reqwest::Client,
    embed_base: String,
    api_base: String,
}

impl SpotifyEmbedProvider {
    pub fn new() -> Self {
        Self::with_bases(
            "https://open.spotify.com/embed".to_owned(),
            "https://api.spotify.com/v1".to_owned(),
        )
    }

    pub fn with_bases(embed_base: String, api_base: String) -> Self {
        Self {
            client: http_client(),
            embed_base: embed_base.trim_end_matches('/').to_owned(),
            api_base: api_base.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for SpotifyEmbedProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ImportSource for SpotifyEmbedProvider {
    fn kind(&self) -> AccountKind {
        AccountKind::Spotify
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
            let ImportTarget::Playlist(raw_id) = target else {
                return Err(ImportError::Failed(
                    "spotify embed import takes a playlist".to_owned(),
                ));
            };
            let playlist_id = extract_spotify_playlist_id(raw_id)
                .ok_or_else(|| ImportError::Failed("invalid spotify playlist".to_owned()))?;
            let embed_url = format!("{}/playlist/{playlist_id}", self.embed_base);
            let response = self
                .client
                .get(&embed_url)
                .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36")
                .send()
                .await
                .map_err(|_| ImportError::Failed("spotify embed request failed".to_owned()))?;
            let status = response.status().as_u16();
            match status {
                200 => {}
                404 => return Err(ImportError::Failed("spotify playlist not found".to_owned())),
                403 => return Err(ImportError::Failed("spotify refused request (403)".to_owned())),
                429 => return Err(ImportError::RateLimited { retry_after_secs: 60 }),
                other => {
                    return Err(ImportError::Failed(format!(
                        "spotify embed http {other}"
                    )))
                }
            }
            let html = response
                .text()
                .await
                .map_err(|_| ImportError::Failed("spotify embed read failed".to_owned()))?;
            let Some(data) = spotify_embed_next_data(&html) else {
                let private = html.to_ascii_lowercase().contains("private");
                return Err(ImportError::Failed(if private {
                    "spotify playlist is private".to_owned()
                } else {
                    "could not parse spotify embed".to_owned()
                }));
            };
            let (embed_tracks, token) = parse_spotify_embed(&data);
            if let Some(token) = token {
                match self.fetch_full_playlist(&playlist_id, &token).await {
                    Ok(tracks) if !tracks.is_empty() => return Ok(tracks),
                    _ => {} // fall through to the embed-limited list
                }
            }
            Ok(embed_tracks)
        })
    }
}

fn extract_spotify_playlist_id(input: &str) -> Option<String> {
    let trimmed = input.trim().strip_prefix("spotify:playlist:").unwrap_or(input.trim());
    let rest = trimmed
        .strip_prefix("https://open.spotify.com/")
        .or_else(|| trimmed.strip_prefix("http://open.spotify.com/"))
        .unwrap_or(trimmed);
    let rest = rest.strip_prefix("embed/").unwrap_or(rest);
    let rest = rest.strip_prefix("playlist/")?;
    let id: String = rest.chars().take_while(|ch| ch.is_ascii_alphanumeric()).collect();
    (id.len() == 22).then_some(id)
}

impl SpotifyEmbedProvider {
    async fn fetch_full_playlist(
        &self,
        playlist_id: &str,
        token: &str,
    ) -> Result<Vec<ImportedCandidate>, ImportError> {
        let mut tracks = Vec::new();
        let mut next: Option<String> = Some(format!(
            "{}/playlists/{playlist_id}/tracks?limit=100&offset=0",
            self.api_base
        ));
        for _ in 0..20 {
            let Some(url) = next.take() else { break };
            let page = get_json_auth(&self.client, &url, token).await?;
            if let Some(items) = page.get("items").and_then(Value::as_array) {
                for item in items {
                    if let Some(track) = item.get("track") {
                        if let Some(candidate) = candidate_from_spotify_track(track) {
                            tracks.push(candidate);
                        }
                    }
                }
            }
            next = page
                .get("next")
                .and_then(Value::as_str)
                .filter(|next| !next.is_empty())
                .map(str::to_owned);
        }
        Ok(tracks)
    }
}

// ---------------------------------------------------------------------
// Apple Music import (iTunes lookup + page scrape, keyless).

/// Apple importer: albums via the iTunes lookup API, playlists via
/// the public web page's serialized server data. No MusicKit token.
pub struct AppleImportProvider {
    client: reqwest::Client,
    itunes_base: String,
}

impl AppleImportProvider {
    pub fn new() -> Self {
        Self::with_base("https://itunes.apple.com".to_owned())
    }

    pub fn with_base(itunes_base: String) -> Self {
        Self {
            client: http_client(),
            itunes_base: itunes_base.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for AppleImportProvider {
    fn default() -> Self {
        Self::new()
    }
}

fn apple_track(item: &Value, album_fallback: Option<&Value>) -> Option<ImportedCandidate> {
    let title = opt_text(item, "trackName").or_else(|| opt_text(item, "name"))?;
    let artist = opt_text(item, "artistName")
        .or_else(|| opt_text(item, "artist"))
        .unwrap_or_default();
    let artwork = opt_text(item, "artworkUrl100")
        .or_else(|| album_fallback.and_then(|album| opt_text(album, "artworkUrl100")))
        .map(|url| url.replace("100x100", "600x600"));
    let source_id = ["trackId", "id"].iter().find_map(|key| {
        match item.get(*key) {
            Some(Value::String(text)) if !text.trim().is_empty() => Some(text.trim().to_owned()),
            Some(Value::Number(number)) => Some(number.to_string()),
            _ => None,
        }
    });
    Some(ImportedCandidate {
        source_id: source_id
            .unwrap_or_else(|| format!("{}|{}", title.to_lowercase(), artist.to_lowercase())),
        title,
        artist,
        album: opt_text(item, "collectionName"),
        duration_ms: item
            .get("trackTimeMillis")
            .and_then(Value::as_i64)
            .or_else(|| item.get("durationInMillis").and_then(Value::as_i64))
            .unwrap_or(0),
        isrc: None,
        artwork_url: artwork,
        video_id: None,
    })
}

/// Parse an iTunes lookup response into candidates (pure).
pub fn parse_itunes_lookup(body: &Value) -> Vec<ImportedCandidate> {
    let Some(rows) = body.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };
    let album = rows
        .iter()
        .find(|row| row.get("wrapperType").and_then(Value::as_str) == Some("collection"));
    rows.iter()
        .filter(|row| row.get("wrapperType").and_then(Value::as_str) == Some("track"))
        .filter_map(|row| apple_track(row, album))
        .collect()
}

/// Walk Apple serialized server data collecting track-like objects
/// (pure). Handles `attributes{name,artistName,albumName,…}` shapes.
pub fn walk_apple_tracks(root: &Value) -> Vec<ImportedCandidate> {
    fn walk(value: &Value, out: &mut Vec<ImportedCandidate>, seen: &mut std::collections::HashSet<String>) {
        match value {
            Value::Object(map) => {
                if let Some(attrs) = map.get("attributes") {
                    if let Some(candidate) = apple_track(attrs, None) {
                        let key = format!(
                            "{}|{}",
                            candidate.source_id, candidate.title.to_lowercase()
                        );
                        if seen.insert(key) {
                            out.push(candidate);
                        }
                    }
                }
                for child in map.values() {
                    walk(child, out, seen);
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, out, seen);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    walk(root, &mut out, &mut seen);
    out
}

/// Extract a playlist/album name from serialized Apple data (pure).
pub fn apple_list_name(root: &Value) -> Option<String> {
    fn walk(value: &Value) -> Option<String> {
        match value {
            Value::Object(map) => {
                let is_playlist = map.get("contentDescriptor")
                    .and_then(|descriptor| descriptor.get("kind"))
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.contains("playlist"))
                    || map.get("type").and_then(Value::as_str) == Some("playlists");
                if is_playlist {
                    if let Some(name) = map.get("title").and_then(Value::as_str) {
                        return Some(name.to_owned());
                    }
                    if let Some(name) = map.get("name").and_then(Value::as_str) {
                        return Some(name.to_owned());
                    }
                }
                map.values().find_map(walk)
            }
            Value::Array(items) => items.iter().find_map(walk),
            _ => None,
        }
    }
    walk(root)
}

impl ImportSource for AppleImportProvider {
    fn kind(&self) -> AccountKind {
        AccountKind::Apple
    }

    fn capabilities(&self) -> Vec<String> {
        vec!["albums".to_owned(), "playlists".to_owned()]
    }

    fn import<'a>(
        &'a self,
        _credentials: &'a ImportCredentials,
        target: &'a ImportTarget,
    ) -> BoxFuture<'a, Result<Vec<ImportedCandidate>, ImportError>> {
        Box::pin(async move {
            let ImportTarget::Playlist(input) = target else {
                return Err(ImportError::Failed(
                    "apple import takes an album/playlist link".to_owned(),
                ));
            };
            if let Some(album_id) = extract_apple_album_id(input) {
                let url = format!("{}/lookup?id={album_id}&entity=song", self.itunes_base);
                let body = get_json_auth(&self.client, &url, "").await?;
                let tracks = parse_itunes_lookup(&body);
                if tracks.is_empty() {
                    return Err(ImportError::Failed("apple album had no tracks".to_owned()));
                }
                return Ok(tracks);
            }
            // Playlist (or page) scrape: fetch the page itself.
            let response = self
                .client
                .get(input.as_str())
                .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36")
                .send()
                .await
                .map_err(|_| ImportError::Failed("apple page request failed".to_owned()))?;
            let status = response.status().as_u16();
            match status {
                200..=299 => {}
                404 => return Err(ImportError::Failed("apple page not found".to_owned())),
                429 => return Err(ImportError::RateLimited { retry_after_secs: 60 }),
                401 | 403 => return Err(ImportError::Failed("apple page is private".to_owned())),
                other => {
                    return Err(ImportError::Failed(format!(
                        "apple page http {other}"
                    )))
                }
            }
            let html = response
                .text()
                .await
                .map_err(|_| ImportError::Failed("apple page read failed".to_owned()))?;
            let Some(data) = extract_apple_server_data(&html) else {
                let private = html.to_ascii_lowercase().contains("sign in");
                return Err(ImportError::Failed(if private {
                    "apple page is private".to_owned()
                } else {
                    "could not parse apple page".to_owned()
                }));
            };
            let tracks = walk_apple_tracks(&data);
            if tracks.is_empty() {
                return Err(ImportError::Failed("apple page had no tracks".to_owned()));
            }
            Ok(tracks)
        })
    }
}

fn extract_apple_album_id(input: &str) -> Option<String> {
    let marker = "/album/";
    let pos = input.find(marker)?;
    let rest = &input[pos + marker.len()..];
    let id: String = rest
        .rsplit('/')
        .next()
        .unwrap_or(rest)
        .chars()
        .take_while(|ch| ch.is_ascii_digit())
        .collect();
    (!id.is_empty()).then_some(id)
}

/// Extract `serialized-server-data` JSON (or ld+json) from a page.
pub fn extract_apple_server_data(html: &str) -> Option<Value> {
    for marker in ["id=\"serialized-server-data\"", "id='serialized-server-data'"] {
        if let Some(pos) = html.find(marker) {
            let after = &html[pos..];
            let start = after.find('>')? + pos + 1;
            let end = html[start..].find("</script>")? + start;
            return serde_json::from_str(&html[start..end]).ok();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::imports::{import_tracks, ImportTarget};
    use crate::test_support::http::{serve, serve_sequence, Step};
    use crate::test_support::temp_database;

    #[test]
    fn iso8601_durations_parse() {
        assert_eq!(parse_iso8601_duration("PT3M45S"), 225);
        assert_eq!(parse_iso8601_duration("PT1H2M3S"), 3723);
        assert_eq!(parse_iso8601_duration("PT45S"), 45);
        assert_eq!(parse_iso8601_duration("garbage"), 0);
    }

    #[tokio::test]
    async fn ytm_library_import_maps_likes_and_playlists() {
        let liked = serde_json::to_string(&serde_json::json!({
            "items": [{
                "id": "vid00000001",
                "snippet": { "title": "Liked One", "channelTitle": "Chan", "thumbnails": { "high": { "url": "http://img/1" } } },
                "contentDetails": { "duration": "PT3M20S" }
            }]
        })).expect("liked");
        let playlists = serde_json::to_string(&serde_json::json!({
            "items": [{ "id": "PL1", "snippet": { "title": "My Mix" } }]
        })).expect("playlists");
        let items = serde_json::to_string(&serde_json::json!({
            "items": [{
                "snippet": { "title": "List One", "videoOwnerChannelTitle": "Owner", "resourceId": { "videoId": "vid00000002" } }
            }]
        })).expect("items");
        let durations = serde_json::to_string(&serde_json::json!({
            "items": [{ "id": "vid00000002", "contentDetails": { "duration": "PT2M5S" } }]
        })).expect("durations");
        let server = serve_sequence(vec![
            liked.into_bytes(),
            playlists.into_bytes(),
            items.into_bytes(),
            durations.into_bytes(),
        ]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let credentials = ImportCredentials {
            secret: Some("tok".to_owned()),
            ..Default::default()
        };
        let report = import_tracks(
            &db,
            &YtmLibraryImport::with_base_url(base),
            &credentials,
            &ImportTarget::Playlist("library".to_owned()),
            Some("YouTube import"),
            1_700_000_000,
        )
        .await
        .expect("import");
        assert_eq!(report.status, crate::library::imports::AccountStatus::Connected);
        assert_eq!(report.imported, 2);
        let track = crate::library::store::get_track(&db, "yt:vid00000002")
            .await
            .expect("get")
            .expect("track");
        assert_eq!(track.duration_ms, 125_000);
    }

    #[tokio::test]
    async fn ytm_library_without_token_is_not_configured() {
        let db = temp_database().await;
        let report = import_tracks(
            &db,
            &YtmLibraryImport::new(),
            &ImportCredentials::default(),
            &ImportTarget::Playlist("library".to_owned()),
            None,
            1_700_000_000,
        )
        .await
        .expect("import");
        assert_eq!(report.status, crate::library::imports::AccountStatus::NotConfigured);
    }

    #[tokio::test]
    async fn spotify_embed_import_with_session_token_fetches_full_list() {
        let embed_data = serde_json::json!({
            "props": { "pageProps": {
                "state": {
                    "settings": { "session": { "accessToken": "tok-abc" } },
                    "data": { "entity": {
                        "name": "Mix",
                        "trackList": { "items": [
                            { "track": { "id": "spembed1", "name": "Embed Song", "artists": [{ "name": "E" }], "duration_ms": 1000 } }
                        ] }
                    } }
                }
            } }
        });
        let html = format!(
            "<html><script id=\"__NEXT_DATA__\" type=\"application/json\">{embed_data}</script></html>"
        );
        let full = serde_json::to_string(&serde_json::json!({
            "items": [
                { "track": { "id": "sp1", "name": "Full One", "artists": [{ "name": "A" }], "album": { "name": "Al", "images": [{ "url": "http://img/1" }] }, "duration_ms": 213000, "external_ids": { "isrc": "GB1" } } },
                { "track": { "id": "sp2", "name": "Full Two", "artists": [{ "name": "B" }], "album": { "name": "Al2" }, "duration_ms": 200000 } }
            ],
            "next": null
        })).expect("full");
        let server = serve_sequence(vec![html.into_bytes(), full.into_bytes()]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let report = import_tracks(
            &db,
            &SpotifyEmbedProvider::with_bases(base.clone(), base),
            &ImportCredentials::default(),
            &ImportTarget::Playlist("https://open.spotify.com/playlist/0123456789abcdefghijkl".to_owned()),
            Some("Spotify import"),
            1_700_000_000,
        )
        .await
        .expect("import");
        assert_eq!(report.imported, 2, "full list wins over embed-limited list");
        assert_eq!(server.ranges.lock().expect("ranges").len(), 2);
    }

    #[tokio::test]
    async fn apple_album_lookup_imports_keyless() {
        let body = serde_json::to_string(&serde_json::json!({
            "results": [
                { "wrapperType": "collection", "collectionName": "Album", "artistName": "Artist", "artworkUrl100": "http://img/100x100bb.jpg" },
                { "wrapperType": "track", "trackId": 42, "trackName": "Song", "artistName": "Artist", "collectionName": "Album", "trackTimeMillis": 213000, "artworkUrl100": "http://img/100x100bb.jpg" }
            ]
        })).expect("lookup");
        let server = serve(body.into_bytes(), vec![Step::Send { limit: None }]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let report = import_tracks(
            &db,
            &AppleImportProvider::with_base(base),
            &ImportCredentials::default(),
            &ImportTarget::Playlist("https://music.apple.com/us/album/x/123456".to_owned()),
            Some("Apple import"),
            1_700_000_000,
        )
        .await
        .expect("import");
        assert_eq!(report.imported, 1);
        let track = crate::library::store::get_track(&db, "apple:42")
            .await
            .expect("get")
            .expect("track");
        assert_eq!(track.album.as_deref(), Some("Album"));
        assert_eq!(track.artwork_250.as_deref(), Some("http://img/600x600bb.jpg"));
    }

    #[tokio::test]
    async fn apple_playlist_scrape_walks_serialized_data() {
        let data = serde_json::json!({
            "results": { "playlist": {
                "contentDescriptor": { "kind": "playlist" },
                "title": "My Playlist",
                "tracks": [
                    { "attributes": { "name": "Song A", "artistName": "Artist A", "albumName": "Album A", "durationInMillis": 200000 } },
                    { "attributes": { "name": "Song B", "artistName": "Artist B", "albumName": "Album B", "durationInMillis": 210000 } }
                ]
            } }
        });
        let html = format!(
            "<html><script type=\"application/json\" id=\"serialized-server-data\">{data}</script></html>"
        );
        let server = serve(html.into_bytes(), vec![Step::Send { limit: None }]);
        let page_url = format!("{}/pl.abc123", server.url.trim_end_matches("/audio"));
        let db = temp_database().await;
        let report = import_tracks(
            &db,
            &AppleImportProvider::new(),
            &ImportCredentials::default(),
            &ImportTarget::Playlist(page_url),
            Some("Apple playlist"),
            1_700_000_000,
        )
        .await
        .expect("import");
        assert_eq!(report.imported, 2);
    }
}
