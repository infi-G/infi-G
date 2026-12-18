//! Multi-source stream resolution.
//!
//! Spec: `1 Streaming Playback` → "The resolve pipeline" and "Retry logic".
//!
//! ```text
//! cache hit (not expired) ──────────────────────────────▶ return (0 ms)
//! WEB_REMIX ── ok ▶ cache (4 h TTL) ───────────────────▶ return
//!           └ no AAC (recorded, Opus deferred) ▶ next source
//!           └ transient (recorded, then) ▶ next source
//!           └ permanent (403 / geo-block / removed) ──▶ return error
//! ANDROID_VR ─ same rules
//! yt-dlp ───── every source failed ─┬─ nothing had AAC ▶ second pass over the
//!                                   │  deferred clients, asking for Opus; the
//!                                   │  first Opus URL wins
//!                                   ├─ every failure was "no AAC"/"no Opus" ▶ permanent
//!                                   └─ otherwise ─────────────────▶ transient
//! ```
//!
//! AAC from any client beats Opus from any client (DECISION #16): the first
//! pass asks every client for AAC and returns the first AAC stream; only when
//! no client has AAC does a second pass ask the deferred clients for Opus, in
//! client order. A stream never carries a format tag: the decoder probes the
//! container itself.
//!
//! Only transient failures move to the next source. A permanent one stops the
//! chain: retrying a geo-block wastes the user's time and earns a ban.
//!
//! The terminal error is classified from **all** recorded failures, not the last
//! one (DECISION #7). Every client lacking AAC is permanent, because the track
//! exists and nothing would change on a retry. Anything else — a timeout, a 503,
//! a reset — is transient, because an outage must read as "Retrying" and not as
//! "this track is unavailable". `resolve` never retries by itself: one call asks
//! each source at most once, so a caller's backoff owns the repetition.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

#[cfg(feature = "test-knob")]
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{AppError, ErrorSource};
use crate::streaming::cache::{CachedStream, StreamCache, CACHE_TTL_SECS};

/// Boxed future, so `StreamSource` stays object safe without `async-trait`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Which "device" produced a URL. Stored verbatim in `stream_cache`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Client {
    /// Web music client. Best audio quality, most likely to be blocked.
    WebRemix,
    /// Android VR client. Bypasses SABR, lower quality.
    AndroidVr,
    /// `yt-dlp` sidecar, the safety net.
    YtDlp,
    /// SoundCloud source (additive, default-off; see `streaming::soundcloud`).
    SoundCloud,
    /// Direct InnerTube client chain in Riff 0.8.2 order (see `streaming::direct`).
    Ios,
    /// JioSaavn source (additive, env-gated; see `streaming::saavn`).
    Saavn,
}

impl Client {
    /// Fallback order from the spec. The additive sources are NOT in
    /// the default chain; they append only behind env gates in
    /// `default_sources_with_ytdlp`.
    pub const CHAIN: [Client; 3] = [Client::WebRemix, Client::AndroidVr, Client::YtDlp];

    pub const fn as_str(self) -> &'static str {
        match self {
            Client::WebRemix => "web_remix",
            Client::AndroidVr => "android_vr",
            Client::YtDlp => "ytdlp",
            Client::SoundCloud => "soundcloud",
            Client::Ios => "ios",
            Client::Saavn => "saavn",
        }
    }

    /// Parse the `client_used` column. Unknown values are `None`.
    pub fn from_stored(value: &str) -> Option<Self> {
        match value {
            "web_remix" => Some(Client::WebRemix),
            "android_vr" => Some(Client::AndroidVr),
            "ytdlp" => Some(Client::YtDlp),
            "soundcloud" => Some(Client::SoundCloud),
            "ios" => Some(Client::Ios),
            "saavn" => Some(Client::Saavn),
            _ => None,
        }
    }
}

impl fmt::Display for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A playable URL and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamUrl {
    pub url: String,
    pub client: Client,
    pub resolved_at: i64,
    pub expires_at: i64,
}

impl From<CachedStream> for StreamUrl {
    fn from(cached: CachedStream) -> Self {
        Self {
            url: cached.url,
            client: cached.client,
            resolved_at: cached.resolved_at,
            expires_at: cached.expires_at,
        }
    }
}

