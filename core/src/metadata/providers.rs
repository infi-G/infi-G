//! Metadata providers (DECISION #29, B4.3): Deezer, iTunes and
//! MusicBrainz searches for stage 1, plus the Cover Art Archive for
//! stage 2. Research (endpoints, fields, limits, live samples) is in
//! `docs/API_DECISIONS.md`; each adapter makes at most one request per
//! track in stage 1.

use serde_json::Value;

use crate::lyrics::providers::{get_text, http_client, ProviderError};
use crate::metadata::record::{
    ArtworkEntry, MetadataFields, MetadataQuery, MusicBrainzIds, ProviderRecord,
};
use crate::streaming::BoxFuture;

/// Candidates kept per provider at most.
pub const MAX_CANDIDATES_PER_PROVIDER: usize = 5;

/// One stage-1 metadata provider.
pub trait MetadataProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn fetch<'a>(
        &'a self,
        query: &'a MetadataQuery,
    ) -> BoxFuture<'a, Result<Vec<ProviderRecord>, ProviderError>>;
}

/// Stage-2 artwork provider: artwork URLs for a MusicBrainz release.
pub trait CoverArtProvider: Send + Sync {
    fn fetch_artwork<'a>(
        &'a self,
        release_mbid: &'a str,
    ) -> BoxFuture<'a, Result<Vec<ArtworkEntry>, ProviderError>>;
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// Deezer: `GET /search/track?q=artist:"…" track:"…"`.
/// Live finding (2026-12-14): search currently answers with totals but
/// zero rows upstream; the parser simply yields no candidates today.
pub struct DeezerProvider {
    client: reqwest::Client,
    base_url: String,
}

impl DeezerProvider {
    pub fn new() -> Self {
        Self::with_base_url("https://api.deezer.com".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for DeezerProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MetadataProvider for DeezerProvider {
    fn id(&self) -> &'static str {
        "deezer"
    }

    fn fetch<'a>(
        &'a self,
        query: &'a MetadataQuery,
    ) -> BoxFuture<'a, Result<Vec<ProviderRecord>, ProviderError>> {
        Box::pin(async move {
            let artist = query.artists.first().cloned().unwrap_or_default();
            let q = format!("artist:\"{artist}\" track:\"{}\"", query.title);
            let mut url = reqwest::Url::parse(&format!("{}/search/track", self.base_url))
                .map_err(|error| ProviderError::Failed(format!("bad url: {error}")))?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("q", &q);
                pairs.append_pair("limit", &MAX_CANDIDATES_PER_PROVIDER.to_string());
            }
            let Some(body) = get_text(&self.client, url.as_str()).await? else {
                return Ok(Vec::new());
            };
            parse_deezer_search(&body)
        })
    }
}

/// Parse a Deezer `/search/track` response (pure).
pub fn parse_deezer_search(body: &str) -> Result<Vec<ProviderRecord>, ProviderError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| ProviderError::Failed(format!("deezer json: {error}")))?;
    let Some(rows) = value.get("data").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut records = Vec::new();
    for row in rows.iter().take(MAX_CANDIDATES_PER_PROVIDER) {
        let album = row.get("album");
        let mut artwork = Vec::new();
        if let Some(album) = album {
            for (key, width) in [("cover_medium", 250_i64), ("cover_big", 500), ("cover_xl", 1000)] {
                if let Some(url) = text(album, key) {
                    artwork.push(ArtworkEntry {
                        url,
                        width: Some(width),
                        kind: "Front".to_owned(),
                        source: "deezer".to_owned(),
                    });
                }
            }
        }
        records.push(ProviderRecord {
            provider: "deezer".to_owned(),
            title: text(row, "title"),
            artist: row.pointer("/artist/name").and_then(Value::as_str).map(str::to_owned),
            duration_ms: row.get("duration").and_then(Value::as_i64).map(|s| s * 1_000),
            fields: MetadataFields {
                isrc: text(row, "isrc"),
                album: album.and_then(|album| text(album, "title")),
                release_date: text(row, "release_date"),
                genres: Vec::new(),
                track_number: row.get("track_position").and_then(Value::as_i64),
                explicit: row.get("explicit_lyrics").and_then(Value::as_bool),
                label: None,
                musicbrainz: None,
                artwork,
            },
        });
    }
    Ok(records)
}

/// iTunes Search API: `GET /search?term=…&media=music&entity=song`.
pub struct ItunesProvider {
    client: reqwest::Client,
    base_url: String,
}

impl ItunesProvider {
    pub fn new() -> Self {
        Self::with_base_url("https://itunes.apple.com".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for ItunesProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MetadataProvider for ItunesProvider {
    fn id(&self) -> &'static str {
        "itunes"
    }

    fn fetch<'a>(
        &'a self,
        query: &'a MetadataQuery,
    ) -> BoxFuture<'a, Result<Vec<ProviderRecord>, ProviderError>> {
        Box::pin(async move {
            let term = match query.artists.first() {
                Some(artist) => format!("{artist} {}", query.title),
                None => query.title.clone(),
            };
            let mut url = reqwest::Url::parse(&format!("{}/search", self.base_url))
                .map_err(|error| ProviderError::Failed(format!("bad url: {error}")))?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("term", &term);
                pairs.append_pair("media", "music");
                pairs.append_pair("entity", "song");
                pairs.append_pair("limit", &MAX_CANDIDATES_PER_PROVIDER.to_string());
            }
            let Some(body) = get_text(&self.client, url.as_str()).await? else {
                return Ok(Vec::new());
            };
            parse_itunes_search(&body)
        })
    }
}

