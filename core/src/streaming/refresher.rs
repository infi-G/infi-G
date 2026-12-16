//! The refresher adapter: playback's synchronous contract over the async chain.
//!
//! Spec: `1 Streaming Playback` → "expired URL", DECISION #6.
//!
//! The engine thread must not own a tokio runtime (E-009), and the resolve
//! chain is `async`, so this adapter bridges the two: it spawns the refresh on
//! the app's runtime and waits on a channel with a deadline. The engine never
//! calls `block_on`.
//!
//! It calls [`ResolveChain::refresh`], never `resolve`: the cached row is the
//! dead URL, so resolving again would hand back the same refusal.

use std::sync::Arc;
use std::time::Duration;

use crate::error::{AppError, ErrorSource};
use crate::playback::StreamRefresher;
use crate::streaming::{ResolveChain, StreamCache};

/// Deadline for one refresh. A resolver that hangs must not freeze playback
/// forever; the engine treats the timeout as transient.
pub const REFRESH_TIMEOUT: Duration = Duration::from_secs(20);

/// Implements [`StreamRefresher`] over the real resolve chain.
pub struct ChainRefresher {
    chain: Arc<ResolveChain>,
    cache: StreamCache,
    runtime: tokio::runtime::Handle,
    timeout: Duration,
}

impl ChainRefresher {
    pub fn new(
        chain: Arc<ResolveChain>,
        cache: StreamCache,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        Self {
            chain,
            cache,
            runtime,
            timeout: REFRESH_TIMEOUT,
        }
    }

    /// Test seam: inject the deadline instead of waiting 20 s for it.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl StreamRefresher for ChainRefresher {
    fn refresh(&self, track_id: &str) -> Result<String, AppError> {
        let (tx, rx) = std::sync::mpsc::channel();
        let chain = Arc::clone(&self.chain);
        let cache = self.cache.clone();
        let id = track_id.to_owned();

        self.runtime.spawn(async move {
            let result = chain.refresh(&cache, &id).await.map(|url| url.url);
            // A closed receiver means the engine gave up; nothing to do.
            let _ = tx.send(result);
        });

        match rx.recv_timeout(self.timeout) {
            Ok(result) => result,
            Err(_) => Err(AppError::transient(
                ErrorSource::Streaming,
                format!(
                    "refresh timed out after {} ms for {track_id}",
                    self.timeout.as_millis()
                ),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streaming::cache::StreamCache;
    use crate::streaming::resolve::{now_unix, BoxFuture, Client, StreamSource};
    use crate::test_support::temp_database;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    /// A source with canned URLs, recording how often it was asked.
    struct Scripted {
        urls: Mutex<VecDeque<String>>,
        calls: AtomicU32,
    }

    impl Scripted {
        fn new(urls: Vec<&str>) -> Arc<Self> {
            Arc::new(Self {
                urls: Mutex::new(urls.into_iter().map(str::to_owned).collect()),
                calls: AtomicU32::new(0),
            })
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl StreamSource for Scripted {
        fn client(&self) -> Client {
            Client::WebRemix
        }

        fn resolve<'a>(&'a self, _track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                self.urls
                    .lock()
                    .expect("lock")
                    .pop_front()
                    .ok_or_else(|| AppError::transient(ErrorSource::Streaming, "exhausted"))
            })
        }
    }

    /// A source that never answers in time.
    struct Hanging;

    impl StreamSource for Hanging {
        fn client(&self) -> Client {
            Client::WebRemix
        }

        fn resolve<'a>(&'a self, _track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>> {
            Box::pin(async move {
                tokio::time::sleep(Duration::from_secs(30)).await;
                Err(AppError::transient(ErrorSource::Streaming, "too late"))
            })
        }
    }

    #[tokio::test]
    async fn a_slow_chain_becomes_a_transient_timeout() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);
        let chain = Arc::new(ResolveChain::new(vec![Arc::new(Hanging)]));

        // The 20 s deadline is injected down to 50 ms so the test does not wait
        // it out; the production constant is unchanged.
        let refresher = ChainRefresher::new(chain, cache, tokio::runtime::Handle::current())
            .with_timeout(Duration::from_millis(50));

        let error = refresher.refresh("yt:test").expect_err("timeout");
        assert!(error.is_transient(), "{error:?}");
        assert!(error.to_string().contains("timed out"), "{error}");
    }

    // Multi-threaded, like the app: the adapter blocks its caller while the
    // refresh runs on a runtime worker, so a current-thread runtime would
    // deadlock until the deadline.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_adapter_returns_the_refreshed_url_and_replaces_the_dead_row() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);
        let now = now_unix();
        cache
            .put("yt:abc", "https://dead", Client::WebRemix, now)
            .await
            .expect("seed a still-valid dead row");

        let source = Scripted::new(vec!["https://fresh"]);
        let chain = Arc::new(ResolveChain::new(vec![source.clone()]));
        let refresher =
            ChainRefresher::new(chain, cache.clone(), tokio::runtime::Handle::current());

        let url = refresher.refresh("yt:abc").expect("refresh");

        assert_eq!(url, "https://fresh", "the adapter must hand back the new URL");
        assert_eq!(
            source.calls(),
            1,
            "one refresh must ask the chain exactly once"
        );

        let row = cache
            .get("yt:abc", now)
            .await
            .expect("get")
            .expect("row must survive");
        assert_eq!(
            row.url, "https://fresh",
            "the dead row must be replaced, not kept"
        );
    }

