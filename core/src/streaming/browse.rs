//! Discovery browse feeds: home, charts, and moods/genres (DECISION #21, B3.2).
//!
//! One plain serde shelf model is shared by every feed. The parser works on
//! the raw InnerTube browse response because the vendored explore parser
//! discards shelf grouping (and never populates moods/genres); parsing here
//! lets unknown shelf renderers be skipped and counted instead of silently
//! dropped. Requests go through the vendored session's per-request
//! `WEB_REMIX` client selection, which clones the client context per
//! request and never mutates the shared session, so playlist/session
//! identity cannot drift between calls.
//!
//! B3.3 adds the region handling and the SQLite browse cache on top of this
//! module; paging here is already capped at [`MAX_PAGES_PER_CALL`] pages per
//! [`MusicBrowse::feed`] call.

use std::sync::Arc;

use innertube_rs::{Innertube, InnertubeError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::AppError;
use crate::logging::{LogLevel, LogWriter};
use crate::streaming::resolve::BoxFuture;
use crate::streaming::search::{classify_search, parse_duration_ms};

/// Hard cap on native pages one [`MusicBrowse::feed`] call may follow.
pub const MAX_PAGES_PER_CALL: usize = 5;

/// Log category for browse diagnostics.
pub const BROWSE_CATEGORY: &str = "browse";

/// Which browse destination a feed came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowseKind {
    Home,
    Charts,
    MoodsGenres,
}

impl BrowseKind {
    pub const fn browse_id(self) -> &'static str {
        match self {
            BrowseKind::Home => "FEmusic_home",
            BrowseKind::Charts => "FEmusic_charts",
            BrowseKind::MoodsGenres => "FEmusic_moods_and_genres",
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            BrowseKind::Home => "home",
            BrowseKind::Charts => "charts",
            BrowseKind::MoodsGenres => "moods_genres",
        }
    }
}

/// What a shelf mostly contains. `Mixed` is the honest answer for home
/// shelves that blend tracks and cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShelfKind {
    Mixed,
    Tracks,
    Albums,
    Artists,
    Playlists,
    Videos,
    Charts,
    MoodsGenres,
}

impl ShelfKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            ShelfKind::Mixed => "mixed",
            ShelfKind::Tracks => "tracks",
            ShelfKind::Albums => "albums",
            ShelfKind::Artists => "artists",
            ShelfKind::Playlists => "playlists",
            ShelfKind::Videos => "videos",
            ShelfKind::Charts => "charts",
            ShelfKind::MoodsGenres => "moods_genres",
        }
    }

    const fn from_item(kind: ShelfItemKind) -> Self {
        match kind {
            ShelfItemKind::Track => ShelfKind::Tracks,
            ShelfItemKind::Album => ShelfKind::Albums,
            ShelfItemKind::Artist => ShelfKind::Artists,
            ShelfItemKind::Playlist => ShelfKind::Playlists,
            ShelfItemKind::Video => ShelfKind::Videos,
            ShelfItemKind::Chart => ShelfKind::Charts,
            ShelfItemKind::MoodGenre => ShelfKind::MoodsGenres,
        }
    }
}

/// The kind of one shelf entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShelfItemKind {
    Track,
    Album,
    Artist,
    Playlist,
    Video,
    Chart,
    MoodGenre,
}

impl ShelfItemKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            ShelfItemKind::Track => "track",
            ShelfItemKind::Album => "album",
            ShelfItemKind::Artist => "artist",
            ShelfItemKind::Playlist => "playlist",
            ShelfItemKind::Video => "video",
            ShelfItemKind::Chart => "chart",
            ShelfItemKind::MoodGenre => "mood_genre",
        }
    }
}

/// One entry on a shelf. `id` is namespaced for playable items
/// (`yt:<video_id>`); browse destinations that are not videos (albums,
/// artists, playlists, charts, moods) carry their browse id verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfItem {
    pub id: String,
    pub kind: ShelfItemKind,
    pub title: String,
    pub subtitle: Option<String>,
    pub thumbnail: Option<String>,
    pub duration_ms: Option<u64>,
}

