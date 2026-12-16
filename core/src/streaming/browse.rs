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
//! B3.3 adds region resolution (stored setting, then the injected system
//! locale — never written back to settings) and the SQLite browse cache
//! with stale-while-revalidate on top of this module. Paging is capped at
//! [`MAX_PAGES_PER_CALL`] pages per [`MusicBrowse::feed`] call, and the
//! cached [`BrowseService::feed`] follows the same cap.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use innertube_rs::{Innertube, InnertubeError, SessionOptions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::{browse_cache_get, browse_cache_put, get_setting, Database};
use crate::error::AppError;
use crate::logging::{LogLevel, LogWriter};
use crate::streaming::resolve::{now_unix, BoxFuture};
use crate::streaming::search::{classify_search, parse_duration_ms};

/// Hard cap on native pages one [`MusicBrowse::feed`] call may follow.
pub const MAX_PAGES_PER_CALL: usize = 5;

/// Log category for browse diagnostics.
pub const BROWSE_CATEGORY: &str = "browse";

/// Cache-key region when neither a stored setting nor a locale value yields
/// a region: no `gl` override is sent (the service default applies) and the
/// cache row is keyed `-` so the unknown case never collides with a real
/// region (#21 review follow-up).
pub const UNKNOWN_REGION: &str = "-";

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

/// One browse request: a feed kind plus the region/language it is resolved
/// for. Region and language are request-scoped (stored setting, else the
/// system locale for this request only) and are never persisted back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowseRequest {
    pub kind: BrowseKind,
    pub region: String,
    pub language: String,
    pub continuation: Option<String>,
}

/// Browse client over the shared guest session.
#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
pub struct MusicBrowse {
    fetcher: Arc<dyn BrowseFetcher>,
    region: String,
    language: String,
}

#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
impl MusicBrowse {
    /// Browse over `session`, logging unknown-shelf skips to `writer` when
    /// one is supplied. The session's own `gl`/`hl` become the request
    /// region/language for direct (uncached) calls.
    pub fn new(session: Arc<Innertube>, writer: Option<Arc<LogWriter>>) -> Self {
        let region = session.session.context.client.gl.clone();
        let language = session.session.context.client.hl.clone();
        Self {
            fetcher: Arc::new(SessionFetcher { session, writer }),
            region,
            language,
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
        self.fetcher
            .fetch_page(&BrowseRequest {
                kind,
                region: self.region.clone(),
                language: self.language.clone(),
                continuation,
            })
            .await
    }

    /// A feed call: follow continuations for at most
    /// [`MAX_PAGES_PER_CALL`] native pages and aggregate their shelves. The
    /// aggregate's `continuation` is the token after the last fetched page,
    /// so a caller may resume with [`Self::page`].
    pub async fn feed(&self, kind: BrowseKind) -> Result<ShelfFeed, AppError> {
        fetch_feed(&*self.fetcher, kind, &self.region, &self.language).await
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

async fn fetch_feed(
    fetcher: &dyn BrowseFetcher,
    kind: BrowseKind,
    region: &str,
    language: &str,
) -> Result<ShelfFeed, AppError> {
    let mut shelves = Vec::new();
    let mut unknown_shelves = 0usize;
    let mut next: Option<String> = None;

    for _ in 0..MAX_PAGES_PER_CALL {
        let page = fetcher
            .fetch_page(&BrowseRequest {
                kind,
                region: region.to_owned(),
                language: language.to_owned(),
                continuation: next,
            })
            .await?;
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

trait BrowseFetcher: Send + Sync {
    fn fetch_page<'a>(
        &'a self,
        request: &BrowseRequest,
    ) -> BoxFuture<'a, Result<ShelfFeed, AppError>>;
}

struct SessionFetcher {
    session: Arc<Innertube>,
    writer: Option<Arc<LogWriter>>,
}

impl SessionFetcher {
    fn log_warn(&self, message: String) {
        match &self.writer {
            Some(writer) => writer.write(LogLevel::Warn, BROWSE_CATEGORY, &message),
            None => tracing::warn!("{message}"),
        }
    }
}

impl BrowseFetcher for SessionFetcher {
    fn fetch_page<'a>(
        &'a self,
        request: &BrowseRequest,
    ) -> BoxFuture<'a, Result<ShelfFeed, AppError>> {
        let request = request.clone();
        Box::pin(async move {
            let kind = request.kind;
            let payload = match request.continuation.as_deref() {
                Some(token) => json!({ "continuation": token }),
                None => json!({ "browseId": kind.browse_id() }),
            };

            // The vendored session selects the WEB_REMIX client identity for
            // the `YTMUSIC` selector: it clones the context per request and
            // rewrites client_name to WEB_REMIX, so the shared session is
            // never mutated. (The literal string "WEB_REMIX" is rejected by
            // the vendor's client whitelist.) Region/language ride in the
            // session this fetcher was built for; see `SessionFactory`.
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

            if let Some(response_region) = response_region(&raw) {
                if !request.region.is_empty()
                    && request.region != UNKNOWN_REGION
                    && !response_region.eq_ignore_ascii_case(&request.region)
                {
                    self.log_warn(format!(
                        "response region differs: kind={} requested={} response={}",
                        kind.as_str(),
                        request.region,
                        response_region
                    ));
                }
            }

            let page = parse_feed(kind, &raw);
            if page.feed.unknown_shelves > 0 {
                self.log_warn(format!(
                    "unknown shelves skipped: kind={} count={} renderers={}",
                    kind.as_str(),
                    page.feed.unknown_shelves,
                    page.unknown_renderers.join(",")
                ));
            }

            Ok(page.feed)
        })
    }
}

/// Extract a region echo (`gl` / `countryCode`) from a browse response, if
/// the service sent one. Live home/charts responses carry none; when a
/// response does echo a region that differs from the request, the caller
/// logs it (DECISION #21, B3.3).
fn response_region(raw: &Value) -> Option<String> {
    fn walk(value: &Value) -> Option<String> {
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    if key == "gl" || key == "countryCode" {
                        if let Some(code) = child.as_str() {
                            if code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()) {
                                return Some(code.to_owned());
                            }
                        }
                    }
                    if let Some(found) = walk(child) {
                        return Some(found);
                    }
                }
                None
            }
            Value::Array(items) => items.iter().find_map(walk),
            _ => None,
        }
    }
    walk(raw)
}