/// One resolver: the innertube clients and the yt-dlp sidecar implement it.
///
/// `resolve` returns just the URL; classifying failures as transient or
/// permanent is the resolver's job (use [`geo_blocked`], [`unavailable`] and
/// [`AppError::transient`]).
pub trait StreamSource: Send + Sync {
    fn client(&self) -> Client;

    fn resolve<'a>(&'a self, track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>>;

    /// Second pass: the same track as Opus, asked only when no client has AAC
    /// (DECISION #16). A source that cannot serve Opus returns a
    /// [`no_opus_format`] error; the default keeps every existing source and
    /// test double honest without a signature change.
    fn resolve_opus<'a>(&'a self, track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>> {
        Box::pin(async move {
            Err(no_opus_format(
                track_id,
                "this source does not serve Opus separately",
            ))
        })
    }
}

/// The ordered fallback chain. Order is [`Client::CHAIN`].
pub struct ResolveChain {
    sources: Vec<Arc<dyn StreamSource>>,
}

impl ResolveChain {
    pub fn new(sources: Vec<Arc<dyn StreamSource>>) -> Self {
        Self { sources }
    }

    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn clients(&self) -> impl Iterator<Item = Client> + '_ {
        self.sources.iter().map(|source| source.client())
    }

    /// Cache a resolved URL and hand back the stored row.
    async fn store(
        &self,
        cache: &StreamCache,
        track_id: &str,
        client: Client,
        url: String,
        now_unix: i64,
    ) -> Result<StreamUrl, AppError> {
        let cached = cache.put(track_id, &url, client, now_unix).await?;
        Ok(cached.into())
    }

    /// Resolve with the wall clock.
    pub async fn resolve(
        &self,
        cache: &StreamCache,
        track_id: &str,
    ) -> Result<StreamUrl, AppError> {
        self.resolve_at(cache, track_id, now_unix()).await
    }

    /// Resolve against an explicit clock, so expiry is testable.
    pub async fn resolve_at(
        &self,
        cache: &StreamCache,
        track_id: &str,
        now_unix: i64,
    ) -> Result<StreamUrl, AppError> {
        if let Some(hit) = cache.get(track_id, now_unix).await? {
            return Ok(hit.into());
        }
        self.walk(Some(cache), track_id, now_unix).await
    }

    /// The same walk with no cache at all (DECISION #19's canary): the sources
    /// are called in chain order and classified exactly as playback classifies
    /// them, and nothing is read from or written to `stream_cache`.
    pub async fn classify_without_cache(
        &self,
        track_id: &str,
        now_unix: i64,
    ) -> Result<StreamUrl, AppError> {
        self.walk(None, track_id, now_unix).await
    }

    /// One walk of the chain. `cache` is `None` for the health canary, so no
    /// success is stored and no hit is read.
    async fn walk(
        &self,
        cache: Option<&StreamCache>,
        track_id: &str,
        now_unix: i64,
    ) -> Result<StreamUrl, AppError> {
        if self.sources.is_empty() {
            return Err(AppError::permanent(
                ErrorSource::Streaming,
                "no stream sources configured",
                None,
            ));
        }

        // Test-only: the DECISION #16 live proof needs a real Opus stream, but
        // real tracks without AAC are rare. With the `test-knob` feature this
        // branch asks only the Opus pass, so the same production client code is
        // exercised end to end. Without the feature `forced_opus()` is `false`
        // and the compiler removes the branch.
        if forced_opus() {
            let mut failures: Vec<(Client, AppError)> = Vec::new();
            for source in &self.sources {
                match source.resolve_opus(track_id).await {
                    Ok(url) => {
                        return self
                            .settle(cache, track_id, source.client(), url, now_unix)
                            .await;
                    }
                    Err(error) if error.is_transient() => {
                        failures.push((source.client(), error));
                    }
                    Err(error) => return Err(error),
                }
            }
            return Err(self.terminal_error(track_id, &failures));
        }

        // Every failure is kept with the client that produced it, so the
        // terminal error can be classified from the whole list rather than
        // from whichever source happened to run last (DECISION #7).
        let mut failures: Vec<(Client, AppError)> = Vec::new();
        // Clients that answered "no AAC": the only ones asked for Opus.
        let mut deferred: Vec<&Arc<dyn StreamSource>> = Vec::new();

        for source in &self.sources {
            match source.resolve(track_id).await {
                Ok(url) => {
                    return self
                        .settle(cache, track_id, source.client(), url, now_unix)
                        .await;
                }
                Err(error) if is_missing_format(&error) => {
                    deferred.push(source);
                    failures.push((source.client(), error));
                }
                Err(error) if error.is_transient() => {
                    failures.push((source.client(), error));
                }
                Err(error) => return Err(error),
            }
        }

        // Second pass (DECISION #16): no client had AAC, so ask the deferred
        // clients for Opus in client order. The first Opus URL wins; the chain
        // still returns one stream, never a list.
        for source in deferred {
            match source.resolve_opus(track_id).await {
                Ok(url) => {
                    return self
                        .settle(cache, track_id, source.client(), url, now_unix)
                        .await;
                }
                Err(error) if error.is_transient() => {
                    failures.push((source.client(), error));
                }
                Err(error) => return Err(error),
            }
        }

        Err(self.terminal_error(track_id, &failures))
    }

    /// Store a success when there is a cache; describe it when there is not.
    async fn settle(
        &self,
        cache: Option<&StreamCache>,
        track_id: &str,
        client: Client,
        url: String,
        now_unix: i64,
    ) -> Result<StreamUrl, AppError> {
        match cache {
            Some(cache) => self.store(cache, track_id, client, url, now_unix).await,
            None => Ok(StreamUrl {
                url,
                client,
                resolved_at: now_unix,
                expires_at: now_unix + CACHE_TTL_SECS,
            }),
        }
    }

    /// Classify the exhausted chain from **all** recorded failures
    /// (DECISION #7). Every failure was "no AAC"/"no Opus" if and only if the
    /// track exists and nothing would change on a retry, so that is permanent;
    /// anything else stays transient.
    fn terminal_error(&self, track_id: &str, failures: &[(Client, AppError)]) -> AppError {
        if failures.iter().all(|(_, error)| is_missing_format(error)) {
            // Every client answered, none of them with AAC or Opus. The track
            // exists, so this is permanent for now — and the message names the
            // format debt, not a region or a removal.
            return AppError::permanent(
                ErrorSource::Streaming,
                format!(
                    "no AAC or Opus format for {track_id} from any of {} sources",
                    self.sources.len()
                ),
                None,
            );
        }

        let detail = failures
            .iter()
            .map(|(client, error)| format!("{client}: {error}"))
            .collect::<Vec<_>>()
            .join("; ");

        // No source answered. A failure that was not "no AAC" may be a network
        // outage, so this is transient: the retry path and a later load can
        // still succeed. The prefix is stable on purpose — the owner's risk
        // table detects IP blocking by "all N sources failed".
        AppError::transient(
            ErrorSource::Streaming,
            format!(
                "all {} sources failed for {track_id}: {detail}",
                self.sources.len()
            ),
        )
    }

    /// Recovery path for a 403 *during playback*: the cached URL died early,
    /// so drop it and resolve again. This is a cache miss, not a failure of
    /// the track.
    pub async fn refresh(
        &self,
        cache: &StreamCache,
        track_id: &str,
    ) -> Result<StreamUrl, AppError> {
        cache.invalidate(track_id).await?;
        self.resolve(cache, track_id).await
    }
}