/// One shelf: a titled row of items from a browse response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    pub id: String,
    pub title: String,
    pub kind: ShelfKind,
    pub items: Vec<ShelfItem>,
}

/// One native browse page (or the aggregation [`MusicBrowse::feed`] returns
/// after following continuations). Plain data with no lifetimes or generics,
/// so B3.3 can serialise it into the browse cache unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfFeed {
    pub kind: BrowseKind,
    pub shelves: Vec<Shelf>,
    /// Opaque token for the next native page; `None` on the last page.
    pub continuation: Option<String>,
    /// Sections whose renderer this build does not understand. They are
    /// skipped (never fatal) and counted here and in the `browse` log.
    #[serde(default)]
    pub unknown_shelves: usize,
}

/// Browse client over the shared guest session.
pub struct MusicBrowse {
    fetcher: Arc<dyn BrowseFetcher>,
}

impl MusicBrowse {
    /// Browse over `session`, logging unknown-shelf skips to `writer` when
    /// one is supplied.
    pub fn new(session: Arc<Innertube>, writer: Option<Arc<LogWriter>>) -> Self {
        Self {
            fetcher: Arc::new(SessionFetcher { session, writer }),
        }
    }

    /// One native page of `kind`.
    pub async fn page(
        &self,
        kind: BrowseKind,
        continuation: Option<&str>,
    ) -> Result<ShelfFeed, AppError> {
        let continuation = continuation
            .filter(|token| !token.is_empty())
            .map(ToOwned::to_owned);
        self.fetcher.fetch(kind, continuation).await
    }

    /// A feed call: follow continuations for at most
    /// [`MAX_PAGES_PER_CALL`] native pages and aggregate their shelves. The
    /// aggregate's `continuation` is the token after the last fetched page,
    /// so a caller may resume with [`Self::page`].
    pub async fn feed(&self, kind: BrowseKind) -> Result<ShelfFeed, AppError> {
        let mut shelves = Vec::new();
        let mut unknown_shelves = 0usize;
        let mut next: Option<String> = None;

        for _ in 0..MAX_PAGES_PER_CALL {
            let page = self.page(kind, next.as_deref()).await?;
            unknown_shelves += page.unknown_shelves;
            shelves.extend(page.shelves);
            next = page.continuation;
            if next.is_none() {
                break;
            }
        }

        Ok(ShelfFeed {
            kind,
            shelves,
            continuation: next,
            unknown_shelves,
        })
    }

    /// Home feed (`FEmusic_home`), up to the per-call page cap.
    pub async fn home(&self) -> Result<ShelfFeed, AppError> {
        self.feed(BrowseKind::Home).await
    }

    /// Charts feed (`FEmusic_charts`), up to the per-call page cap.
    pub async fn charts(&self) -> Result<ShelfFeed, AppError> {
        self.feed(BrowseKind::Charts).await
    }

    /// Moods & genres feed (`FEmusic_moods_and_genres`), up to the cap.
    pub async fn moods_genres(&self) -> Result<ShelfFeed, AppError> {
        self.feed(BrowseKind::MoodsGenres).await
    }
}

trait BrowseFetcher: Send + Sync {
    fn fetch<'a>(
        &'a self,
        kind: BrowseKind,
        continuation: Option<String>,
    ) -> BoxFuture<'a, Result<ShelfFeed, AppError>>;
}

struct SessionFetcher {
    session: Arc<Innertube>,
    writer: Option<Arc<LogWriter>>,
}

