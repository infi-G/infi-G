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
    use crate::streaming::resolve::{BoxFuture, Client, StreamSource};
    use crate::test_support::temp_database;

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
}