/// Wall clock, in seconds, for `resolved_at` / `expires_at`.
pub fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Test-only switch for the DECISION #16 live proof. Compiled only with the
/// `test-knob` feature, which no production build enables; production has no
/// way to select Opus ahead of AAC.
#[cfg(feature = "test-knob")]
static FORCE_OPUS: AtomicBool = AtomicBool::new(false);

/// Test-only: force the Opus pass on or off. Reachable only through the
/// `test-knob` feature, so `cargo build` and the app cannot call it.
#[cfg(feature = "test-knob")]
#[allow(dead_code)] // DECISION #16 live-proof knob; set by the play example in test-knob builds
pub fn force_opus_for_tests(enabled: bool) {
    FORCE_OPUS.store(enabled, Ordering::SeqCst);
}

#[cfg(feature = "test-knob")]
fn forced_opus() -> bool {
    FORCE_OPUS.load(Ordering::SeqCst)
}

#[cfg(not(feature = "test-knob"))]
const fn forced_opus() -> bool {
    false
}

/// 403 on a resolve: geo-blocked or removed. Never retried.
pub fn geo_blocked(track_id: &str) -> AppError {
    AppError::permanent(
        ErrorSource::Streaming,
        format!("{track_id} is not available in your region"),
        Some(403),
    )
}