impl BrowseFetcher for SessionFetcher {
    fn fetch<'a>(
        &'a self,
        kind: BrowseKind,
        continuation: Option<String>,
    ) -> BoxFuture<'a, Result<ShelfFeed, AppError>> {
        Box::pin(async move {
            let payload = match continuation.as_deref() {
                Some(token) => json!({ "continuation": token }),
                None => json!({ "browseId": kind.browse_id() }),
            };

            // The vendored session selects the WEB_REMIX client identity for
            // the `YTMUSIC` selector: it clones the context per request and
            // rewrites client_name to WEB_REMIX, so the shared session is
            // never mutated. (The literal string "WEB_REMIX" is rejected by
            // the vendor's client whitelist.)
            let response = self
                .session
                .session
                .post_innertube_client("YTMUSIC", "/browse", payload)
                .await
                .map_err(|error| classify_search(kind.browse_id(), error))?;
            let raw: Value = response
                .json()
                .await
                .map_err(|error| classify_search(kind.browse_id(), InnertubeError::Network(error)))?;

            let page = parse_feed(kind, &raw);
            if page.feed.unknown_shelves > 0 {
                let message = format!(
                    "unknown shelves skipped: kind={} count={} renderers={}",
                    kind.as_str(),
                    page.feed.unknown_shelves,
                    page.unknown_renderers.join(",")
                );
                match &self.writer {
                    Some(writer) => writer.write(LogLevel::Warn, BROWSE_CATEGORY, &message),
                    None => tracing::warn!("{message}"),
                }
            }

            Ok(page.feed)
        })
    }
}

struct ParsedPage {
    feed: ShelfFeed,
    unknown_renderers: Vec<String>,
}

/// Parse one raw browse response into plain shelf data.
///
/// Known shelf renderers (`musicCarouselShelfRenderer`,
/// `musicShelfRenderer`, `gridRenderer`) become shelves; anything else is
/// skipped and counted in `unknown_renderers` so one unrecognised section
/// can never discard the shelves around it.
fn parse_feed(kind: BrowseKind, raw: &Value) -> ParsedPage {
    let mut shelves = Vec::new();
    let mut unknown_renderers = Vec::new();

    if let Some(sections) = sections_of(raw) {
        for (index, section) in sections.iter().enumerate() {
            match parse_section(kind, section, index) {
                SectionOutcome::Shelf(shelf) => shelves.push(shelf),
                SectionOutcome::Empty => {}
                SectionOutcome::Unknown(renderers) => unknown_renderers.extend(renderers),
            }
        }
    }

    let unknown_shelves = unknown_renderers.len();
    ParsedPage {
        feed: ShelfFeed {
            kind,
            shelves,
            continuation: continuation_of(raw),
            unknown_shelves,
        },
        unknown_renderers,
    }
}

enum SectionOutcome {
    Shelf(Shelf),
    /// A recognised renderer with no parseable items.
    Empty,
    Unknown(Vec<String>),
}

const KNOWN_SHELVES: [&str; 3] = [
    "musicCarouselShelfRenderer",
    "musicShelfRenderer",
    "gridRenderer",
];

