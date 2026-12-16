//! The lyrics service: cache first, then one parallel fan-out with
//! scored selection (DECISION #27, B4.1).
//!
//! The fan-out runs off the playback path (it is an async service the
//! caller drives; nothing here touches the audio engine) and never
//! blocks playback or the first paint: a superseded track cancels its
//! fan-out through the caller's flag and the result is discarded.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::task::JoinSet;

use crate::db::Database;
use crate::lyrics::cache::{
    lyrics_cache_get, lyrics_cache_put, lyrics_cache_put_negative,
    lyrics_cache_replace_if_better, LyricsCacheLookup,
};
use crate::lyrics::providers::{now_unix, LyricsProvider, ProviderError};
use crate::lyrics::score::{
    select, LyricsCandidate, LyricsQuery, ScoredCandidate, Selection,
};

/// Per-provider timeout including the body read.
pub const PROVIDER_TIMEOUT: Duration = Duration::from_secs(5);
/// Whole fan-out deadline.
pub const FANOUT_DEADLINE: Duration = Duration::from_secs(6);
/// Early-accept grace: when a candidate scores at least this, wait this
/// long for better ones, then choose and cancel the rest.
pub const EARLY_ACCEPT_GRACE: Duration = Duration::from_millis(300);
pub const EARLY_ACCEPT_MIN_TOTAL: i64 = 90;

/// What a lyrics lookup decided.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[allow(clippy::large_enum_variant)] // returned by value to callers; boxing adds no safety here
pub enum LyricsOutcome {
    Won {
        winner: crate::lyrics::model::Lyrics,
        runner_up: Option<crate::lyrics::model::Lyrics>,
        from_cache: bool,
        stale: bool,
    },
    Instrumental {
        from_cache: bool,
    },
    NoLyrics {
        from_cache: bool,
    },
    Cancelled,
}

/// One provider's part in a fan-out, for the log line.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderRun {
    pub provider: String,
    pub status: String,
    pub latency_ms: u128,
}

struct FanoutOutput {
    runs: Vec<ProviderRun>,
    candidates: Vec<LyricsCandidate>,
    cancelled: bool,
}

struct CompletedFetch {
    run: ProviderRun,
    candidates: Vec<LyricsCandidate>,
    retry_after_secs: Option<u64>,
}