trait BrowseFetcherFactory: Send + Sync {
    fn fetcher<'a>(
        &'a self,
        region: &str,
        language: &str,
    ) -> BoxFuture<'a, Result<Arc<dyn BrowseFetcher>, AppError>>;
}

/// Builds (and caches) one guest session per `(region, language)` so the
/// per-request `gl`/`hl` ride in that session's context. The shared app
/// session is reused untouched when it already matches; it is never
/// mutated.
struct SessionFactory {
    shared: Option<Arc<Innertube>>,
    writer: Option<Arc<LogWriter>>,
    sessions: Mutex<HashMap<(String, String), Arc<Innertube>>>,
}

impl SessionFactory {
    fn new(shared: Option<Arc<Innertube>>, writer: Option<Arc<LogWriter>>) -> Self {
        Self {
            shared,
            writer,
            sessions: Mutex::new(HashMap::new()),
        }
    }
}

impl BrowseFetcherFactory for SessionFactory {
    fn fetcher<'a>(
        &'a self,
        region: &str,
        language: &str,
    ) -> BoxFuture<'a, Result<Arc<dyn BrowseFetcher>, AppError>> {
        let region = region.to_owned();
        let language = language.to_owned();
        Box::pin(async move {
            // Unknown region: send no override. Reuse the shared session
            // untouched (its own gl/hl are the service default for this
            // device); with no shared session, build one with no location.
            if region == UNKNOWN_REGION {
                if let Some(shared) = &self.shared {
                    return Ok(Arc::new(SessionFetcher {
                        session: Arc::clone(shared),
                        writer: self.writer.clone(),
                    }) as Arc<dyn BrowseFetcher>);
                }
            } else if let Some(shared) = &self.shared {
                let client = &shared.session.context.client;
                if client.gl.eq_ignore_ascii_case(&region)
                    && client.hl.eq_ignore_ascii_case(&language)
                {
                    return Ok(Arc::new(SessionFetcher {
                        session: Arc::clone(shared),
                        writer: self.writer.clone(),
                    }) as Arc<dyn BrowseFetcher>);
                }
            }

            let key = (region.to_uppercase(), language.to_lowercase());
            let cached = self
                .sessions
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(&key)
                .cloned();
            if let Some(session) = cached {
                return Ok(Arc::new(SessionFetcher {
                    session,
                    writer: self.writer.clone(),
                }) as Arc<dyn BrowseFetcher>);
            }

            let session = Innertube::with_options(SessionOptions {
                lang: Some(language.clone()),
                location: (region != UNKNOWN_REGION).then(|| region.clone()),
                ..SessionOptions::default()
            })
            .await
            .map(Arc::new)
            .map_err(|error| classify_search(&region, error))?;

            self.sessions
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(key, Arc::clone(&session));

            Ok(Arc::new(SessionFetcher {
                session,
                writer: self.writer.clone(),
            }) as Arc<dyn BrowseFetcher>)
        })
    }
}

/// The system locale as far as this process can see it (DECISION #21, B3.3:
/// used for one request only when no region/language is stored). There is
/// no OS locale API in the dependency set and no new dependency is allowed,
/// so the production source is the standard locale environment
/// (`LC_ALL` / `LANG` / `LANGUAGE`); tests inject their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemLocale {
    pub language: String,
    pub region: String,
}