    /// Negative control: the cache row is honoured by `resolve`, which is why
    /// the adapter must call `refresh`.
    #[tokio::test(flavor = "multi_thread")]
    async fn resolving_instead_of_refreshing_returns_the_dead_url() {
        let db = temp_database().await;
        let cache = StreamCache::new(db);
        let now = now_unix();
        cache
            .put("yt:abc", "https://dead", Client::WebRemix, now)
            .await
            .expect("seed a still-valid dead row");

        let source = Scripted::new(vec!["https://fresh"]);
        let chain = ResolveChain::new(vec![source.clone()]);

        let resolved = chain.resolve(&cache, "yt:abc").await.expect("resolve");

        assert_eq!(resolved.url, "https://dead");
        assert_eq!(
            source.calls(),
            0,
            "a still-valid cache row must keep the source untouched"
        );
    }

    /// DECISION #7: an exhausted chain is transient, and the engine must carry
    /// that same error through unchanged.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_exhausted_chain_reaches_the_engine_as_transient() {
        use crate::playback::{Player, PlayerEvent};
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        let db = temp_database().await;
        let cache = StreamCache::new(db);
        let source = Scripted::new(vec![]);
        let chain = Arc::new(ResolveChain::new(vec![source.clone()]));
        let refresher = Arc::new(ChainRefresher::new(
            chain,
            cache,
            tokio::runtime::Handle::current(),
        ));

        // Caller side: every source failed transiently, so the adapter hands
        // back a transient error naming the attempts.
        let error = refresher.refresh("yt:abc").expect_err("exhausted chain");
        let message = match error {
            AppError::Transient { message, .. } => message,
            other => panic!("an exhausted chain must be transient, got {other:?}"),
        };
        assert!(
            message.starts_with("all 1 sources failed for yt:abc"),
            "{message}"
        );

        // Engine side: a 403 forces the refresh, the refresh fails transiently,
        // and `Failed` carries it unchanged.
        let dead = serve(wav_bytes(0.2, 8_000), vec![Step::Refuse(403)]);
        let player = Player::start(refresher).expect("engine starts");
        player.load("yt:abc", dead.url.clone());

        let mut failed = None;
        while let Ok(event) = player.events().recv_timeout(Duration::from_secs(10)) {
            if let PlayerEvent::Failed(error) = event {
                failed = Some(error);
                break;
            }
        }

        let failed = failed.expect("a refusal with no fresh URL must fail");
        match failed {
            AppError::Transient { message, .. } => assert!(
                message.starts_with("all 1 sources failed for yt:abc"),
                "the engine must not reclassify the chain error: {message}"
            ),
            other => panic!("the Failed event must carry the transient error, got {other:?}"),
        }
    }

    /// The deadline is a product decision (DECISION #6), so the value itself is
    /// pinned, and the smoke probe must use the production adapter unchanged.
    /// Since DECISION #32 the probe goes through `Core`, which builds the
    /// production `ChainRefresher` internally with this same deadline.
    #[test]
    fn the_production_deadline_is_twenty_seconds_and_the_probe_uses_it() {
        assert_eq!(REFRESH_TIMEOUT, Duration::from_secs(20));

        let probe = include_str!("../../examples/play.rs");
        assert!(
            probe.contains("Core::open_async("),
            "core/examples/play.rs must build its player through Core"
        );
        assert!(
            probe.contains("resolve_and_load("),
            "core/examples/play.rs must resolve through the production chain"
        );
        assert!(
            !probe.contains("with_timeout"),
            "core/examples/play.rs must not shorten the production deadline"
        );
    }
}