fn parse_section(feed_kind: BrowseKind, section: &Value, index: usize) -> SectionOutcome {
    let Some(map) = section.as_object() else {
        return SectionOutcome::Unknown(vec!["<non-object section>".to_owned()]);
    };

    let Some(renderer_key) = KNOWN_SHELVES.iter().find(|key| map.contains_key(**key)) else {
        return SectionOutcome::Unknown(map.keys().cloned().collect());
    };
    let renderer = &map[*renderer_key];

    let contents = renderer
        .get("contents")
        .or_else(|| renderer.get("items"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();

    let items: Vec<ShelfItem> = contents
        .iter()
        .filter_map(|item| parse_item(feed_kind, item))
        .collect();
    if items.is_empty() {
        return SectionOutcome::Empty;
    }

    let title = shelf_title(renderer_key, renderer);
    let id = renderer
        .get("shelfId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| slug_or_index(&title, feed_kind, index));

    SectionOutcome::Shelf(Shelf {
        kind: shelf_kind(feed_kind, &title, &items),
        id,
        title,
        items,
    })
}

fn shelf_title(renderer_key: &str, renderer: &Value) -> String {
    let paths: &[&str] = match renderer_key {
        "musicCarouselShelfRenderer" => &[
            "/header/musicCarouselShelfBasicHeaderRenderer/title",
            "/header/musicCarouselShelfBasicHeaderRenderer/strapline",
        ],
        "musicShelfRenderer" => &["/header/musicShelfHeaderRenderer/title"],
        _ => &["/header/gridHeaderRenderer/title", "/header/title"],
    };

    paths
        .iter()
        .find_map(|path| renderer.pointer(path))
        .map(concat_texts)
        .map(|text| text.trim().to_owned())
        .unwrap_or_default()
}

fn shelf_kind(feed_kind: BrowseKind, title: &str, items: &[ShelfItem]) -> ShelfKind {
    if feed_kind == BrowseKind::MoodsGenres
        || title.eq_ignore_ascii_case("Moods & genres")
        || items.iter().all(|item| item.kind == ShelfItemKind::MoodGenre)
    {
        return ShelfKind::MoodsGenres;
    }
    if items.iter().all(|item| item.kind == ShelfItemKind::Chart) {
        return ShelfKind::Charts;
    }

    let first = items.first().map(|item| item.kind);
    match first {
        Some(kind) if items.iter().all(|item| item.kind == kind) => ShelfKind::from_item(kind),
        _ => ShelfKind::Mixed,
    }
}

fn parse_item(feed_kind: BrowseKind, item: &Value) -> Option<ShelfItem> {
    if let Some(renderer) = item.get("musicResponsiveListItemRenderer") {
        responsive_item(renderer)
    } else if let Some(renderer) = item.get("musicTwoRowItemRenderer") {
        two_row_item(feed_kind, renderer)
    } else if let Some(renderer) = item.get("musicNavigationButtonRenderer") {
        navigation_button_item(feed_kind, renderer)
    } else if let Some(renderer) = item.get("musicMultiRowListItemRenderer") {
        multi_row_item(renderer)
    } else {
        None
    }
}

fn responsive_item(renderer: &Value) -> Option<ShelfItem> {
    let columns: Vec<String> = renderer
        .get("flexColumns")
        .and_then(Value::as_array)
        .map(|cols| cols.iter().map(concat_texts).collect())
        .unwrap_or_default();
    let title = columns.first().map(|text| text.trim().to_owned())?;
    if title.is_empty() {
        return None;
    }

    let subtitle = columns
        .iter()
        .skip(1)
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty() && *text != title)
        .reduce(|acc, text| format!("{acc} • {text}"));

    let duration_ms = fixed_columns_duration(renderer)
        .or_else(|| columns.iter().skip(1).find_map(|text| duration_of_text(text)));

    if let Some(video_id) = renderer
        .pointer("/playlistItemData/videoId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .or_else(|| {
            renderer
                .pointer("/navigationEndpoint/watchEndpoint/videoId")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
        })
    {
        return Some(ShelfItem {
            id: format!("yt:{video_id}"),
            kind: ShelfItemKind::Track,
            title,
            subtitle,
            thumbnail: best_thumbnail(renderer),
            duration_ms,
        });
    }

    let browse_id = renderer
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())?;
    Some(ShelfItem {
        kind: classify_browse_id(browse_id),
        id: browse_id.to_owned(),
        title,
        subtitle,
        thumbnail: best_thumbnail(renderer),
        duration_ms: None,
    })
}

fn two_row_item(feed_kind: BrowseKind, renderer: &Value) -> Option<ShelfItem> {
    let title = renderer
        .pointer("/title")
        .map(concat_texts)
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())?;
    let subtitle = renderer
        .pointer("/subtitle")
        .map(concat_texts)
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let thumbnail = best_thumbnail(renderer);

    if let Some(video_id) = renderer
        .pointer("/navigationEndpoint/watchEndpoint/videoId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
    {
        let duration_ms = renderer
            .pointer("/thumbnailOverlay")
            .map(concat_texts)
            .and_then(|text| duration_of_text(&text));
        return Some(ShelfItem {
            id: format!("yt:{video_id}"),
            kind: ShelfItemKind::Video,
            title,
            subtitle,
            thumbnail,
            duration_ms,
        });
    }

    let browse_id = renderer
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())?;
    let kind = if feed_kind == BrowseKind::MoodsGenres {
        ShelfItemKind::MoodGenre
    } else {
        classify_browse_id(browse_id)
    };
    Some(ShelfItem {
        id: browse_id.to_owned(),
        kind,
        title,
        subtitle,
        thumbnail,
        duration_ms: None,
    })
}