/// Phrase that marks a "serves the track, but not as AAC" failure. It is a
/// message, not a type, because `AppError` has four variants and none of them
/// means this; the chain converts it to a permanent error when every client
/// agrees.
pub const NO_FORMAT_MARKER: &str = "no AAC format";

/// Phrase that marks the same for the Opus pass (DECISION #16).
pub const NO_OPUS_MARKER: &str = "no Opus format";

/// A client answered, but no AAC format matched.
///
/// Transient **inside the chain** so the next client is tried; if no client
/// has AAC, [`ResolveChain::resolve`] reports it as permanent (DECISION #2).
pub fn no_aac_format(track_id: &str, detail: &str) -> AppError {
    AppError::transient(
        ErrorSource::Streaming,
        format!("{track_id} has {NO_FORMAT_MARKER}: {detail}"),
    )
}

/// A client answered the Opus pass without an Opus format.
///
/// Transient inside the chain like [`no_aac_format`]; permanent only when no
/// client had AAC or Opus (DECISION #16).
pub fn no_opus_format(track_id: &str, detail: &str) -> AppError {
    AppError::transient(
        ErrorSource::Streaming,
        format!("{track_id} has {NO_OPUS_MARKER}: {detail}"),
    )
}

/// True when a failure means "this client cannot serve the track as AAC/Opus".
pub fn is_missing_format(error: &AppError) -> bool {
    let message = error_message(error);
    message.contains(NO_FORMAT_MARKER) || message.contains(NO_OPUS_MARKER)
}

fn error_message(error: &AppError) -> &str {
    match error {
        AppError::Transient { message, .. }
        | AppError::Permanent { message, .. }
        | AppError::Auth { message, .. } => message,
        AppError::NotFound { what, .. } => what,
    }
}