/// Parse an iTunes search response (pure).
pub fn parse_itunes_search(body: &str) -> Result<Vec<ProviderRecord>, ProviderError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| ProviderError::Failed(format!("itunes json: {error}")))?;
    let Some(rows) = value.get("results").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut records = Vec::new();
    for row in rows.iter().take(MAX_CANDIDATES_PER_PROVIDER) {
        let mut artwork = Vec::new();
        if let Some(url) = text(row, "artworkUrl100") {
            artwork.push(ArtworkEntry {
                url,
                width: Some(100),
                kind: "Front".to_owned(),
                source: "itunes".to_owned(),
            });
        }
        let explicit = text(row, "trackExplicitness").map(|value| value == "explicit");
        records.push(ProviderRecord {
            provider: "itunes".to_owned(),
            title: text(row, "trackName"),
            artist: text(row, "artistName"),
            duration_ms: row.get("trackTimeMillis").and_then(Value::as_i64),
            fields: MetadataFields {
                isrc: None,
                album: text(row, "collectionName"),
                release_date: text(row, "releaseDate"),
                genres: text(row, "primaryGenreName").into_iter().collect(),
                track_number: row.get("trackNumber").and_then(Value::as_i64),
                explicit,
                label: None,
                musicbrainz: None,
                artwork,
            },
        });
    }
    Ok(records)
}

/// MusicBrainz: `GET /ws/2/recording?query=…&fmt=json`.
pub struct MusicBrainzProvider {
    client: reqwest::Client,
    base_url: String,
}

impl MusicBrainzProvider {
    pub fn new() -> Self {
        Self::with_base_url("https://musicbrainz.org".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for MusicBrainzProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MetadataProvider for MusicBrainzProvider {
    fn id(&self) -> &'static str {
        "musicbrainz"
    }

    fn fetch<'a>(
        &'a self,
        query: &'a MetadataQuery,
    ) -> BoxFuture<'a, Result<Vec<ProviderRecord>, ProviderError>> {
        Box::pin(async move {
            let artist = query.artists.first().cloned().unwrap_or_default();
            let search = format!("recording:\"{}\" AND artist:\"{artist}\"", query.title);
            let mut url = reqwest::Url::parse(&format!("{}/ws/2/recording", self.base_url))
                .map_err(|error| ProviderError::Failed(format!("bad url: {error}")))?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("query", &search);
                pairs.append_pair("fmt", "json");
                pairs.append_pair("limit", &MAX_CANDIDATES_PER_PROVIDER.to_string());
            }
            let Some(body) = get_text(&self.client, url.as_str()).await? else {
                return Ok(Vec::new());
            };
            parse_musicbrainz_search(&body)
        })
    }
}