pub fn system_locale_from_env() -> SystemLocale {
    for var in ["LC_ALL", "LANG", "LANGUAGE"] {
        if let Ok(value) = std::env::var(var) {
            if let Some(locale) = parse_locale_tag(&value) {
                return locale;
            }
        }
    }
    SystemLocale {
        language: "en".to_owned(),
        // Unknown, not "US": with no locale environment the region stays
        // empty here and resolution maps it to `UNKNOWN_REGION` (no region
        // override is sent). Defaulting to US would send gl=US for users
        // whose actual region is unknown (#21 review follow-up).
        region: String::new(),
    }
}

/// `"en_US.UTF-8"` / `"fr-FR"` → language + region. Returns `None` for
/// tags with no plausible language subtag (e.g. `C`, `POSIX`).
pub fn parse_locale_tag(tag: &str) -> Option<SystemLocale> {
    let tag = tag.trim().split('.').next()?;
    let mut parts = tag.split(['-', '_']);
    let language = parts.next()?.trim();
    if language.len() < 2 || !language.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let region = parts
        .find(|part| part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic()))
        .map(|part| part.to_uppercase())
        .unwrap_or_default();
    Some(SystemLocale {
        language: language.to_lowercase(),
        region,
    })
}

pub const HOME_FRESH_SECS: i64 = 15 * 60;
pub const HOME_USABLE_SECS: i64 = 7 * 24 * 60 * 60;
pub const CHARTS_FRESH_SECS: i64 = 60 * 60;
pub const CHARTS_USABLE_SECS: i64 = 7 * 24 * 60 * 60;
pub const MOODS_FRESH_SECS: i64 = 24 * 60 * 60;
pub const MOODS_USABLE_SECS: i64 = 30 * 24 * 60 * 60;

/// `(fresh window, usable window)` in seconds for a feed kind.
pub const fn freshness(kind: BrowseKind) -> (i64, i64) {
    match kind {
        BrowseKind::Home => (HOME_FRESH_SECS, HOME_USABLE_SECS),
        BrowseKind::Charts => (CHARTS_FRESH_SECS, CHARTS_USABLE_SECS),
        BrowseKind::MoodsGenres => (MOODS_FRESH_SECS, MOODS_USABLE_SECS),
    }
}

/// Absolute `(fresh_until, stale_until)` unix times for a fetch at
/// `fetched_at`.
pub fn cache_expiry(kind: BrowseKind, fetched_at: i64) -> (i64, i64) {
    let (fresh, usable) = freshness(kind);
    (fetched_at + fresh, fetched_at + usable)
}

/// The answer `BrowseService::feed` returns: the feed plus where it came
/// from. `stale` means a usable-but-past-fresh cache entry (a background
/// refresh is running); `offline` means the network failed and nothing
/// usable was cached, so the feed is an empty model — never an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseResult {
    pub feed: ShelfFeed,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub offline: bool,
    #[serde(default)]
    pub from_cache: bool,
}

/// Cached discovery feeds with stale-while-revalidate (DECISION #21, B3.3).
///
/// A cached entry inside its usable window is returned immediately —
/// flagged `stale` once past its fresh window — and refreshed in the
/// background; a failed or empty refresh leaves the cached entry untouched.
/// A cache miss fetches (up to the 5-page cap) and writes the cache in the
/// background, so the write never blocks the returned answer. With no
/// usable cache and no network the result is an empty feed flagged
/// `offline`, never an error.
pub struct BrowseService {
    db: Database,
    writer: Option<Arc<LogWriter>>,
    factory: Arc<dyn BrowseFetcherFactory>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    system_locale: Arc<dyn Fn() -> SystemLocale + Send + Sync>,
    pending: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

impl BrowseService {
    /// Service over the shared guest `session` plus the library database.
    pub fn new(
        db: Database,
        session: Arc<Innertube>,
        writer: Option<Arc<LogWriter>>,
    ) -> Self {
        Self {
            db,
            writer: writer.clone(),
            factory: Arc::new(SessionFactory::new(Some(session), writer)),
            clock: Arc::new(now_unix),
            system_locale: Arc::new(system_locale_from_env),
            pending: Arc::new(Mutex::new(Vec::new())),
        }
    }