/// The lyrics fan-out service over the #28 cache.
pub struct LyricsService {
    db: Database,
    providers: Vec<Arc<dyn LyricsProvider>>,
    disabled: HashSet<String>,
    skip_until: Arc<Mutex<HashMap<String, i64>>>,
    provider_timeout: Duration,
    fanout_deadline: Duration,
    grace: Duration,
    custom_lyrics_dir: Option<std::path::PathBuf>,
    background: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
impl LyricsService {
    pub fn new(db: Database, providers: Vec<Arc<dyn LyricsProvider>>) -> Self {
        Self {
            db,
            providers,
            disabled: HashSet::new(),
            skip_until: Arc::new(Mutex::new(HashMap::new())),
            provider_timeout: PROVIDER_TIMEOUT,
            fanout_deadline: FANOUT_DEADLINE,
            grace: EARLY_ACCEPT_GRACE,
            custom_lyrics_dir: std::env::var_os("INFI_G_CUSTOM_LYRICS_DIR")
                .map(std::path::PathBuf::from),
            background: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Providers disabled in settings are skipped, not counted failed.
    pub fn with_disabled_providers(mut self, disabled: HashSet<String>) -> Self {
        self.disabled = disabled;
        self
    }

    /// Directory of user-supplied `<artist> - <title>.lrc` overrides
    /// (Riff pattern): a matching file wins over cache and fan-out.
    pub fn with_custom_lyrics_dir(mut self, dir: std::path::PathBuf) -> Self {
        self.custom_lyrics_dir = Some(dir);
        self
    }

    fn custom_override(&self, query: &LyricsQuery) -> Option<crate::lyrics::model::Lyrics> {
        let dir = self.custom_lyrics_dir.as_ref()?;
        let artist = query.artists.first().map(String::as_str).unwrap_or("");
        let stem = crate::downloads::sanitize_filename(&format!("{artist} - {}", query.title));
        let text = std::fs::read_to_string(dir.join(format!("{stem}.lrc"))).ok()?;
        if crate::lyrics::text::has_broken_lyric_text(&text) {
            return None;
        }
        let lines = if text.lines().any(|line| line.trim_start().starts_with('[')) {
            crate::lyrics::parsers::parse_lrc(&text)
        } else {
            crate::lyrics::parsers::parse_plain(&text)
        };
        if lines.is_empty() {
            return None;
        }
        Some(crate::lyrics::model::Lyrics::new(
            lines,
            None,
            false,
            crate::lyrics::model::LyricsProvenance {
                provider: "local".to_owned(),
                provider_duration_ms: None,
                retrieved_at: now_unix(),
                attribution: "Local lyrics file (local)".to_owned(),
            },
        ))
    }

    /// Override the fan-out timing (tests pin small values; production
    /// keeps the DECISION constants).
    pub fn with_timeouts(
        mut self,
        provider_timeout: Duration,
        fanout_deadline: Duration,
        grace: Duration,
    ) -> Self {
        self.provider_timeout = provider_timeout;
        self.fanout_deadline = fanout_deadline;
        self.grace = grace;
        self
    }

    fn track_background(&self, handle: tokio::task::JoinHandle<()>) {
        self.background.lock().expect("background lock").push(handle);
    }

    /// Join every background write/revalidation spawned so far.
    pub async fn await_background(&self) {
        loop {
            let handles: Vec<_> = {
                let mut held = self.background.lock().expect("background lock");
                held.drain(..).collect()
            };
            if handles.is_empty() {
                return;
            }
            for handle in handles {
                let _ = handle.await;
            }
        }
    }

    /// Look up lyrics for `query`. `cancelled` is the caller's
    /// superseded-track flag; when it rises the fan-out is abandoned,
    /// discarded and not cached.
    pub async fn get(
        &self,
        query: &LyricsQuery,
        cancelled: &AtomicBool,
    ) -> LyricsOutcome {
        // A user-supplied local .lrc override wins over everything.
        if let Some(custom) = self.custom_override(query) {
            return LyricsOutcome::Won {
                winner: custom,
                runner_up: None,
                from_cache: false,
                stale: false,
            };
        }
        let now = now_unix();
        let audio_ms = query.effective_audio_ms();
        match lyrics_cache_get(&self.db, &query.track_id, audio_ms, now, false)
            .await
            .unwrap_or(LyricsCacheLookup::Miss)
        {
            LyricsCacheLookup::Hit(entry) => LyricsOutcome::Won {
                winner: entry.winner,
                runner_up: entry.runner_up,
                from_cache: true,
                stale: false,
            },
            LyricsCacheLookup::StaleHit(entry) => {
                // Return now; revalidate in the background (joined via
                // await_background for tests/shutdown).
                let stale_winner = entry.winner.clone();
                let stale_runner = entry.runner_up.clone();
                self.spawn_revalidation(query.clone());
                LyricsOutcome::Won {
                    winner: stale_winner,
                    runner_up: stale_runner,
                    from_cache: true,
                    stale: true,
                }
            }
            LyricsCacheLookup::Negative { .. } => LyricsOutcome::NoLyrics { from_cache: true },
            LyricsCacheLookup::Miss => self.fetch_and_cache(query, cancelled).await,
        }
    }

    async fn fetch_and_cache(&self, query: &LyricsQuery, cancelled: &AtomicBool) -> LyricsOutcome {
        let output = self.run_fanout(query, cancelled).await;
        if output.cancelled {
            return LyricsOutcome::Cancelled;
        }
        let (selection, scored) = select(query, &output.candidates);
        let audio_ms = query.effective_audio_ms();
        let now = now_unix();

        let outcome = match &selection {
            Selection::Won { winner, runner_up } => {
                let mut winner_lyrics = winner.candidate.lyrics.clone();
                winner_lyrics.score = Some(winner.breakdown);
                let mut runner_lyrics = runner_up.as_ref().map(|runner| {
                    let mut lyrics = runner.candidate.lyrics.clone();
                    lyrics.score = Some(runner.breakdown);
                    lyrics
                });
                tracing::info!(target: "lyrics", "{}", format_fanout_log(query, &output.runs, Some(winner), runner_up.as_ref(), &scored, &selection));
                // Write without delaying the answer.
                let db = self.db.clone();
                let track_id = query.track_id.clone();
                let store_winner = winner_lyrics.clone();
                let store_runner = runner_lyrics.clone();
                self.track_background(tokio::spawn(async move {
                    let _ = lyrics_cache_put(&db, &track_id, &store_winner, store_runner.as_ref(), audio_ms, now).await;
                }));
                LyricsOutcome::Won {
                    winner: winner_lyrics,
                    runner_up: runner_lyrics.take(),
                    from_cache: false,
                    stale: false,
                }
            }
            Selection::Instrumental => {
                tracing::info!(target: "lyrics", "{}", format_fanout_log(query, &output.runs, None, None, &scored, &selection));
                self.spawn_negative(query.clone(), audio_ms, now);
                LyricsOutcome::Instrumental { from_cache: false }
            }
            Selection::NoLyrics { .. } => {
                tracing::info!(target: "lyrics", "{}", format_fanout_log(query, &output.runs, None, None, &scored, &selection));
                self.spawn_negative(query.clone(), audio_ms, now);
                LyricsOutcome::NoLyrics { from_cache: false }
            }
        };
        outcome
    }

    fn spawn_negative(&self, query: LyricsQuery, audio_ms: Option<i64>, now: i64) {
        let db = self.db.clone();
        self.track_background(tokio::spawn(async move {
            let _ = lyrics_cache_put_negative(&db, &query.track_id, audio_ms, now).await;
        }));
    }

    fn spawn_revalidation(&self, query: LyricsQuery) {
        let db = self.db.clone();
        let providers = self.providers.clone();
        let disabled = self.disabled.clone();
        let skip_until = self.skip_until.clone();
        let (provider_timeout, fanout_deadline, grace) = (
            self.provider_timeout,
            self.fanout_deadline,
            self.grace,
        );
        let service = Arc::new(LyricsService {
            db: db.clone(),
            providers,
            disabled,
            skip_until,
            provider_timeout,
            fanout_deadline,
            grace,
            custom_lyrics_dir: self.custom_lyrics_dir.clone(),
            background: Arc::new(Mutex::new(Vec::new())),
        });
        self.track_background(tokio::spawn(async move {
            let flag = AtomicBool::new(false);
            let output = service.run_fanout(&query, &flag).await;
            if output.cancelled {
                return;
            }
            let (selection, _scored) = select(&query, &output.candidates);
            if let Selection::Won { winner, runner_up } = selection {
                let mut winner_lyrics = winner.candidate.lyrics.clone();
                winner_lyrics.score = Some(winner.breakdown);
                let runner_lyrics = runner_up.as_ref().map(|runner| {
                    let mut lyrics = runner.candidate.lyrics.clone();
                    lyrics.score = Some(runner.breakdown);
                    lyrics
                });
                let _ = lyrics_cache_replace_if_better(
                    &db,
                    &query.track_id,
                    &winner_lyrics,
                    runner_lyrics.as_ref(),
                    query.effective_audio_ms(),
                    now_unix(),
                )
                .await;
            }
            // No winner on revalidation: the cached entry stays usable
            // until its own windows expire; nothing is overwritten.
        }));
    }

    async fn run_fanout(&self, query: &LyricsQuery, cancelled: &AtomicBool) -> FanoutOutput {
        let now = now_unix();
        let mut runs: Vec<ProviderRun> = Vec::new();
        let mut candidates: Vec<LyricsCandidate> = Vec::new();
        let mut tasks: JoinSet<CompletedFetch> = JoinSet::new();

        {
            let skip_until = self.skip_until.lock().expect("skip lock");
            for provider in &self.providers {
                let id = provider.id();
                if self.disabled.contains(id) {
                    runs.push(ProviderRun {
                        provider: id.to_owned(),
                        status: "disabled".to_owned(),
                        latency_ms: 0,
                    });
                    continue;
                }
                if let Some(until) = skip_until.get(id) {
                    if *until > now {
                        runs.push(ProviderRun {
                            provider: id.to_owned(),
                            status: "skipped-rate-limit".to_owned(),
                            latency_ms: 0,
                        });
                        continue;
                    }
                }
                let provider = Arc::clone(provider);
                let query_owned = query.clone();
                let timeout = self.provider_timeout;
                tasks.spawn(async move {
                    let started = Instant::now();
                    let (status, fetched, retry_after) =
                        match tokio::time::timeout(timeout, provider.fetch(&query_owned)).await {
                            Ok(Ok(candidates)) => ("ok".to_owned(), candidates, None),
                            Ok(Err(ProviderError::RateLimited { retry_after_secs })) => (
                                "rate-limited".to_owned(),
                                Vec::new(),
                                Some(retry_after_secs),
                            ),
                            Ok(Err(ProviderError::Failed(message))) => {
                                let _ = message;
                                ("failed".to_owned(), Vec::new(), None)
                            }
                            Err(_) => ("timeout".to_owned(), Vec::new(), None),
                        };
                    CompletedFetch {
                        run: ProviderRun {
                            provider: provider.id().to_owned(),
                            status,
                            latency_ms: started.elapsed().as_millis(),
                        },
                        candidates: fetched,
                        retry_after_secs: retry_after,
                    }
                });
            }
        }

        let started = Instant::now();
        let mut grace_deadline: Option<Instant> = None;
        let mut was_cancelled = false;

        while !tasks.is_empty() {
            if cancelled.load(Ordering::Relaxed) {
                was_cancelled = true;
                break;
            }
            if started.elapsed() >= self.fanout_deadline {
                break;
            }
            if let Some(deadline) = grace_deadline {
                if Instant::now() >= deadline {
                    break;
                }
            }
            tokio::select! {
                joined = tasks.join_next() => {
                    let Some(Ok(done)) = joined else { continue };
                    if let Some(retry_after_secs) = done.retry_after_secs {
                        let until = now_unix() + retry_after_secs as i64;
                        self.skip_until
                            .lock()
                            .expect("skip lock")
                            .insert(done.run.provider.clone(), until);
                    }
                    runs.push(done.run);
                    candidates.extend(done.candidates);
                    if grace_deadline.is_none() {
                        let (selection, _scored) = select(query, &candidates);
                        if let Selection::Won { winner, .. } = selection {
                            if winner.breakdown.total >= EARLY_ACCEPT_MIN_TOTAL {
                                grace_deadline = Some(Instant::now() + self.grace);
                            }
                        }
                    }
                }
                _ = tokio::time::sleep(Duration::from_millis(5)) => {}
            }
        }

        if was_cancelled || !tasks.is_empty() {
            tasks.abort_all();
            while tasks.join_next().await.is_some() {}
        }

        FanoutOutput {
            runs,
            candidates,
            cancelled: was_cancelled && cancelled.load(Ordering::Relaxed),
        }
    }
}

/// The one INFO line per fan-out. Provider ids, statuses, latencies,
/// scores and rejection reasons only — never lyric text or URLs.
pub fn format_fanout_log(
    query: &LyricsQuery,
    runs: &[ProviderRun],
    winner: Option<&ScoredCandidate>,
    _runner_up: Option<&ScoredCandidate>,
    scored: &[ScoredCandidate],
    selection: &Selection,
) -> String {
    let providers = runs
        .iter()
        .map(|run| format!("{}:{} {}ms", run.provider, run.status, run.latency_ms))
        .collect::<Vec<_>>()
        .join(", ");
    let mut rejected: Vec<String> = Vec::new();
    if let Selection::NoLyrics { rejected: reasons, .. } = selection {
        rejected = reasons
            .iter()
            .map(|(provider, reason)| format!("{provider}:{}", reason.as_str()))
            .collect();
    }
    let below = scored
        .iter()
        .filter(|item| item.breakdown.total < crate::lyrics::score::MIN_WINNING_TOTAL)
        .count();
    let mut line = format!("track={} providers=[{}] rejected={}", query.track_id, providers, rejected.len());
    if !rejected.is_empty() {
        line.push_str(&format!(" ({})", rejected.join(", ")));
    }
    if below > 0 {
        line.push_str(&format!(" below_minimum={below}"));
    }
    match winner {
        Some(winner) => {
            let b = winner.breakdown;
            line.push_str(&format!(
                " winner={} total={} length={} granularity={} timing={} metadata={} consensus={}",
                winner.candidate.provider, b.total, b.length, b.granularity, b.timing, b.metadata, b.consensus
            ));
        }
        None => line.push_str(" winner=none"),
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::model::{LyricsLine, LyricsProvenance, LyricsWord};
    use crate::lyrics::providers::LrclibProvider;
    use crate::lyrics::score::LyricsCandidate;
    use crate::test_support::http::{serve, Step};
    use crate::test_support::temp_database;
    use std::sync::atomic::AtomicUsize;

    const AUDIO: i64 = 213_000;

    fn query() -> LyricsQuery {
        LyricsQuery {
            track_id: "yt:test-track".to_owned(),
            title: "Never Gonna Give You Up".to_owned(),
            artists: vec!["Rick Astley".to_owned()],
            album: Some("Whenever You Need Somebody".to_owned()),
            audio_ms: Some(AUDIO),
            metadata_ms: None,
        }
    }

    fn good_candidate(provider: &str, secret: &str) -> LyricsCandidate {
        let mut lines = Vec::new();
        for index in 0..10 {
            let start = 10_000 + index * 20_000;
            lines.push(LyricsLine {
                start_ms: Some(start),
                end_ms: Some(start + 1_500),
                text: format!("{secret} line {index}"),
                words: vec![LyricsWord {
                    start_ms: start,
                    end_ms: start + 1_500,
                    text: format!("{secret} line {index}"),
                    syllables: vec![],
                }],
            });
        }
        LyricsCandidate {
            provider: provider.to_owned(),
            title: Some("Never Gonna Give You Up".to_owned()),
            artist: Some("Rick Astley".to_owned()),
            album: Some("Whenever You Need Somebody".to_owned()),
            stated_duration_ms: Some(AUDIO),
            instrumental: false,
            lyrics: crate::lyrics::model::Lyrics::new(
                lines,
                Some("en".to_owned()),
                false,
                LyricsProvenance {
                    provider: provider.to_owned(),
                    provider_duration_ms: Some(AUDIO),
                    retrieved_at: 1_700_000_000,
                    attribution: format!("{provider} (example.test)"),
                },
            ),
        }
    }

    struct FakeProvider {
        id: &'static str,
        delay: Duration,
        result: Result<Vec<LyricsCandidate>, ProviderError>,
        calls: Arc<AtomicUsize>,
    }

    impl LyricsProvider for FakeProvider {
        fn id(&self) -> &'static str {
            self.id
        }
        fn fetch<'a>(
            &'a self,
            _query: &'a LyricsQuery,
        ) -> crate::streaming::BoxFuture<'a, Result<Vec<LyricsCandidate>, ProviderError>> {
            let delay = self.delay;
            let result = self.result.clone();
            let calls = self.calls.clone();
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                if delay > Duration::ZERO {
                    tokio::time::sleep(delay).await;
                }
                result
            })
        }
    }

    fn fake(id: &'static str, delay_ms: u64, candidates: Vec<LyricsCandidate>) -> (Arc<FakeProvider>, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (
            Arc::new(FakeProvider {
                id,
                delay: Duration::from_millis(delay_ms),
                result: Ok(candidates),
                calls: calls.clone(),
            }),
            calls,
        )
    }

    fn service(db: Database, providers: Vec<Arc<dyn LyricsProvider>>) -> LyricsService {
        LyricsService::new(db, providers).with_timeouts(
            Duration::from_secs(5),
            Duration::from_secs(6),
            Duration::from_millis(300),
        )
    }

    #[tokio::test]
    async fn fanout_runs_in_parallel_not_as_a_sum() {
        let db = temp_database().await;
        let (a, _) = fake("lrclib", 300, vec![good_candidate("lrclib", "alpha")]);
        let (b, _) = fake("lrcmux", 300, vec![good_candidate("lrcmux", "alpha")]);
        let (c, _) = fake("plain", 300, vec![good_candidate("plain", "alpha")]);
        let svc = service(db, vec![a, b, c]);
        let started = Instant::now();
        let outcome = svc.get(&query(), &AtomicBool::new(false)).await;
        let elapsed = started.elapsed();
        assert!(matches!(outcome, LyricsOutcome::Won { .. }), "got {outcome:?}");
        assert!(elapsed < Duration::from_millis(650), "elapsed {elapsed:?} looks sequential");
        svc.await_background().await;
    }

    #[tokio::test]
    async fn early_accept_waits_only_the_grace_window() {
        let db = temp_database().await;
        // Word-level, exact duration, full metadata: 35+21+15+15+5 = 91 alone.
        let (fast, _) = fake("lrclib", 0, vec![good_candidate("lrclib", "fast")]);
        let (slow, slow_calls) = fake("lrcmux", 3_000, vec![good_candidate("lrcmux", "slow")]);
        let svc = service(db, vec![fast, slow]);
        let started = Instant::now();
        let outcome = svc.get(&query(), &AtomicBool::new(false)).await;
        let elapsed = started.elapsed();
        assert!(matches!(outcome, LyricsOutcome::Won { .. }), "got {outcome:?}");
        assert!(elapsed < Duration::from_millis(1_500), "elapsed {elapsed:?}");
        assert_eq!(slow_calls.load(Ordering::SeqCst), 1, "the slow provider was asked, then cancelled");
        svc.await_background().await;
    }

    #[tokio::test]
    async fn cancellation_discards_the_fanout_and_caches_nothing() {
        let db = temp_database().await;
        let (slow, _) = fake("lrclib", 5_000, vec![good_candidate("lrclib", "slow")]);
        let svc = service(db, vec![slow]).with_timeouts(
            Duration::from_secs(30),
            Duration::from_secs(30),
            Duration::from_millis(300),
        );
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            flag.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let outcome = svc.get(&query(), &cancelled).await;
        assert_eq!(outcome, LyricsOutcome::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(2), "elapsed {:?}", started.elapsed());

        let lookup = lyrics_cache_get(&svc.db, "yt:test-track", Some(AUDIO), now_unix(), false)
            .await
            .expect("get");
        assert_eq!(lookup, LyricsCacheLookup::Miss);
    }

    #[tokio::test]
    async fn deadline_bounds_the_fanout() {
        let db = temp_database().await;
        let (slow, _) = fake("lrclib", 2_000, vec![good_candidate("lrclib", "slow")]);
        let svc = service(db, vec![slow]).with_timeouts(
            Duration::from_secs(5),
            Duration::from_millis(300),
            Duration::from_millis(300),
        );
        let started = Instant::now();
        let outcome = svc.get(&query(), &AtomicBool::new(false)).await;
        assert!(matches!(outcome, LyricsOutcome::NoLyrics { .. }), "got {outcome:?}");
        assert!(started.elapsed() < Duration::from_secs(1_500), "elapsed {:?}", started.elapsed());
        svc.await_background().await;
    }

    #[tokio::test]
    async fn cache_hit_avoids_a_second_fanout_and_negative_is_respected() {
        let db = temp_database().await;
        let (provider, calls) = fake("lrclib", 0, vec![good_candidate("lrclib", "cached")]);
        let svc = service(db, vec![provider]);
        let first = svc.get(&query(), &AtomicBool::new(false)).await;
        assert!(matches!(first, LyricsOutcome::Won { from_cache: false, .. }));
        svc.await_background().await;
        let second = svc.get(&query(), &AtomicBool::new(false)).await;
        assert!(matches!(second, LyricsOutcome::Won { from_cache: true, .. }), "got {second:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Negative: an empty provider answer is cached for 24 h.
        let db2 = temp_database().await;
        let (empty, empty_calls) = fake("lrclib", 0, vec![]);
        let svc2 = service(db2, vec![empty]);
        let first = svc2.get(&query(), &AtomicBool::new(false)).await;
        assert!(matches!(first, LyricsOutcome::NoLyrics { from_cache: false }));
        svc2.await_background().await;
        let second = svc2.get(&query(), &AtomicBool::new(false)).await;
        assert!(matches!(second, LyricsOutcome::NoLyrics { from_cache: true }));
        assert_eq!(empty_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn custom_lrc_override_wins_over_providers() {
        let dir = std::env::temp_dir().join(format!("infi-g-custom-lyr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(
            dir.join("Rick Astley - Never Gonna Give You Up.lrc"),
            "[00:01.00]custom line one\n[00:02.00]custom line two\n[00:03.00]custom line three\n[00:04.00]custom line four\n",
        )
        .expect("custom lrc");
        let db = temp_database().await;
        let (provider, calls) = fake("lrclib", 0, vec![good_candidate("lrclib", "network")]);
        let svc = service(db, vec![provider])
            .with_custom_lyrics_dir(dir.clone());
        let outcome = svc.get(&query(), &AtomicBool::new(false)).await;
        match outcome {
            LyricsOutcome::Won { winner, .. } => {
                assert_eq!(winner.provenance.provider, "local");
                assert_eq!(winner.lines[0].text, "custom line one");
            }
            other => panic!("expected custom win, got {other:?}"),
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0, "providers must not be asked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn disabled_provider_is_never_asked() {
        let db = temp_database().await;
        let (provider, calls) = fake("lrclib", 0, vec![good_candidate("lrclib", "x")]);
        let mut disabled = HashSet::new();
        disabled.insert("lrclib".to_owned());
        let svc = service(db, vec![provider]).with_disabled_providers(disabled);
        let outcome = svc.get(&query(), &AtomicBool::new(false)).await;
        assert!(matches!(outcome, LyricsOutcome::NoLyrics { .. }));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        svc.await_background().await;
    }

    #[tokio::test]
    async fn lrclib_adapter_makes_one_request_and_rate_limit_skips() {
        // One scripted LRCLIB search answer.
        let mut lines = String::new();
        for index in 0..10 {
            let start = 10 + index * 20;
            lines.push_str(&format!("[00:{start:02}.00]<00:{start:02}.00>word{index} \n"));
        }
        let body = serde_json::to_string(&serde_json::json!([{
            "trackName": "Never Gonna Give You Up",
            "artistName": "Rick Astley",
            "albumName": "Whenever You Need Somebody",
            "duration": 213,
            "instrumental": false,
            "plainLyrics": "",
            "syncedLyrics": lines,
        }])).expect("body json");
        let server = serve(body.into_bytes(), vec![Step::Send { limit: None }]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let svc = service(db, vec![Arc::new(LrclibProvider::with_base_url(base))]);
        let outcome = svc.get(&query(), &AtomicBool::new(false)).await;
        assert!(matches!(outcome, LyricsOutcome::Won { .. }), "got {outcome:?}");
        svc.await_background().await;
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1, "exactly one request");

        // Rate limit: 429s are honoured and the provider is skipped after.
        let limited = serve(vec![], vec![Step::Refuse(429)]);
        let base = limited.url.trim_end_matches("/audio").to_owned();
        let db2 = temp_database().await;
        let svc2 = service(db2, vec![Arc::new(LrclibProvider::with_base_url(base))]);
        let first = svc2.get(&query(), &AtomicBool::new(false)).await;
        assert!(matches!(first, LyricsOutcome::NoLyrics { .. }));
        svc2.await_background().await;
        let mut other = query();
        other.track_id = "yt:another-track".to_owned();
        let second = svc2.get(&other, &AtomicBool::new(false)).await;
        assert!(matches!(second, LyricsOutcome::NoLyrics { .. }));
        assert_eq!(
            limited.ranges.lock().expect("ranges").len(),
            1,
            "a rate-limited provider must not be asked again within the window"
        );
    }

    #[test]
    fn fanout_log_line_carries_no_lyric_text_or_urls() {
        let candidate = good_candidate("lrclib", "SECRET-LINE-TEXT");
        let (selection, scored) = select(&query(), &[candidate]);
        let winner = match &selection {
            Selection::Won { winner, .. } => Some(winner.clone()),
            _ => None,
        };
        let runs = vec![ProviderRun {
            provider: "lrclib".to_owned(),
            status: "ok".to_owned(),
            latency_ms: 42,
        }];
        let line = format_fanout_log(&query(), &runs, winner.as_ref(), None, &scored, &selection);
        assert!(line.contains("track=yt:test-track"), "{line}");
        assert!(line.contains("winner=lrclib"), "{line}");
        assert!(!line.contains("SECRET-LINE-TEXT"), "lyric text leaked: {line}");
        assert!(!line.contains("http"), "a URL leaked: {line}");
    }
}