fn navigation_button_item(feed_kind: BrowseKind, renderer: &Value) -> Option<ShelfItem> {
    let title = renderer
        .pointer("/buttonText")
        .map(concat_texts)
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())?;
    let browse_id = renderer
        .pointer("/clickCommand/browseEndpoint/browseId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())?;

    Some(ShelfItem {
        id: browse_id.to_owned(),
        kind: if feed_kind == BrowseKind::MoodsGenres {
            ShelfItemKind::MoodGenre
        } else {
            ShelfItemKind::Chart
        },
        title,
        subtitle: None,
        thumbnail: best_thumbnail(renderer),
        duration_ms: None,
    })
}

fn multi_row_item(renderer: &Value) -> Option<ShelfItem> {
    let title = renderer
        .pointer("/title")
        .map(concat_texts)
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())?;
    let subtitle = ["/subtitle", "/secondTitle"]
        .iter()
        .filter_map(|path| renderer.pointer(path))
        .map(concat_texts)
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .reduce(|acc, text| if acc == text { acc } else { format!("{acc} • {text}") });
    let thumbnail = best_thumbnail(renderer);

    if let Some(video_id) = renderer
        .pointer("/onTap/watchEndpoint/videoId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
    {
        return Some(ShelfItem {
            id: format!("yt:{video_id}"),
            kind: ShelfItemKind::Video,
            title,
            subtitle,
            thumbnail,
            duration_ms: None,
        });
    }

    let browse_id = renderer
        .pointer("/onTap/browseEndpoint/browseId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())?;
    Some(ShelfItem {
        kind: classify_browse_id(browse_id),
        id: browse_id.to_owned(),
        title,
        subtitle,
        thumbnail,
        duration_ms: None,
    })
}

/// Classify a browse id by its well-known prefix. Unknown shapes default to
/// playlists (the dominant card type); the raw id is always preserved.
fn classify_browse_id(browse_id: &str) -> ShelfItemKind {
    if browse_id.starts_with("MPREb_") || browse_id.starts_with("MPRE") {
        ShelfItemKind::Album
    } else if browse_id.starts_with("UC") || browse_id.starts_with("MPLA") {
        ShelfItemKind::Artist
    } else if browse_id.starts_with("FE") {
        ShelfItemKind::Chart
    } else {
        ShelfItemKind::Playlist
    }
}

fn fixed_columns_duration(renderer: &Value) -> Option<u64> {
    renderer
        .pointer("/fixedColumns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find_map(|column| duration_of_text(&concat_texts(column)))
}

fn duration_of_text(text: &str) -> Option<u64> {
    let ms = parse_duration_ms(text.trim());
    (ms > 0).then_some(ms)
}

/// Concatenate the display text under `value`: `runs[].text` fragments and
/// `simpleText` strings only. Tracking params, endpoint blobs and other
/// metadata strings that happen to live nearby are not display text and are
/// never collected.
fn concat_texts(value: &Value) -> String {
    let mut parts = Vec::new();
    collect_texts(value, &mut parts);
    parts.join("")
}

fn collect_texts(value: &Value, parts: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if key == "text" || key == "simpleText" {
                    match child.as_str() {
                        Some(text) => parts.push(text.to_owned()),
                        None => collect_texts(child, parts),
                    }
                } else {
                    collect_texts(child, parts);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_texts(item, parts);
            }
        }
        // Bare strings are metadata (params, ids) unless a `text` key above
        // claimed them; never harvest them directly.
        Value::String(_) => {}
        _ => {}
    }
}