/// Parse a MusicBrainz recording search response (pure).
pub fn parse_musicbrainz_search(body: &str) -> Result<Vec<ProviderRecord>, ProviderError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| ProviderError::Failed(format!("musicbrainz json: {error}")))?;
    let Some(rows) = value.get("recordings").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut records = Vec::new();
    for row in rows.iter().take(MAX_CANDIDATES_PER_PROVIDER) {
        let mut artist_names: Vec<String> = Vec::new();
        let mut artist_ids: Vec<String> = Vec::new();
        if let Some(credits) = row.get("artist-credit").and_then(Value::as_array) {
            for credit in credits {
                if let Some(name) = credit.get("name").and_then(Value::as_str) {
                    artist_names.push(name.to_owned());
                }
                if let Some(id) = credit.pointer("/artist/id").and_then(Value::as_str) {
                    artist_ids.push(id.to_owned());
                }
            }
        }
        let release = row.get("releases").and_then(Value::as_array).and_then(|releases| releases.first());
        let release_id = release.and_then(|release| text(release, "id"));
        let genres = row
            .get("genres")
            .and_then(Value::as_array)
            .map(|genres| {
                genres
                    .iter()
                    .filter_map(|genre| genre.get("name").and_then(Value::as_str).map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        records.push(ProviderRecord {
            provider: "musicbrainz".to_owned(),
            title: text(row, "title"),
            artist: Some(artist_names.join(", ")).filter(|name| !name.is_empty()),
            duration_ms: row.get("length").and_then(Value::as_i64),
            fields: MetadataFields {
                isrc: row
                    .get("isrcs")
                    .and_then(Value::as_array)
                    .and_then(|isrcs| isrcs.first())
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                album: release.and_then(|release| text(release, "title")),
                release_date: release.and_then(|release| text(release, "date")),
                genres,
                track_number: None,
                explicit: row.get("explicit").and_then(Value::as_bool),
                label: None,
                musicbrainz: Some(MusicBrainzIds {
                    recording: text(row, "id"),
                    release: release_id,
                    artist_ids,
                }),
                artwork: Vec::new(),
            },
        });
    }
    Ok(records)
}

/// Cover Art Archive: `GET /release/{mbid}` (stage 2, artwork URLs only).
pub struct CoverArtArchiveProvider {
    client: reqwest::Client,
    base_url: String,
}

impl CoverArtArchiveProvider {
    pub fn new() -> Self {
        Self::with_base_url("https://coverartarchive.org".to_owned())
    }

    pub fn with_base_url(base_url: String) -> Self {
        Self {
            client: http_client(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for CoverArtArchiveProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl CoverArtProvider for CoverArtArchiveProvider {
    fn fetch_artwork<'a>(
        &'a self,
        release_mbid: &'a str,
    ) -> BoxFuture<'a, Result<Vec<ArtworkEntry>, ProviderError>> {
        Box::pin(async move {
            let url = format!("{}/release/{}", self.base_url, release_mbid);
            let Some(body) = get_text(&self.client, &url).await? else {
                return Ok(Vec::new());
            };
            parse_cover_art(&body)
        })
    }
}

/// Parse a Cover Art Archive release response into artwork entries:
/// the full image (unknown width) plus the 250/500 thumbnails, one
/// entry per offered size, kind from the first CAA type.
pub fn parse_cover_art(body: &str) -> Result<Vec<ArtworkEntry>, ProviderError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| ProviderError::Failed(format!("coverartarchive json: {error}")))?;
    let Some(images) = value.get("images").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for image in images {
        let kind = image
            .get("types")
            .and_then(Value::as_array)
            .and_then(|types| types.first())
            .and_then(Value::as_str)
            .unwrap_or("Front")
            .to_owned();
        let mut push = |url: Option<String>, width: Option<i64>| {
            if let Some(url) = url {
                entries.push(ArtworkEntry {
                    url,
                    width,
                    kind: kind.clone(),
                    source: "coverartarchive".to_owned(),
                });
            }
        };
        push(image.get("thumbnails").and_then(|t| text(t, "small")), Some(250));
        push(image.get("thumbnails").and_then(|t| text(t, "large")), Some(500));
        push(text(image, "image"), None);
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_deezer_search_rows_and_the_empty_live_shape() {
        let body = r#"{"data":[{"title":"Song","duration":213,"isrc":"GB1","explicit_lyrics":true,"track_position":3,"release_date":"1987-07-27","artist":{"name":"Artist"},"album":{"title":"Album","cover_medium":"m250","cover_big":"m500","cover_xl":"m1000"}}],"total":1}"#;
        let records = parse_deezer_search(body).expect("parse");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].duration_ms, Some(213_000));
        assert_eq!(records[0].fields.artwork.len(), 3);
        assert_eq!(records[0].fields.explicit, Some(true));

        // The live 2026-12-14 shape: totals but zero rows.
        assert!(parse_deezer_search(r#"{"data":[],"total":68}"#).expect("parse").is_empty());
    }

    #[test]
    fn parses_itunes_search_rows() {
        let body = r#"{"resultCount":1,"results":[{"trackName":"Song","artistName":"Artist","collectionName":"Album","trackTimeMillis":213573,"releaseDate":"1987-07-27T07:00:00Z","primaryGenreName":"Pop","trackNumber":1,"trackExplicitness":"explicit","artworkUrl100":"http://x/100x100bb.jpg"}]}"#;
        let records = parse_itunes_search(body).expect("parse");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].fields.genres, vec!["Pop".to_owned()]);
        assert_eq!(records[0].fields.explicit, Some(true));
        assert_eq!(records[0].fields.artwork[0].width, Some(100));
    }

    #[test]
    fn parses_musicbrainz_search_rows_with_ids() {
        let body = r#"{"recordings":[{"id":"rec-1","title":"Song","length":213000,"isrcs":["GB1"],"artist-credit":[{"name":"Artist","artist":{"id":"art-1"}}],"releases":[{"id":"rel-1","title":"Album","date":"1987-07-27"}],"genres":[{"name":"Pop"}]}]}"#;
        let records = parse_musicbrainz_search(body).expect("parse");
        assert_eq!(records.len(), 1);
        let ids = records[0].fields.musicbrainz.clone().expect("ids");
        assert_eq!(ids.recording.as_deref(), Some("rec-1"));
        assert_eq!(ids.release.as_deref(), Some("rel-1"));
        assert_eq!(ids.artist_ids, vec!["art-1".to_owned()]);
        assert_eq!(records[0].fields.genres, vec!["Pop".to_owned()]);
    }

    #[test]
    fn parses_cover_art_sizes() {
        let body = r#"{"images":[{"image":"http://x/full.jpg","thumbnails":{"large":"http://x/500.jpg","small":"http://x/250.jpg"},"types":["Front"]}]}"#;
        let entries = parse_cover_art(body).expect("parse");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].width, Some(250));
        assert_eq!(entries[1].width, Some(500));
        assert_eq!(entries[2].width, None);
        assert_eq!(entries[0].kind, "Front");
        assert_eq!(entries[0].source, "coverartarchive");
    }
}