    #[cfg(test)]
    fn with_factory(
        db: Database,
        writer: Option<Arc<LogWriter>>,
        factory: Arc<dyn BrowseFetcherFactory>,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
        system_locale: Arc<dyn Fn() -> SystemLocale + Send + Sync>,
    ) -> Self {
        Self {
            db,
            writer,
            factory,
            clock,
            system_locale,
            pending: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Prepend the local "Listen again" shelf (B3.3 completion) built
    /// from play history: newest play per track, at most 20. Injected
    /// at read time (never stored in `browse_cache`) so it tracks
    /// history immediately; absent when nothing was ever played.
    async fn with_listen_again(&self, kind: BrowseKind, mut result: BrowseResult) -> BrowseResult {
        if kind != BrowseKind::Home {
            return result;
        }
        let Ok(recent) = crate::library::store::list_recent(&self.db, 50).await else {
            return result;
        };
        let mut seen = std::collections::HashSet::new();
        let mut items: Vec<ShelfItem> = Vec::new();
        for play in recent {
            if !seen.insert(play.track.id.clone()) {
                continue;
            }
            items.push(ShelfItem {
                id: play.track.id.clone(),
                kind: ShelfItemKind::Track,
                title: play.track.title.clone(),
                subtitle: Some(play.track.artist.clone()),
                thumbnail: play.track.artwork_250.clone(),
                duration_ms: Some(play.track.duration_ms.max(0) as u64),
            });
            if items.len() >= 20 {
                break;
            }
        }
        if items.is_empty() {
            return result;
        }
        result.feed.shelves.insert(
            0,
            Shelf {
                id: "listen_again".to_owned(),
                title: "Listen again".to_owned(),
                kind: ShelfKind::Tracks,
                items,
            },
        );
        result
    }

    /// The feed for `kind`, from cache or network per the freshness rules
    /// above. Stored region/language win; otherwise the system locale is
    /// used for this request only and nothing is written back to settings.
    pub async fn feed(&self, kind: BrowseKind) -> Result<BrowseResult, AppError> {
        let (region, language) = self.resolve_locale().await;
        if region == UNKNOWN_REGION {
            self.log_warn(format!(
                "region unknown (service default): kind={} language={}",
                kind.as_str(),
                language
            ));
        }
        let now = (self.clock)();

        if let Some((cached, row)) = self.read_cache(kind, &region, &language).await {
            if now < row.stale_until {
                let stale = now >= row.fresh_until;
                if stale {
                    self.spawn_refresh(kind, region.clone(), language.clone());
                }
                return Ok(self.with_listen_again(kind, BrowseResult {
                    feed: cached,
                    stale,
                    offline: false,
                    from_cache: true,
                }).await);
            }
        }

        match self.fetch_network(kind, &region, &language).await {
            Ok(feed) if !feed.shelves.is_empty() => {
                self.spawn_cache_write(
                    kind,
                    region,
                    language,
                    feed.clone(),
                    now,
                );
                Ok(self.with_listen_again(kind, BrowseResult {
                    feed,
                    stale: false,
                    offline: false,
                    from_cache: false,
                }).await)
            }
            Ok(feed) => Ok(self.with_listen_again(kind, BrowseResult {
                feed,
                stale: false,
                offline: false,
                from_cache: false,
            }).await),
            Err(error) => {
                if let Some(writer) = &self.writer {
                    writer.write(
                        LogLevel::Warn,
                        BROWSE_CATEGORY,
                        &format!(
                            "network browse failed: kind={} region={} language={} error={error}",
                            kind.as_str(),
                            region,
                            language
                        ),
                    );
                }
                Ok(self.with_listen_again(kind, BrowseResult {
                    feed: ShelfFeed {
                        kind,
                        shelves: Vec::new(),
                        continuation: None,
                        unknown_shelves: 0,
                    },
                    stale: false,
                    offline: true,
                    from_cache: false,
                }).await)
            }
        }
    }

    /// Await background refreshes/writes spawned by [`Self::feed`]. For
    /// tests and orderly shutdown; production callers may ignore it.
    pub async fn await_background(&self) {
        let handles: Vec<_> = {
            let mut pending = self
                .pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *pending)
        };
        for handle in handles {
            let _ = handle.await;
        }
    }

    fn log_warn(&self, message: String) {
        match &self.writer {
            Some(writer) => writer.write(LogLevel::Warn, BROWSE_CATEGORY, &message),
            None => tracing::warn!("{message}"),
        }
    }

    async fn resolve_locale(&self) -> (String, String) {
        let stored_region = get_setting(&self.db, "region")
            .await
            .ok()
            .flatten()
            .map(|value| value.trim().to_uppercase())
            .filter(|value| !value.is_empty());
        let stored_language = get_setting(&self.db, "language")
            .await
            .ok()
            .flatten()
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty());

        let locale = (self.system_locale)();
        let region = stored_region
            .or_else(|| {
                let region = locale.region.trim().to_uppercase();
                (!region.is_empty()).then_some(region)
            })
            .unwrap_or_else(|| UNKNOWN_REGION.to_owned());
        let language = stored_language
            .or_else(|| {
                let language = locale.language.trim().to_lowercase();
                (!language.is_empty()).then_some(language)
            })
            .unwrap_or_else(|| "en".to_owned());

        (region, language)
    }