/// Largest thumbnail anywhere under `value` (by declared width×height when
/// present, otherwise the last url seen).
fn best_thumbnail(value: &Value) -> Option<String> {
    fn walk(value: &Value, best: &mut Option<(u64, String)>) {
        match value {
            Value::Object(map) => {
                if let Some(thumbs) = map.get("thumbnails").and_then(Value::as_array) {
                    for thumb in thumbs {
                        let Some(url) = thumb.get("url").and_then(Value::as_str) else {
                            continue;
                        };
                        let area = thumb
                            .get("width")
                            .and_then(Value::as_i64)
                            .unwrap_or(0)
                            .max(0) as u64
                            * thumb
                                .get("height")
                                .and_then(Value::as_i64)
                                .unwrap_or(0)
                                .max(0) as u64;
                        if best.as_ref().is_none_or(|(best_area, _)| area >= *best_area) {
                            *best = Some((area, url.to_owned()));
                        }
                    }
                }
                for child in map.values() {
                    walk(child, best);
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, best);
                }
            }
            _ => {}
        }
    }

    let mut best = None;
    walk(value, &mut best);
    best.map(|(_, url)| url)
}

fn slug_or_index(title: &str, kind: BrowseKind, index: usize) -> String {
    let slug: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");

    if slug.is_empty() {
        format!("{}-{index}", kind.as_str())
    } else {
        slug.chars().take(64).collect()
    }
}

fn sections_of(raw: &Value) -> Option<&Vec<Value>> {
    raw.pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .or_else(|| raw.pointer("/continuationContents/sectionListContinuation/contents"))
        .and_then(Value::as_array)
}

fn continuation_of(raw: &Value) -> Option<String> {
    [
        "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/continuations/0/nextContinuationData/continuation",
        "/continuationContents/sectionListContinuation/continuations/0/nextContinuationData/continuation",
        "/continuationContents/sectionListContinuation/continuations/0/reloadContinuationData/continuation",
    ]
    .iter()
    .find_map(|path| raw.pointer(path))
    .and_then(Value::as_str)
    .filter(|token| !token.is_empty())
    .map(ToOwned::to_owned)
    .or_else(|| find_next_continuation(raw))
}