/// Empty `streamingData`: the track is not available here. Never retried.
pub fn unavailable(track_id: &str) -> AppError {
    AppError::permanent(
        ErrorSource::Streaming,
        format!("{track_id} is no longer available"),
        Some(404),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streaming::cache::StreamCache;
    use crate::test_support::temp_database;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    /// A source with canned outcomes, recording how often it was called.
    struct Scripted {
        client: Client,
        outcomes: Mutex<VecDeque<Result<String, AppError>>>,
        opus: Mutex<VecDeque<Result<String, AppError>>>,
        calls: AtomicU32,
        opus_calls: AtomicU32,
    }

    impl Scripted {
        fn new(client: Client, outcomes: Vec<Result<String, AppError>>) -> Arc<Self> {
            Self::with_opus(client, outcomes, vec![])
        }

        fn with_opus(
            client: Client,
            outcomes: Vec<Result<String, AppError>>,
            opus: Vec<Result<String, AppError>>,
        ) -> Arc<Self> {
            Arc::new(Self {
                client,
                outcomes: Mutex::new(outcomes.into()),
                opus: Mutex::new(opus.into()),
                calls: AtomicU32::new(0),
                opus_calls: AtomicU32::new(0),
            })
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }

        fn opus_calls(&self) -> u32 {
            self.opus_calls.load(Ordering::SeqCst)
        }
    }

    impl StreamSource for Scripted {
        fn client(&self) -> Client {
            self.client
        }

        fn resolve<'a>(&'a self, _track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                self.outcomes
                    .lock()
                    .expect("lock")
                    .pop_front()
                    .unwrap_or_else(|| {
                        Err(AppError::transient(ErrorSource::Streaming, "exhausted"))
                    })
            })
        }

        fn resolve_opus<'a>(&'a self, track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>> {
            Box::pin(async move {
                self.opus_calls.fetch_add(1, Ordering::SeqCst);
                self.opus.lock().expect("lock").pop_front().unwrap_or_else(|| {
                    Err(no_opus_format(track_id, "scripted source has no Opus"))
                })
            })
        }
    }

    fn ok(url: &str) -> Result<String, AppError> {
        Ok(url.to_owned())
    }

    fn transient(message: &str) -> Result<String, AppError> {
        Err(AppError::transient(ErrorSource::Streaming, message))
    }

    #[tokio::test]
    async fn falls_back_from_web_remix_to_android_vr() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(Client::WebRemix, vec![transient("503")]);
        let android = Scripted::new(Client::AndroidVr, vec![ok("https://android/audio")]);
        let ytdlp = Scripted::new(Client::YtDlp, vec![ok("https://ytdlp/audio")]);

        let chain = ResolveChain::new(vec![
            web_remix.clone(),
            android.clone(),
            ytdlp.clone(),
        ]);
        let url = chain.resolve(&cache, "yt:abc").await.expect("resolve");

        assert_eq!(url.client, Client::AndroidVr);
        assert_eq!(url.url, "https://android/audio");
        assert_eq!(web_remix.calls(), 1);
        assert_eq!(android.calls(), 1);
        assert_eq!(ytdlp.calls(), 0, "the fallback must stop at the first hit");
    }

    #[tokio::test]
    async fn permanent_error_stops_the_chain() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(Client::WebRemix, vec![Err(geo_blocked("yt:abc"))]);
        let android = Scripted::new(Client::AndroidVr, vec![ok("https://android/audio")]);

        let chain = ResolveChain::new(vec![web_remix.clone(), android.clone()]);
        let error = chain.resolve(&cache, "yt:abc").await.expect_err("blocked");

        assert!(matches!(
            error,
            AppError::Permanent { code: Some(403), .. }
        ));
        assert_eq!(android.calls(), 0, "a geo-block must not be retried");
    }

    #[tokio::test]
    async fn cache_hit_skips_every_source() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(Client::WebRemix, vec![ok("https://web/audio")]);
        let chain = ResolveChain::new(vec![web_remix.clone()]);

        let now = 5_000_000;
        chain
            .resolve_at(&cache, "yt:abc", now)
            .await
            .expect("first resolve");
        let second = chain
            .resolve_at(&cache, "yt:abc", now + 30)
            .await
            .expect("cached resolve");

        assert_eq!(web_remix.calls(), 1);
        assert_eq!(second.url, "https://web/audio");
        assert_eq!(second.client, Client::WebRemix);
    }

    #[tokio::test]
    async fn expired_cache_row_resolves_again() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(
            Client::WebRemix,
            vec![ok("https://one"), ok("https://two")],
        );
        let chain = ResolveChain::new(vec![web_remix.clone()]);

        let now = 7_000_000;
        chain.resolve_at(&cache, "yt:abc", now).await.expect("first");
        let second = chain
            .resolve_at(&cache, "yt:abc", now + crate::streaming::cache::CACHE_TTL_SECS)
            .await
            .expect("second");

        assert_eq!(web_remix.calls(), 2);
        assert_eq!(second.url, "https://two");
    }

    #[tokio::test]
    async fn refresh_drops_the_stale_row_and_reresolves() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(
            Client::WebRemix,
            vec![ok("https://stale"), ok("https://fresh")],
        );
        let chain = ResolveChain::new(vec![web_remix.clone()]);

        let now = 9_000_000;
        chain.resolve_at(&cache, "yt:abc", now).await.expect("first");
        let fresh = chain.refresh(&cache, "yt:abc").await.expect("refresh");

        assert_eq!(fresh.url, "https://fresh");
        assert_eq!(web_remix.calls(), 2);
    }

    /// Replaces `all_transient_failures_become_a_permanent_error`, whose
    /// assertion was the bug DECISION #7 corrects: an outage used to read as a
    /// dead track.
    #[tokio::test]
    async fn every_source_failing_transiently_is_a_transient_error() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(Client::WebRemix, vec![transient("timeout")]);
        let android = Scripted::new(Client::AndroidVr, vec![transient("503")]);
        let ytdlp = Scripted::new(Client::YtDlp, vec![transient("reset")]);

        let chain = ResolveChain::new(vec![web_remix.clone(), android.clone(), ytdlp.clone()]);
        let error = chain
            .resolve(&cache, "yt:abc")
            .await
            .expect_err("all failed");

        let message = match error {
            AppError::Transient { message, .. } => message,
            other => panic!("an outage must be transient, got {other:?}"),
        };

        assert!(
            message.starts_with("all 3 sources failed for yt:abc"),
            "the risk table detects IP blocking by this prefix: {message}"
        );
        for (client, reason) in [
            ("web_remix", "timeout"),
            ("android_vr", "503"),
            ("ytdlp", "reset"),
        ] {
            assert!(message.contains(client), "{client} missing: {message}");
            assert!(message.contains(reason), "{reason} missing: {message}");
        }

        // One call per source: the chain never retries on its own, so a caller's
        // backoff is the only repetition.
        assert_eq!(web_remix.calls(), 1);
        assert_eq!(android.calls(), 1);
        assert_eq!(ytdlp.calls(), 1);

        assert!(
            cache
                .get("yt:abc", now_unix())
                .await
                .expect("get")
                .is_none(),
            "a failed resolve must not be cached"
        );
    }

    /// A timeout from the first client must not be overwritten by the last
    /// client's "no AAC": not every failure lacked the format, so a retry may
    /// still succeed (DECISION #7).
    #[tokio::test]
    async fn a_timeout_beside_a_missing_format_stays_transient() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(Client::WebRemix, vec![transient("timeout")]);
        let android = Scripted::new(
            Client::AndroidVr,
            vec![Err(no_aac_format("yt:abc", "only Opus"))],
        );

        let chain = ResolveChain::new(vec![web_remix.clone(), android.clone()]);
        let error = chain.resolve(&cache, "yt:abc").await.expect_err("mixed");

        match error {
            AppError::Transient { message, .. } => assert!(
                message.starts_with("all 2 sources failed for yt:abc"),
                "{message}"
            ),
            other => panic!("one timeout is enough to stay transient, got {other:?}"),
        }

        assert_eq!(web_remix.calls(), 1);
        assert_eq!(android.calls(), 1);
    }

    /// The same pair in the opposite order: the no-AAC failure comes first, so
    /// the classification must not depend on which source ran last.
    #[tokio::test]
    async fn a_missing_format_beside_a_timeout_stays_transient() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(
            Client::WebRemix,
            vec![Err(no_aac_format("yt:abc", "only Opus"))],
        );
        let android = Scripted::new(Client::AndroidVr, vec![transient("503")]);

        let chain = ResolveChain::new(vec![web_remix.clone(), android.clone()]);
        let error = chain.resolve(&cache, "yt:abc").await.expect_err("mixed");

        assert!(error.is_transient(), "{error:?}");
        assert_eq!(web_remix.calls(), 1);
        assert_eq!(android.calls(), 1);
    }

    #[tokio::test]
    async fn empty_streaming_data_is_permanent() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(Client::WebRemix, vec![Err(unavailable("yt:abc"))]);
        let chain = ResolveChain::new(vec![web_remix]);

        let error = chain.resolve(&cache, "yt:abc").await.expect_err("gone");
        assert!(matches!(error, AppError::Permanent { code: Some(404), .. }));
    }

    #[tokio::test]
    async fn aac_on_the_second_client_beats_opus_on_the_first() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::with_opus(
            Client::WebRemix,
            vec![Err(no_aac_format("yt:abc", "only Opus"))],
            vec![ok("https://web/opus")],
        );
        let android = Scripted::new(Client::AndroidVr, vec![ok("https://android/aac")]);

        let chain = ResolveChain::new(vec![web_remix.clone(), android.clone()]);
        let url = chain.resolve(&cache, "yt:abc").await.expect("fallback");

        assert_eq!(url.client, Client::AndroidVr);
        assert_eq!(url.url, "https://android/aac");
        assert_eq!(android.opus_calls(), 0, "an AAC client must not be asked for Opus");
        assert_eq!(
            web_remix.opus_calls(),
            0,
            "Opus from the first client must lose to AAC from the second (DECISION #16)"
        );
    }

    #[tokio::test]
    async fn opus_is_returned_only_when_no_client_has_aac() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::with_opus(
            Client::WebRemix,
            vec![Err(no_aac_format("yt:abc", "only Opus"))],
            vec![ok("https://web/opus")],
        );
        let android = Scripted::with_opus(
            Client::AndroidVr,
            vec![Err(no_aac_format("yt:abc", "only Opus"))],
            vec![ok("https://android/opus")],
        );

        let chain = ResolveChain::new(vec![web_remix.clone(), android.clone()]);
        let url = chain.resolve(&cache, "yt:abc").await.expect("opus fallback");

        assert_eq!(url.client, Client::WebRemix);
        assert_eq!(url.url, "https://web/opus", "the first Opus candidate wins");
        assert_eq!(web_remix.opus_calls(), 1);
        assert_eq!(
            android.opus_calls(),
            0,
            "the second Opus candidate is never fetched when the first works"
        );
    }

    #[tokio::test]
    async fn missing_format_advances_to_the_next_client() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(
            Client::WebRemix,
            vec![Err(no_aac_format("yt:abc", "only Opus"))],
        );
        let android = Scripted::new(Client::AndroidVr, vec![ok("https://android/audio")]);

        let chain = ResolveChain::new(vec![web_remix.clone(), android.clone()]);
        let url = chain.resolve(&cache, "yt:abc").await.expect("fallback");

        assert_eq!(url.client, Client::AndroidVr);
        assert_eq!(web_remix.calls(), 1);
        assert_eq!(android.calls(), 1);
        assert_eq!(
            web_remix.opus_calls(),
            0,
            "there is no Opus pass when a later client has AAC"
        );
    }

    #[tokio::test]
    async fn a_geo_block_still_stops_the_chain_before_the_format_fallback() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(Client::WebRemix, vec![Err(geo_blocked("yt:abc"))]);
        let android = Scripted::new(Client::AndroidVr, vec![ok("https://android/audio")]);

        let chain = ResolveChain::new(vec![web_remix, android.clone()]);
        let error = chain.resolve(&cache, "yt:abc").await.expect_err("blocked");

        assert!(matches!(
            error,
            AppError::Permanent { code: Some(403), .. }
        ));
        assert_eq!(android.calls(), 0);
    }

    #[tokio::test]
    async fn every_client_without_aac_or_opus_is_a_permanent_error() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);

        let web_remix = Scripted::new(
            Client::WebRemix,
            vec![Err(no_aac_format("yt:abc", "only Opus"))],
        );
        let android = Scripted::new(
            Client::AndroidVr,
            vec![Err(no_aac_format("yt:abc", "only Opus"))],
        );

        let chain = ResolveChain::new(vec![web_remix, android]);
        let error = chain.resolve(&cache, "yt:abc").await.expect_err("no AAC");

        match error {
            AppError::Permanent { message, .. } => {
                assert!(message.contains("no AAC or Opus format"), "{message}");
                assert!(message.contains("yt:abc"), "{message}");
            }
            other => panic!("expected a permanent error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn the_cacheless_walk_uses_the_same_clients_and_writes_nothing() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);
        let kept = cache
            .put("yt:kept", "https://kept/audio", Client::WebRemix, 1_000)
            .await
            .expect("seed");

        let web_remix = Scripted::new(Client::WebRemix, vec![ok("https://fresh/audio")]);
        let android = Scripted::new(Client::AndroidVr, vec![ok("https://unused/audio")]);
        let chain = ResolveChain::new(vec![web_remix.clone(), android.clone()]);

        let url = chain
            .classify_without_cache("yt:new", 2_000)
            .await
            .expect("dry walk");

        assert_eq!(url.client, Client::WebRemix);
        assert_eq!(url.url, "https://fresh/audio");
        assert_eq!(url.resolved_at, 2_000);
        assert_eq!(url.expires_at, 2_000 + CACHE_TTL_SECS);
        assert_eq!(web_remix.calls(), 1);
        assert_eq!(android.calls(), 0, "the walk stops at the first hit");
        assert!(
            cache.get("yt:new", 2_000).await.expect("get").is_none(),
            "a cacheless walk must not write a row"
        );
        assert_eq!(
            cache.get("yt:kept", 2_000).await.expect("get"),
            Some(kept),
            "existing rows must be untouched"
        );
    }

    #[test]
    fn client_names_round_trip() {
        for client in Client::CHAIN {
            assert_eq!(Client::from_stored(client.as_str()), Some(client));
        }
        assert_eq!(Client::from_stored("android_music"), None);
    }
}