    async fn read_cache(
        &self,
        kind: BrowseKind,
        region: &str,
        language: &str,
    ) -> Option<(ShelfFeed, crate::db::BrowseCacheRow)> {
        let row = browse_cache_get(&self.db, kind.as_str(), region, language)
            .await
            .ok()??;
        match serde_json::from_str::<ShelfFeed>(&row.feed_json) {
            Ok(feed) => Some((feed, row)),
            Err(error) => {
                if let Some(writer) = &self.writer {
                    writer.write(
                        LogLevel::Warn,
                        BROWSE_CATEGORY,
                        &format!(
                            "cached browse feed unreadable: kind={} region={} language={} error={error}",
                            kind.as_str(),
                            region,
                            language
                        ),
                    );
                }
                None
            }
        }
    }

    async fn fetch_network(
        &self,
        kind: BrowseKind,
        region: &str,
        language: &str,
    ) -> Result<ShelfFeed, AppError> {
        let fetcher = self.factory.fetcher(region, language).await?;
        fetch_feed(&*fetcher, kind, region, language).await
    }

    fn spawn_background<F>(&self, future: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        pending.retain(|handle| !handle.is_finished());
        pending.push(tokio::spawn(future));
    }

    fn spawn_cache_write(
        &self,
        kind: BrowseKind,
        region: String,
        language: String,
        feed: ShelfFeed,
        fetched_at: i64,
    ) {
        let db = self.db.clone();
        self.spawn_background(async move {
            let Ok(feed_json) = serde_json::to_string(&feed) else {
                return;
            };
            let (fresh_until, stale_until) = cache_expiry(kind, fetched_at);
            let _ = browse_cache_put(
                &db,
                kind.as_str(),
                &region,
                &language,
                &crate::db::BrowseCacheRow {
                    feed_json,
                    fetched_at,
                    fresh_until,
                    stale_until,
                },
            )
            .await;
        });
    }

    fn spawn_refresh(&self, kind: BrowseKind, region: String, language: String) {
        let factory = Arc::clone(&self.factory);
        let db = self.db.clone();
        let clock = Arc::clone(&self.clock);
        self.spawn_background(async move {
            let Ok(fetcher) = factory.fetcher(&region, &language).await else {
                return;
            };
            let Ok(feed) = fetch_feed(&*fetcher, kind, &region, &language).await else {
                return;
            };
            if feed.shelves.is_empty() {
                return;
            }
            let Ok(feed_json) = serde_json::to_string(&feed) else {
                return;
            };
            let fetched_at = clock();
            let (fresh_until, stale_until) = cache_expiry(kind, fetched_at);
            let _ = browse_cache_put(
                &db,
                kind.as_str(),
                &region,
                &language,
                &crate::db::BrowseCacheRow {
                    feed_json,
                    fetched_at,
                    fresh_until,
                    stale_until,
                },
            )
            .await;
        });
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
        fn fetch_page<'a>(
            &'a self,
            request: &BrowseRequest,
        ) -> BoxFuture<'a, Result<ShelfFeed, AppError>> {
            let kind = request.kind;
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
            region: "US".to_owned(),
            language: "en".to_owned(),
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
            region: "US".to_owned(),
            language: "en".to_owned(),
        };

        let feed = browse.feed(BrowseKind::Home).await.expect("feed");