fn find_next_continuation(value: &Value) -> Option<String> {
    match value {
        Value::Object(map) => {
            if let Some(token) = map
                .get("nextContinuationData")
                .and_then(|data| data.get("continuation"))
                .and_then(Value::as_str)
                .filter(|token| !token.is_empty())
            {
                return Some(token.to_owned());
            }
            map.values().find_map(find_next_continuation)
        }
        Value::Array(items) => items.iter().find_map(find_next_continuation),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn browse_json(sections: Value, continuation: Option<&str>) -> Value {
        let mut section_list = json!({ "contents": sections });
        if let Some(token) = continuation {
            section_list["continuations"] =
                json!([{ "nextContinuationData": { "continuation": token } }]);
        }
        json!({
            "contents": {
                "singleColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": { "sectionListRenderer": section_list }
                        }
                    }]
                }
            }
        })
    }

    fn responsive_track() -> Value {
        json!({
            "musicResponsiveListItemRenderer": {
                "flexColumns": [
                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Song One", "navigationEndpoint": { "watchEndpoint": { "videoId": "abc12345678", "params": "DO-NOT-COLLECT" } } }] } } },
                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [
                        { "text": "Artist One" }, { "text": " • " }, { "text": "Album One" }
                    ] } } }
                ],
                "fixedColumns": [
                    { "musicResponsiveListItemFixedColumnRenderer": { "text": { "runs": [{ "text": "3:45" }] } } }
                ],
                "playlistItemData": { "videoId": "abc12345678" },
                "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                    { "url": "https://img/small.jpg", "width": 60, "height": 60 },
                    { "url": "https://img/big.jpg", "width": 226, "height": 226 }
                ] } } }
            }
        })
    }

    fn two_row_album() -> Value {
        json!({
            "musicTwoRowItemRenderer": {
                "title": { "runs": [{ "text": "Album One" }] },
                "subtitle": { "runs": [{ "text": "Artist One" }, { "text": " • " }, { "text": "2024" }] },
                "thumbnailRenderer": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                    { "url": "https://img/album.jpg", "width": 226, "height": 226 }
                ] } } },
                "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREb_test" } }
            }
        })
    }

    #[test]
    fn home_shelves_parse_and_unknown_sections_are_counted_not_fatal() {
        let raw = browse_json(
            json!([
                { "musicTastebuilderShelfRenderer": { "primaryText": { "runs": [{ "text": "Keep your taste updated" }] } } },
                {
                    "musicCarouselShelfRenderer": {
                        "shelfId": "shelf-tracks",
                        "header": { "musicCarouselShelfBasicHeaderRenderer": { "title": { "runs": [{ "text": "Top tracks" }] } } },
                        "contents": [responsive_track()]
                    }
                },
                {
                    "musicCarouselShelfRenderer": {
                        "header": { "musicCarouselShelfBasicHeaderRenderer": { "title": { "runs": [{ "text": "New albums" }] } } },
                        "contents": [two_row_album(), { "musicUnknownItemRenderer": {} }]
                    }
                }
            ]),
            Some("tok-next"),
        );

        let page = parse_feed(BrowseKind::Home, &raw);

        assert_eq!(page.feed.kind, BrowseKind::Home);
        assert_eq!(page.feed.continuation.as_deref(), Some("tok-next"));
        assert_eq!(page.feed.unknown_shelves, 1);
        assert_eq!(
            page.unknown_renderers,
            vec!["musicTastebuilderShelfRenderer".to_owned()]
        );
        assert_eq!(page.feed.shelves.len(), 2, "good shelves survive the unknown one");

        let tracks = &page.feed.shelves[0];
        assert_eq!(tracks.id, "shelf-tracks");
        assert_eq!(tracks.title, "Top tracks");
        assert_eq!(tracks.kind, ShelfKind::Tracks);
        assert_eq!(tracks.items.len(), 1);
        assert_eq!(tracks.items[0].id, "yt:abc12345678");
        assert_eq!(tracks.items[0].kind, ShelfItemKind::Track);
        assert_eq!(tracks.items[0].title, "Song One");
        assert_eq!(
            tracks.items[0].subtitle.as_deref(),
            Some("Artist One • Album One")
        );
        assert_eq!(
            tracks.items[0].thumbnail.as_deref(),
            Some("https://img/big.jpg")
        );
        assert_eq!(tracks.items[0].duration_ms, Some(225_000));

        let albums = &page.feed.shelves[1];
        assert_eq!(albums.id, "new-albums");
        assert_eq!(albums.kind, ShelfKind::Albums);
        assert_eq!(albums.items.len(), 1, "unknown items inside a shelf are skipped");
        assert_eq!(albums.items[0].id, "MPREb_test");
        assert_eq!(albums.items[0].kind, ShelfItemKind::Album);
    }

    #[test]
    fn charts_artists_and_moods_parse_into_the_shared_model() {
        let artist_item = json!({
            "musicResponsiveListItemRenderer": {
                "flexColumns": [
                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Artist One" }] } } },
                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "2M subscribers" }] } } }
                ],
                "navigationEndpoint": { "browseEndpoint": { "browseId": "UCtestchannel" } }
            }
        });
        let charts_raw = browse_json(
            json!([{
                "musicCarouselShelfRenderer": {
                    "header": { "musicCarouselShelfBasicHeaderRenderer": { "title": { "runs": [{ "text": "Top artists" }] } } },
                    "contents": [artist_item]
                }
            }]),
            None,
        );

        let charts = parse_feed(BrowseKind::Charts, &charts_raw).feed;
        assert_eq!(charts.shelves.len(), 1);
        assert_eq!(charts.shelves[0].kind, ShelfKind::Artists);
        assert_eq!(charts.shelves[0].items[0].kind, ShelfItemKind::Artist);
        assert_eq!(charts.shelves[0].items[0].id, "UCtestchannel");

        let moods_raw = browse_json(
            json!([{
                "gridRenderer": {
                    "header": { "gridHeaderRenderer": { "title": { "runs": [{ "text": "Moods" }] } } },
                    "items": [{
                        "musicNavigationButtonRenderer": {
                            "buttonText": { "runs": [{ "text": "Chill" }] },
                            "clickCommand": { "browseEndpoint": { "browseId": "FEmusic_mood_chill" } }
                        }
                    }]
                }
            }]),
            None,
        );

        let moods = parse_feed(BrowseKind::MoodsGenres, &moods_raw).feed;
        assert_eq!(moods.shelves.len(), 1);
        assert_eq!(moods.shelves[0].kind, ShelfKind::MoodsGenres);
        assert_eq!(moods.shelves[0].items[0].kind, ShelfItemKind::MoodGenre);
        assert_eq!(moods.shelves[0].items[0].title, "Chill");
        assert_eq!(moods.shelves[0].items[0].id, "FEmusic_mood_chill");
    }

    #[test]
    fn empty_sections_and_missing_continuation_yield_an_empty_feed() {
        let raw = browse_json(
            json!([{
                "musicCarouselShelfRenderer": {
                    "header": { "musicCarouselShelfBasicHeaderRenderer": { "title": { "runs": [{ "text": "Empty" }] } } },
                    "contents": []
                }
            }]),
            None,
        );

        let page = parse_feed(BrowseKind::Home, &raw).feed;
        assert!(page.shelves.is_empty());
        assert_eq!(page.continuation, None);
        assert_eq!(page.unknown_shelves, 0);
    }

    struct SeqFetcher {
        calls: AtomicUsize,
        pages: usize,
    }

    impl BrowseFetcher for SeqFetcher {
        fn fetch<'a>(
            &'a self,
            kind: BrowseKind,
            _continuation: Option<String>,
        ) -> BoxFuture<'a, Result<ShelfFeed, AppError>> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            let pages = self.pages;
            Box::pin(async move {
                let mut feed = ShelfFeed {
                    kind,
                    shelves: vec![Shelf {
                        id: format!("shelf-{call}"),
                        title: format!("Shelf {call}"),
                        kind: ShelfKind::Mixed,
                        items: Vec::new(),
                    }],
                    continuation: Some("next".to_owned()),
                    unknown_shelves: 1,
                };
                if call + 1 >= pages {
                    feed.continuation = None;
                }
                Ok(feed)
            })
        }
    }

    #[tokio::test]
    async fn feed_aggregation_stops_at_the_page_cap() {
        let fetcher = Arc::new(SeqFetcher {
            calls: AtomicUsize::new(0),
            pages: usize::MAX,
        });
        let browse = MusicBrowse {
            fetcher: fetcher.clone(),
        };

        let feed = browse.feed(BrowseKind::Home).await.expect("feed");

        assert_eq!(fetcher.calls.load(Ordering::SeqCst), MAX_PAGES_PER_CALL);
        assert_eq!(feed.shelves.len(), MAX_PAGES_PER_CALL);
        assert_eq!(feed.continuation.as_deref(), Some("next"));
        assert_eq!(feed.unknown_shelves, MAX_PAGES_PER_CALL);
    }

    #[tokio::test]
    async fn feed_stops_when_continuation_runs_out() {
        let fetcher = Arc::new(SeqFetcher {
            calls: AtomicUsize::new(0),
            pages: 2,
        });
        let browse = MusicBrowse {
            fetcher: fetcher.clone(),
        };

        let feed = browse.feed(BrowseKind::Home).await.expect("feed");

        assert_eq!(fetcher.calls.load(Ordering::SeqCst), 2);
        assert_eq!(feed.shelves.len(), 2);
        assert_eq!(feed.continuation, None);
    }
}