        assert_eq!(fetcher.calls.load(Ordering::SeqCst), 2);
        assert_eq!(feed.shelves.len(), 2);
        assert_eq!(feed.continuation, None);
    }

    #[test]
    fn freshness_windows_match_the_decision() {
        assert_eq!(cache_expiry(BrowseKind::Home, 1_000), (1_900, 605_800));
        assert_eq!(cache_expiry(BrowseKind::Charts, 1_000), (4_600, 605_800));
        assert_eq!(
            cache_expiry(BrowseKind::MoodsGenres, 1_000),
            (87_400, 2_593_000)
        );
    }

    #[test]
    fn locale_tags_parse_language_and_region() {
        assert_eq!(
            parse_locale_tag("en_US.UTF-8"),
            Some(SystemLocale {
                language: "en".to_owned(),
                region: "US".to_owned(),
            })
        );
        assert_eq!(
            parse_locale_tag("fr-FR"),
            Some(SystemLocale {
                language: "fr".to_owned(),
                region: "FR".to_owned(),
            })
        );
        assert_eq!(parse_locale_tag("C"), None);
        assert_eq!(parse_locale_tag(""), None);
    }

    #[test]
    fn response_region_reads_gl_echoes() {
        assert_eq!(
            response_region(&json!({ "responseContext": { "gl": "IN" } })).as_deref(),
            Some("IN")
        );
        assert_eq!(response_region(&json!({ "contents": {} })), None);
    }

    /// Scripted fetcher for the service tests: records every request, can
    /// fail, return one canned feed, and optionally wait on a gate so the
    /// stale-while-revalidate ordering is observable.
    struct StubFetcher {
        requests: Arc<Mutex<Vec<BrowseRequest>>>,
        entered: Arc<AtomicUsize>,
        gate: Option<Arc<tokio::sync::Notify>>,
        feed: Option<ShelfFeed>,
    }

    impl StubFetcher {
        fn new(feed: ShelfFeed) -> Arc<Self> {
            Arc::new(Self {
                requests: Arc::new(Mutex::new(Vec::new())),
                entered: Arc::new(AtomicUsize::new(0)),
                gate: None,
                feed: Some(feed),
            })
        }

        fn failing() -> Arc<Self> {
            Arc::new(Self {
                requests: Arc::new(Mutex::new(Vec::new())),
                entered: Arc::new(AtomicUsize::new(0)),
                gate: None,
                feed: None,
            })
        }

        fn gated(feed: ShelfFeed) -> (Arc<Self>, Arc<tokio::sync::Notify>) {
            let gate = Arc::new(tokio::sync::Notify::new());
            (
                Arc::new(Self {
                    requests: Arc::new(Mutex::new(Vec::new())),
                    entered: Arc::new(AtomicUsize::new(0)),
                    gate: Some(Arc::clone(&gate)),
                    feed: Some(feed),
                }),
                gate,
            )
        }

        fn requests(&self) -> Vec<BrowseRequest> {
            self.requests
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }
    }

    impl BrowseFetcher for StubFetcher {
        fn fetch_page<'a>(
            &'a self,
            request: &BrowseRequest,
        ) -> BoxFuture<'a, Result<ShelfFeed, AppError>> {
            self.requests
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(request.clone());
            self.entered.fetch_add(1, Ordering::SeqCst);
            let gate = self.gate.clone();
            let feed = self.feed.clone();
            Box::pin(async move {
                if let Some(gate) = gate {
                    gate.notified().await;
                }
                match feed {
                    Some(feed) => Ok(feed),
                    None => Err(AppError::transient(
                        crate::error::ErrorSource::Streaming,
                        "network offline",
                    )),
                }
            })
        }
    }

    struct StubFactory {
        fetcher: Arc<StubFetcher>,
    }

    impl BrowseFetcherFactory for StubFactory {
        fn fetcher<'a>(
            &'a self,
            _region: &str,
            _language: &str,
        ) -> BoxFuture<'a, Result<Arc<dyn BrowseFetcher>, AppError>> {
            let fetcher = Arc::clone(&self.fetcher);
            Box::pin(async move { Ok(fetcher as Arc<dyn BrowseFetcher>) })
        }
    }

    fn shelf_feed(kind: BrowseKind, shelf_id: &str) -> ShelfFeed {
        ShelfFeed {
            kind,
            shelves: vec![Shelf {
                id: shelf_id.to_owned(),
                title: shelf_id.to_owned(),
                kind: ShelfKind::Mixed,
                items: Vec::new(),
            }],
            continuation: None,
            unknown_shelves: 0,
        }
    }

    fn service(
        db: Database,
        fetcher: Arc<StubFetcher>,
        now: i64,
        locale: SystemLocale,
    ) -> BrowseService {
        BrowseService::with_factory(
            db,
            None,
            Arc::new(StubFactory { fetcher }),
            Arc::new(move || now),
            Arc::new(move || locale.clone()),
        )
    }

    fn locale(region: &str, language: &str) -> SystemLocale {
        SystemLocale {
            language: language.to_owned(),
            region: region.to_owned(),
        }
    }

    async fn seed(
        db: &Database,
        kind: BrowseKind,
        region: &str,
        language: &str,
        feed: &ShelfFeed,
        fetched_at: i64,
    ) {
        let (fresh_until, stale_until) = cache_expiry(kind, fetched_at);
        browse_cache_put(
            db,
            kind.as_str(),
            region,
            language,
            &crate::db::BrowseCacheRow {
                feed_json: serde_json::to_string(feed).expect("feed json"),
                fetched_at,
                fresh_until,
                stale_until,
            },
        )
        .await
        .expect("seed cache");
    }

    #[tokio::test]
    async fn fresh_cache_is_served_without_network() {
        let db = crate::test_support::temp_database().await;
        seed(
            &db,
            BrowseKind::Home,
            "IN",
            "en",
            &shelf_feed(BrowseKind::Home, "cached"),
            1_000,
        )
        .await;

        let fetcher = StubFetcher::failing();
        // Home fresh window is 900 s, so 1_500 is still fresh at fetched=1_000.
        let service = service(db.clone(), fetcher.clone(), 1_500, locale("IN", "en"));
        let result = service.feed(BrowseKind::Home).await.expect("feed");

        assert!(result.from_cache && !result.stale && !result.offline);
        assert_eq!(result.feed.shelves[0].id, "cached");
        assert!(fetcher.requests().is_empty(), "fresh cache must not fetch");
    }

    #[tokio::test]
    async fn listen_again_shelf_comes_from_play_history_and_dedupes() {
        let db = crate::test_support::temp_database().await;
        seed(
            &db,
            BrowseKind::Home,
            "IN",
            "en",
            &shelf_feed(BrowseKind::Home, "cached"),
            1_000,
        )
        .await;
        for id in ["yt:a", "yt:b"] {
            crate::library::store::upsert_track(
                &db,
                &crate::library::model::LibraryTrack::new(id, format!("Title {id}"), "Artist", 100_000, "ytm"),
                1_000,
            )
            .await
            .expect("track");
        }
        // a played twice (newest first), b once: dedupe keeps one a.
        crate::library::store::record_play(&db, "yt:b", 1_100, 100_000, Some(100_000), false)
            .await
            .expect("play b");
        crate::library::store::record_play(&db, "yt:a", 1_200, 100_000, Some(100_000), false)
            .await
            .expect("play a");
        crate::library::store::record_play(&db, "yt:a", 1_300, 100_000, Some(100_000), false)
            .await
            .expect("play a again");

        let fetcher = StubFetcher::failing();
        let service = service(db.clone(), fetcher.clone(), 1_500, locale("IN", "en"));
        let result = service.feed(BrowseKind::Home).await.expect("feed");
        assert_eq!(result.feed.shelves[0].id, "listen_again");
        let ids: Vec<&str> = result.feed.shelves[0]
            .items
            .iter()
            .map(|item| item.id.as_str())
            .collect();
        assert_eq!(ids, vec!["yt:a", "yt:b"]);
        assert_eq!(result.feed.shelves[1].id, "cached");

        // Charts never gain the shelf.
        let charts = service.feed(BrowseKind::Charts).await.expect("charts");
        assert!(charts.feed.shelves.iter().all(|shelf| shelf.id != "listen_again"));
    }

    #[tokio::test]
    async fn stale_cache_returns_before_refresh_and_refresh_rewrites() {
        let db = crate::test_support::temp_database().await;
        seed(
            &db,
            BrowseKind::Home,
            "IN",
            "en",
            &shelf_feed(BrowseKind::Home, "old"),
            1_000,
        )
        .await;

        let (fetcher, gate) = StubFetcher::gated(shelf_feed(BrowseKind::Home, "refreshed"));
        // fetched=1_000, fresh_until=1_900: at 2_000 the entry is stale but usable.
        let service = service(db.clone(), fetcher.clone(), 2_000, locale("IN", "en"));
        let result = service.feed(BrowseKind::Home).await.expect("feed");

        assert!(result.from_cache && result.stale && !result.offline);
        assert_eq!(result.feed.shelves[0].id, "old");

        // The background refresh has entered the fetcher but is still gated:
        // the answer above demonstrably did not wait for it.
        for _ in 0..100 {
            if fetcher.entered.load(Ordering::SeqCst) > 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(fetcher.entered.load(Ordering::SeqCst), 1);

        gate.notify_one();
        service.await_background().await;

        let row = browse_cache_get(&db, "home", "IN", "en")
            .await
            .expect("read cache")
            .expect("row");
        let refreshed: ShelfFeed =
            serde_json::from_str(&row.feed_json).expect("cached feed parses");
        assert_eq!(refreshed.shelves[0].id, "refreshed");
        assert_eq!(row.fetched_at, 2_000);
    }

    #[tokio::test]
    async fn failed_and_empty_refreshes_keep_the_cached_feed() {
        for fetcher in [
            StubFetcher::failing(),
            StubFetcher::new(ShelfFeed {
                kind: BrowseKind::Home,
                shelves: Vec::new(),
                continuation: None,
                unknown_shelves: 0,
            }),
        ] {
            let db = crate::test_support::temp_database().await;
            seed(
                &db,
                BrowseKind::Home,
                "IN",
                "en",
                &shelf_feed(BrowseKind::Home, "old"),
                1_000,
            )
            .await;

            let service = service(db.clone(), fetcher, 2_000, locale("IN", "en"));
            let result = service.feed(BrowseKind::Home).await.expect("feed");
            assert!(result.stale && result.from_cache);
            service.await_background().await;

            let row = browse_cache_get(&db, "home", "IN", "en")
                .await
                .expect("read cache")
                .expect("row kept");
            let kept: ShelfFeed =
                serde_json::from_str(&row.feed_json).expect("cached feed parses");
            assert_eq!(kept.shelves[0].id, "old", "refresh must not overwrite");
            assert_eq!(row.fetched_at, 1_000);
        }
    }

    #[tokio::test]
    async fn cache_miss_fetches_and_writes_in_background() {
        let db = crate::test_support::temp_database().await;
        let fetcher = StubFetcher::new(shelf_feed(BrowseKind::Charts, "fresh-chart"));
        let service = service(db.clone(), fetcher.clone(), 5_000, locale("IN", "en"));

        let result = service.feed(BrowseKind::Charts).await.expect("feed");
        assert!(!result.from_cache && !result.stale && !result.offline);
        assert_eq!(result.feed.shelves[0].id, "fresh-chart");

        service.await_background().await;
        let row = browse_cache_get(&db, "charts", "IN", "en")
            .await
            .expect("read cache")
            .expect("background write landed");
        assert_eq!(row.fetched_at, 5_000);
        assert_eq!(row.fresh_until, 5_000 + CHARTS_FRESH_SECS);
        assert_eq!(row.stale_until, 5_000 + CHARTS_USABLE_SECS);

        // The request carried the injected locale and wrote nothing back.
        let requests = fetcher.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].region, "IN");
        assert_eq!(requests[0].language, "en");
        assert_eq!(
            get_setting(&db, "region").await.expect("settings"),
            None,
            "derived region must never be persisted"
        );
    }

    #[tokio::test]
    async fn no_cache_and_no_network_is_empty_offline_not_an_error() {
        let db = crate::test_support::temp_database().await;
        let service = service(db, StubFetcher::failing(), 5_000, locale("IN", "en"));

        let result = service.feed(BrowseKind::Home).await.expect("feed");

        assert!(result.offline && !result.from_cache && !result.stale);
        assert!(result.feed.shelves.is_empty());
        assert_eq!(result.feed.kind, BrowseKind::Home);
    }

    #[tokio::test]
    async fn expired_cache_and_network_failure_is_empty_offline() {
        let db = crate::test_support::temp_database().await;
        seed(
            &db,
            BrowseKind::Home,
            "IN",
            "en",
            &shelf_feed(BrowseKind::Home, "expired"),
            1_000,
        )
        .await;

        // stale_until = 1_000 + 604_800; well past it the entry is unusable.
        let service = service(
            db,
            StubFetcher::failing(),
            1_000 + HOME_USABLE_SECS + 10,
            locale("IN", "en"),
        );
        let result = service.feed(BrowseKind::Home).await.expect("feed");

        assert!(result.offline && result.feed.shelves.is_empty());
    }

    #[tokio::test]
    async fn unknown_region_sends_no_override_and_keys_cache_as_unknown() {
        let db = crate::test_support::temp_database().await;
        let fetcher = StubFetcher::new(shelf_feed(BrowseKind::Home, "network"));
        // No stored setting and a locale with no region: never "US".
        let service = service(
            db.clone(),
            fetcher.clone(),
            5_000,
            locale("", "en"),
        );

        let result = service.feed(BrowseKind::Home).await.expect("feed");
        assert_eq!(result.feed.shelves[0].id, "network");

        let requests = fetcher.requests();
        assert_eq!(requests[0].region, UNKNOWN_REGION);
        assert_ne!(requests[0].region, "US");

        service.await_background().await;
        assert!(
            browse_cache_get(&db, "home", UNKNOWN_REGION, "en")
                .await
                .expect("read cache")
                .is_some(),
            "the unknown-region feed caches under the '-' key"
        );
        assert_eq!(
            get_setting(&db, "region").await.expect("settings"),
            None,
            "unknown region must never be persisted either"
        );
    }

    #[tokio::test]
    async fn stored_region_wins_and_settings_are_never_rewritten() {
        let db = crate::test_support::temp_database().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('region', 'de')")
            .execute(db.writer())
            .await
            .expect("seed setting");

        let fetcher = StubFetcher::new(shelf_feed(BrowseKind::Home, "network"));
        let service = service(
            db.clone(),
            fetcher.clone(),
            5_000,
            locale("IN", "en"),
        );
        let result = service.feed(BrowseKind::Home).await.expect("feed");
        assert_eq!(result.feed.shelves[0].id, "network");

        let requests = fetcher.requests();
        assert_eq!(requests[0].region, "DE", "stored region, upper-cased");
        assert_eq!(requests[0].language, "en", "locale language still applies");

        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settings")
            .fetch_one(db.reader())
            .await
            .expect("count settings");
        assert_eq!(count, 1, "resolution must not add settings rows");
        assert_eq!(
            get_setting(&db, "region").await.expect("stored region"),
            Some("de".to_owned())
        );
        assert_eq!(get_setting(&db, "gl").await.expect("gl"), None);
    }
}
