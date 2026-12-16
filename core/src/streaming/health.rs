//! Resolver health check (DECISION #19).
//!
//! Once a day the app asks every production source for one fixed track,
//! directly, and writes one structured line per source plus a summary to the
//! existing log files under the `health` category. The check never fails
//! startup, never touches `stream_cache`, and sends nothing off the machine
//! beyond the requests playback already makes.
//!
//! The scheduler here is deliberately thin: a plain schedule value with an
//! injected clock, jitter and online flag, so the rules (first run 30–120 s,
//! then daily, one retry after an hour, at most three attempts a day) are
//! testable without sleeping. Wiring it into an application runtime is M7.

use std::sync::Arc;
use std::time::Instant;

use chrono::{NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::logging::{LogLevel, LogWriter};
use crate::streaming::resolve::{is_missing_format, now_unix, ResolveChain, StreamSource};

/// The log category every health line uses.
pub const HEALTH_TARGET: &str = "health";

/// Stable, widely available tracks, one per run, rotating by UTC day so a
/// single track's removal cannot blind the check. The ids and why they were
/// chosen are recorded in `docs/API_DECISIONS.md`.
pub const TRACKS: [&str; 3] = ["dQw4w9WgXcQ", "kJQP7kiw5Fk", "9bZkp7q19f0"];

/// A nonexistent id. The full chain must classify it as Permanent; anything
/// else is classification drift.
pub const CANARY: &str = "aaaaaaaaaaa";

/// A yt-dlp build older than this is reported as stale (same bound as the
/// discovery warning, DECISION #15).
pub const STALE_AFTER_DAYS: i64 = 60;

pub const FIRST_DELAY_MIN_SECS: i64 = 30;
pub const FIRST_DELAY_MAX_SECS: i64 = 120;
pub const DAY_SECS: i64 = 24 * 60 * 60;
pub const RETRY_DELAY_SECS: i64 = 60 * 60;
pub const MAX_ATTEMPTS_PER_DAY: u32 = 3;
pub const DAILY_JITTER_MAX_SECS: i64 = 60 * 60;

/// Per-source outcome as it appears in the report and the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceResult {
    Ok,
    Transient,
    Permanent,
    Skipped,
}

impl SourceResult {
    pub const fn as_str(self) -> &'static str {
        match self {
            SourceResult::Ok => "ok",
            SourceResult::Transient => "transient",
            SourceResult::Permanent => "permanent",
            SourceResult::Skipped => "skipped",
        }
    }

    pub const fn failed(self) -> bool {
        matches!(self, SourceResult::Transient | SourceResult::Permanent)
    }
}

/// One source's result. Plain data with no lifetimes, so the UI (M7) can read
/// it later without a redesign.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceHealth {
    pub client: String,
    pub result: SourceResult,
    /// The #7 class when the source failed (`transient`, `permanent`, `auth`,
    /// `not_found`); `None` when it resolved or was skipped.
    pub classification: Option<String>,
    pub latency_ms: u64,
    /// `mp4/aac` or `webm/opus` when the source resolved.
    pub format: Option<String>,
}

/// yt-dlp presence and age, gathered without assuming the tool exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YtdlpHealth {
    pub present: bool,
    pub version: Option<String>,
    pub age_days: Option<i64>,
    pub stale: bool,
}

/// The overall verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverallState {
    Ok,
    Degraded,
    Down,
}

impl OverallState {
    pub const fn as_str(self) -> &'static str {
        match self {
            OverallState::Ok => "ok",
            OverallState::Degraded => "degraded",
            OverallState::Down => "down",
        }
    }
}

/// The whole report: what [`run_once`] returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthReport {
    pub checked_at_unix: i64,
    pub overall: OverallState,
    /// One entry per asked source, plus a `yt_dlp` skipped entry when the
    /// sidecar is not installed.
    pub sources: Vec<SourceHealth>,
    /// The canary through the full chain; it must classify as Permanent.
    pub canary: SourceHealth,
    /// `true` when the canary did not classify as Permanent: the message-text
    /// classification has drifted (failure mode 3).
    pub canary_drift: bool,
    pub ytdlp: YtdlpHealth,
}

impl HealthReport {
    /// True when at least one asked source failed, or the canary drifted.
    pub fn degraded(&self) -> bool {
        self.overall != OverallState::Ok || self.canary_drift
    }
}

/// Run the check once.
///
/// Every source is asked for the same fixed track, directly (not through the
/// chain's early exit), and the canary is resolved through the full chain with
/// no cache. The stream cache is neither read nor written, by construction:
/// this function has no cache parameter, and [`ResolveChain::classify_without_cache`]
/// takes none either.
pub async fn run_once(
    sources: &[Arc<dyn StreamSource>],
    tracks: &[&str],
    canary: &str,
    now_unix: i64,
    ytdlp: YtdlpHealth,
) -> HealthReport {
    let track = pick_track(tracks, now_unix);

    let mut results = Vec::with_capacity(sources.len() + 1);
    for source in sources {
        results.push(probe_source(source.as_ref(), track).await);
    }

    // The optional sidecar is not in the source list when it is absent; name
    // it anyway so the log always answers "present or skipped".
    if !ytdlp.present {
        results.push(SourceHealth {
            client: "yt_dlp".to_owned(),
            result: SourceResult::Skipped,
            classification: None,
            latency_ms: 0,
            format: None,
        });
    }

    let canary_health = probe_canary(sources, canary, now_unix).await;
    let canary_drift = canary_health.result != SourceResult::Permanent;

    let asked: Vec<&SourceHealth> = results
        .iter()
        .filter(|source| source.result != SourceResult::Skipped)
        .collect();
    let failed = asked.iter().filter(|source| source.result.failed()).count();
    let overall = if asked.is_empty() || failed == asked.len() {
        OverallState::Down
    } else if failed > 0 {
        OverallState::Degraded
    } else {
        OverallState::Ok
    };

    HealthReport {
        checked_at_unix: now_unix,
        overall,
        sources: results,
        canary: canary_health,
        canary_drift,
        ytdlp,
    }
}

/// One track per run, rotating by UTC day over the fixed set.
pub(crate) fn pick_track<'a>(tracks: &'a [&'a str], now_unix: i64) -> &'a str {
    let day = now_unix.div_euclid(DAY_SECS);
    tracks[(day.rem_euclid(tracks.len() as i64)) as usize]
}

/// Ask one source for one track, mirroring what the chain does per client: an
/// AAC pass, then the Opus pass only when the first reports a missing format.
async fn probe_source(source: &dyn StreamSource, track: &str) -> SourceHealth {
    let started = Instant::now();
    match source.resolve(track).await {
        Ok(url) => finish(source, started, Ok(url)),
        Err(error) if is_missing_format(&error) => match source.resolve_opus(track).await {
            Ok(url) => finish(source, started, Ok(url)),
            Err(error) => finish(source, started, Err(error)),
        },
        Err(error) => finish(source, started, Err(error)),
    }
}

fn finish(
    source: &dyn StreamSource,
    started: Instant,
    outcome: Result<String, AppError>,
) -> SourceHealth {
    let latency_ms = started.elapsed().as_millis() as u64;
    match outcome {
        Ok(url) => SourceHealth {
            client: source.client().as_str().to_owned(),
            result: SourceResult::Ok,
            classification: None,
            latency_ms,
            format: format_of(&url),
        },
        Err(error) => {
            let (result, classification) = classify(&error);
            SourceHealth {
                client: source.client().as_str().to_owned(),
                result,
                classification: Some(classification.to_owned()),
                latency_ms,
                format: None,
            }
        }
    }
}

/// The canary goes through the full chain, in source order and with the same
/// classification as playback — but with no cache, so a wrong answer cannot
/// write a row. Only a Permanent result is expected.
async fn probe_canary(
    sources: &[Arc<dyn StreamSource>],
    canary: &str,
    now_unix: i64,
) -> SourceHealth {
    let started = Instant::now();
    let chain = ResolveChain::new(sources.to_vec());
    let outcome = chain.classify_without_cache(canary, now_unix).await;
    let latency_ms = started.elapsed().as_millis() as u64;

    match outcome {
        Ok(url) => SourceHealth {
            client: "chain".to_owned(),
            result: SourceResult::Ok,
            classification: None,
            latency_ms,
            format: format_of(&url.url),
        },
        Err(error) => {
            let (result, classification) = classify(&error);
            SourceHealth {
                client: "chain".to_owned(),
                result,
                classification: Some(classification.to_owned()),
                latency_ms,
                format: None,
            }
        }
    }
}

fn classify(error: &AppError) -> (SourceResult, &'static str) {
    match error {
        AppError::Transient { .. } => (SourceResult::Transient, "transient"),
        AppError::Permanent { .. } => (SourceResult::Permanent, "permanent"),
        AppError::Auth { .. } => (SourceResult::Permanent, "auth"),
        AppError::NotFound { .. } => (SourceResult::Permanent, "not_found"),
    }
}

/// AAC/MP4 or Opus/WebM from a resolved URL. Unknown is `None`.
pub fn format_of(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if lower.contains("mime=audio%2fmp4") || lower.contains("mime=audio/mp4") || lower.contains(".m4a")
    {
        Some("mp4/aac".to_owned())
    } else if lower.contains("mime=audio%2fwebm")
        || lower.contains("mime=audio/webm")
        || lower.contains(".webm")
    {
        Some("webm/opus".to_owned())
    } else {
        None
    }
}

/// Build the yt-dlp section of the report from discovery. `now_unix` is
/// injected so the age is testable.
pub fn ytdlp_health(present: bool, version: Option<&str>, now_unix: i64) -> YtdlpHealth {
    let age_days = version.and_then(|version| version_age_days_at(version, now_unix));
    YtdlpHealth {
        present,
        version: version.map(str::to_owned),
        age_days,
        stale: age_days.is_some_and(|days| days > STALE_AFTER_DAYS),
    }
}

/// Age of a `YYYY.MM.DD` version at `now_unix`, or `None` when the string is
/// not a date (a custom build, for example).
pub fn version_age_days_at(version: &str, now_unix: i64) -> Option<i64> {
    let date = NaiveDate::parse_from_str(version.get(..10)?, "%Y.%m.%d").ok()?;
    let today = Utc.timestamp_opt(now_unix, 0).single()?.date_naive();
    Some((today - date).num_days())
}

/// Write the report to the existing log files under the `health` category.
///
/// Failures and drift are `WARN`, so the release default level (`Warn`) still
/// records the first sign of trouble; healthy lines are `INFO`.
pub fn log_report(writer: &LogWriter, report: &HealthReport) {
    for source in &report.sources {
        let level = if source.result.failed() {
            LogLevel::Warn
        } else {
            LogLevel::Info
        };
        writer.write(
            level,
            HEALTH_TARGET,
            &format!(
                "source client={} result={} classification={} latency_ms={} format={}",
                source.client,
                source.result.as_str(),
                source.classification.as_deref().unwrap_or("-"),
                source.latency_ms,
                source.format.as_deref().unwrap_or("-"),
            ),
        );
    }

    let summary_level = if report.overall == OverallState::Ok && !report.canary_drift {
        LogLevel::Info
    } else {
        LogLevel::Warn
    };
    writer.write(
        summary_level,
        HEALTH_TARGET,
        &format!(
            "summary overall={} sources={} canary={} canary_drift={}",
            report.overall.as_str(),
            report.sources.len(),
            report.canary.result.as_str(),
            report.canary_drift,
        ),
    );

    if report.canary_drift {
        writer.write(
            LogLevel::Warn,
            HEALTH_TARGET,
            &format!(
                "classification drift expected=permanent actual={} classification={}",
                report.canary.result.as_str(),
                report.canary.classification.as_deref().unwrap_or("-"),
            ),
        );
    }

    let age = report
        .ytdlp
        .age_days
        .map(|days| days.to_string())
        .unwrap_or_else(|| "unknown".to_owned());
    writer.write(
        LogLevel::Info,
        HEALTH_TARGET,
        &format!(
            "yt-dlp present={} version={} age_days={} stale={}",
            report.ytdlp.present,
            report.ytdlp.version.as_deref().unwrap_or("-"),
            age,
            report.ytdlp.stale,
        ),
    );
    if report.ytdlp.stale {
        writer.write(
            LogLevel::Warn,
            HEALTH_TARGET,
            &format!("yt-dlp is older than {STALE_AFTER_DAYS} days; the user must update it themselves"),
        );
    }
}

/// The schedule rules, with no clock of its own.
///
/// `jitter_secs` is injected (tests pass 0). Production passes a random value;
/// the first run lands 30–120 s after the scheduler starts, and each daily run
/// carries up to an hour of jitter so a fleet of clients does not synchronise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthSchedule {
    pub next_run_unix: i64,
    pub retry_at_unix: Option<i64>,
    pub attempts_today: u32,
    pub day: i64,
}

impl HealthSchedule {
    pub fn new(start_unix: i64, jitter_secs: i64) -> Self {
        let spread = FIRST_DELAY_MAX_SECS - FIRST_DELAY_MIN_SECS + 1;
        let delay = FIRST_DELAY_MIN_SECS + jitter_secs.rem_euclid(spread);
        Self {
            next_run_unix: start_unix + delay,
            retry_at_unix: None,
            attempts_today: 0,
            day: start_unix.div_euclid(DAY_SECS),
        }
    }

    /// Whether a run is due, and the host is online. Offline ticks are skipped
    /// silently: they consume no attempt.
    pub fn should_run(&self, now_unix: i64, online: bool) -> bool {
        if !online {
            return false;
        }
        match self.retry_at_unix {
            Some(at) => now_unix >= at,
            None => now_unix >= self.next_run_unix,
        }
    }

    /// Record the outcome of a run and compute the next one.
    ///
    /// A failing run is retried once after an hour; after that it waits for the
    /// next day, so a healthy day costs one request and a bad one at most two —
    /// the hard cap of three only guards against a caller recording extra runs.
    /// Returns `false` when the cap refused the run.
    pub fn record(&mut self, now_unix: i64, failed: bool, jitter_secs: i64) -> bool {
        let day = now_unix.div_euclid(DAY_SECS);
        if day != self.day {
            self.day = day;
            self.attempts_today = 0;
        }
        if self.attempts_today >= MAX_ATTEMPTS_PER_DAY {
            self.retry_at_unix = None;
            self.next_run_unix =
                (day + 1) * DAY_SECS + jitter_secs.rem_euclid(DAILY_JITTER_MAX_SECS + 1);
            return false;
        }

        self.attempts_today += 1;
        if failed && self.attempts_today == 1 {
            self.retry_at_unix = Some(now_unix + RETRY_DELAY_SECS);
        } else {
            self.retry_at_unix = None;
            let jitter = jitter_secs.rem_euclid(DAILY_JITTER_MAX_SECS + 1);
            self.next_run_unix = now_unix + DAY_SECS + jitter;
        }
        true
    }
}

/// Start the scheduler on the current runtime and return at once.
///
/// Each run is a separate task, so a panicking source is caught as a join
/// error and only logged; it cannot take the scheduler or startup down. The
/// `online` probe is injected so "skip silently when offline" is testable and
/// M7 supplies the platform's connectivity state.
#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
pub fn spawn_scheduler(
    sources: Arc<Vec<Arc<dyn StreamSource>>>,
    writer: Arc<LogWriter>,
    schedule: HealthSchedule,
    ytdlp: YtdlpHealth,
    jitter_secs: i64,
    tick_secs: u64,
    online: Arc<dyn Fn() -> bool + Send + Sync>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut schedule = schedule;
        loop {
            let now = now_unix();
            if schedule.should_run(now, online()) {
                let run_sources = Arc::clone(&sources);
                let run_ytdlp = ytdlp.clone();
                let owner = tokio::spawn(async move {
                    run_once(
                        run_sources.as_slice(),
                        &TRACKS,
                        CANARY,
                        now,
                        run_ytdlp,
                    )
                    .await
                });
                match owner.await {
                    Ok(report) => {
                        log_report(&writer, &report);
                        schedule.record(now, report.degraded(), jitter_secs);
                    }
                    Err(error) => {
                        writer.write(
                            LogLevel::Warn,
                            HEALTH_TARGET,
                            &format!("health run failed: {error}"),
                        );
                        schedule.record(now, true, jitter_secs);
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(tick_secs)).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorSource;
    use crate::streaming::resolve::{no_aac_format, no_opus_format, BoxFuture, Client};
    use crate::db::Database;
    use crate::streaming::StreamCache;
    use crate::test_support::temp_database;
    use std::collections::{HashMap, VecDeque};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    /// A source with canned outcomes per track and a call counter.
    struct Scripted {
        client: Client,
        outcomes: Mutex<HashMap<String, VecDeque<Result<String, AppError>>>>,
        opus: Mutex<HashMap<String, VecDeque<Result<String, AppError>>>>,
        calls: AtomicU32,
        opus_calls: AtomicU32,
    }

    impl Scripted {
        fn new(client: Client) -> Arc<Self> {
            Arc::new(Self {
                client,
                outcomes: Mutex::new(HashMap::new()),
                opus: Mutex::new(HashMap::new()),
                calls: AtomicU32::new(0),
                opus_calls: AtomicU32::new(0),
            })
        }

        fn with(self: &Arc<Self>, track: &str, outcome: Result<String, AppError>) -> Arc<Self> {
            self.outcomes
                .lock()
                .expect("lock")
                .entry(track.to_owned())
                .or_default()
                .push_back(outcome);
            Arc::clone(self)
        }

        fn with_opus(
            self: &Arc<Self>,
            track: &str,
            outcome: Result<String, AppError>,
        ) -> Arc<Self> {
            self.opus
                .lock()
                .expect("lock")
                .entry(track.to_owned())
                .or_default()
                .push_back(outcome);
            Arc::clone(self)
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

        fn resolve<'a>(&'a self, track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                self.outcomes
                    .lock()
                    .expect("lock")
                    .get_mut(track_id)
                    .and_then(|queue| queue.pop_front())
                    .unwrap_or_else(|| {
                        Err(AppError::transient(
                            ErrorSource::Streaming,
                            format!("unscripted track {track_id}"),
                        ))
                    })
            })
        }

        fn resolve_opus<'a>(&'a self, track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>> {
            Box::pin(async move {
                self.opus_calls.fetch_add(1, Ordering::SeqCst);
                self.opus
                    .lock()
                    .expect("lock")
                    .get_mut(track_id)
                    .and_then(|queue| queue.pop_front())
                    .unwrap_or_else(|| Err(no_opus_format(track_id, "no Opus scripted")))
            })
        }
    }

    /// A source that panics: proves the per-run task boundary catches it.
    struct Panicking;

    impl StreamSource for Panicking {
        fn client(&self) -> Client {
            Client::WebRemix
        }

        fn resolve<'a>(&'a self, _track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>> {
            Box::pin(async move { panic!("scripted panic") })
        }
    }

    const TRACK: &str = "track";

    fn ok(url: &str) -> Result<String, AppError> {
        Ok(url.to_owned())
    }

    fn transient(message: &str) -> Result<String, AppError> {
        Err(AppError::transient(ErrorSource::Streaming, message))
    }

    fn permanent(message: &str) -> Result<String, AppError> {
        Err(AppError::permanent(ErrorSource::Streaming, message, None))
    }

    fn ytdlp_absent() -> YtdlpHealth {
        YtdlpHealth {
            present: false,
            version: None,
            age_days: None,
            stale: false,
        }
    }

    fn tracks() -> Vec<&'static str> {
        vec![TRACK]
    }

    /// A source that resolves the fixed track and returns Permanent for the
    /// canary, which is what a real source does for a nonexistent video.
    fn healthy(client: Client) -> Arc<Scripted> {
        Scripted::new(client)
            .with(TRACK, ok("https://x/audio.m4a"))
            .with(CANARY, permanent("no such video"))
    }

    fn asked(report: &HealthReport) -> &[SourceHealth] {
        let end = report
            .sources
            .iter()
            .position(|source| source.result == SourceResult::Skipped)
            .unwrap_or(report.sources.len());
        &report.sources[..end]
    }

    #[tokio::test]
    async fn all_sources_ok_reports_ok_and_one_request_each() {
        let web = healthy(Client::WebRemix);
        let android = healthy(Client::AndroidVr);
        let sources: Vec<Arc<dyn StreamSource>> = vec![web.clone(), android.clone()];
        let report = run_once(&sources, &tracks(), CANARY, 0, ytdlp_absent()).await;

        assert_eq!(report.overall, OverallState::Ok);
        assert_eq!(asked(&report).len(), 2);
        assert!(asked(&report).iter().all(|s| s.result == SourceResult::Ok));
        assert_eq!(
            report.sources.last().map(|s| s.result),
            Some(SourceResult::Skipped),
            "absent yt-dlp is named as skipped"
        );
        assert_eq!(web.calls(), 2, "one track plus the canary");
        assert_eq!(android.calls(), 1, "the canary stops at the first source");
        assert!(!report.degraded());
        assert!(!report.canary_drift);
        assert_eq!(report.sources[0].format.as_deref(), Some("mp4/aac"));
    }

    #[tokio::test]
    async fn a_source_without_aac_is_asked_for_opus_once() {
        let web = Scripted::new(Client::WebRemix)
            .with(TRACK, Err(no_aac_format(TRACK, "only Opus")))
            .with_opus(TRACK, ok("https://x/audio.webm"))
            .with(CANARY, permanent("no such video"));
        let sources: Vec<Arc<dyn StreamSource>> = vec![web.clone()];
        let report = run_once(&sources, &tracks(), CANARY, 0, ytdlp_absent()).await;

        assert_eq!(report.sources[0].result, SourceResult::Ok);
        assert_eq!(report.sources[0].format.as_deref(), Some("webm/opus"));
        assert_eq!(web.calls(), 2, "one track plus the canary");
        assert_eq!(web.opus_calls(), 1, "the canary failed before its Opus pass");
    }

    #[tokio::test]
    async fn one_transient_source_degrades_the_report() {
        let web = healthy(Client::WebRemix);
        let android = Scripted::new(Client::AndroidVr)
            .with(TRACK, transient("503"))
            .with(CANARY, permanent("no such video"));
        let sources: Vec<Arc<dyn StreamSource>> = vec![web, android];
        let report = run_once(&sources, &tracks(), CANARY, 0, ytdlp_absent()).await;

        assert_eq!(report.overall, OverallState::Degraded);
        assert_eq!(report.sources[1].result, SourceResult::Transient);
        assert_eq!(
            report.sources[1].classification.as_deref(),
            Some("transient")
        );
        assert!(!report.canary_drift);
    }

    #[tokio::test]
    async fn one_permanent_source_degrades_and_names_the_class() {
        let web = healthy(Client::WebRemix);
        let android = Scripted::new(Client::AndroidVr)
            .with(TRACK, permanent("removed"))
            .with(CANARY, permanent("no such video"));
        let sources: Vec<Arc<dyn StreamSource>> = vec![web, android];
        let report = run_once(&sources, &tracks(), CANARY, 0, ytdlp_absent()).await;

        assert_eq!(report.overall, OverallState::Degraded);
        assert_eq!(report.sources[1].result, SourceResult::Permanent);
        assert_eq!(
            report.sources[1].classification.as_deref(),
            Some("permanent")
        );
        assert!(!report.canary_drift);
    }

    #[tokio::test]
    async fn all_sources_down_reports_down() {
        let web = Scripted::new(Client::WebRemix)
            .with(TRACK, transient("timeout"))
            .with(CANARY, transient("timeout"));
        let android = Scripted::new(Client::AndroidVr)
            .with(TRACK, transient("timeout"))
            .with(CANARY, transient("timeout"));
        let sources: Vec<Arc<dyn StreamSource>> = vec![web, android];
        let report = run_once(&sources, &tracks(), CANARY, 0, ytdlp_absent()).await;

        assert_eq!(report.overall, OverallState::Down);
        assert!(report.degraded());
        assert!(
            report.canary_drift,
            "a canary that cannot be classified Permanent is drift"
        );
    }

    #[tokio::test]
    async fn a_canary_that_resolves_is_drift() {
        let web = Scripted::new(Client::WebRemix)
            .with(TRACK, ok("https://x/a.m4a"))
            .with(CANARY, ok("https://x/ghost.m4a"));
        let sources: Vec<Arc<dyn StreamSource>> = vec![web];
        let report = run_once(&sources, &tracks(), CANARY, 0, ytdlp_absent()).await;

        assert!(report.canary_drift);
        assert_eq!(report.canary.result, SourceResult::Ok);
        assert!(report.degraded());
    }

    #[tokio::test]
    async fn a_canary_that_is_permanent_is_not_drift() {
        let web = healthy(Client::WebRemix);
        let sources: Vec<Arc<dyn StreamSource>> = vec![web];
        let report = run_once(&sources, &tracks(), CANARY, 0, ytdlp_absent()).await;

        assert!(!report.canary_drift);
        assert_eq!(report.canary.result, SourceResult::Permanent);
    }

    #[tokio::test]
    async fn an_empty_source_list_is_down_not_ok() {
        let sources: Vec<Arc<dyn StreamSource>> = vec![];
        let report = run_once(&sources, &tracks(), CANARY, 0, ytdlp_absent()).await;
        assert_eq!(report.overall, OverallState::Down);
        assert_eq!(report.canary.result, SourceResult::Permanent);
        assert!(!report.canary_drift);
    }

    #[test]
    fn the_track_rotates_by_utc_day() {
        assert_eq!(pick_track(&TRACKS, 0), TRACKS[0]);
        assert_eq!(pick_track(&TRACKS, DAY_SECS), TRACKS[1]);
        assert_eq!(pick_track(&TRACKS, 2 * DAY_SECS), TRACKS[2]);
        assert_eq!(pick_track(&TRACKS, 3 * DAY_SECS), TRACKS[0]);
        assert_eq!(pick_track(&TRACKS, -DAY_SECS), TRACKS[2]);
    }

    #[test]
    fn ytdlp_absent_present_and_stale() {
        // 2026-09-01, nine days after the fresh build below.
        let now = Utc
            .from_utc_datetime(
                &NaiveDate::from_ymd_opt(2026, 9, 1)
                    .expect("date")
                    .and_hms_opt(0, 0, 0)
                    .expect("time"),
            )
            .timestamp();
        assert!(!ytdlp_health(false, None, now).present);

        let fresh = ytdlp_health(true, Some("2026.08.23"), now);
        assert!(fresh.present && !fresh.stale);
        assert_eq!(fresh.age_days, Some(9));

        let old = ytdlp_health(true, Some("2024.01.01"), now);
        assert!(old.stale);
        assert_eq!(old.version.as_deref(), Some("2024.01.01"));

        let custom = ytdlp_health(true, Some("nightly"), now);
        assert_eq!(custom.age_days, None);
        assert!(!custom.stale);
    }

    #[test]
    fn the_first_run_waits_between_30_and_120_seconds() {
        let start = 1_000_000;
        assert_eq!(HealthSchedule::new(start, 0).next_run_unix, start + 30);
        assert_eq!(HealthSchedule::new(start, 89).next_run_unix, start + 119);
        assert_eq!(HealthSchedule::new(start, 90).next_run_unix, start + 120);
        assert_eq!(HealthSchedule::new(start, 1_000).next_run_unix, start + 120);
        assert!(!HealthSchedule::new(start, 0).should_run(start + 29, true));
        assert!(HealthSchedule::new(start, 0).should_run(start + 30, true));
    }

    #[test]
    fn offline_ticks_are_skipped_without_an_attempt() {
        let start = 1_000_000;
        let schedule = HealthSchedule::new(start, 0);
        assert!(!schedule.should_run(start + 1_000, false));
        assert_eq!(schedule.attempts_today, 0);
        assert!(schedule.should_run(start + 1_000, true));
    }

    #[test]
    fn a_failed_run_retries_once_after_an_hour_then_waits_for_the_day() {
        let now = 10 * DAY_SECS + 1_000;
        let mut schedule = HealthSchedule::new(now, 0);
        schedule.next_run_unix = now;
        assert!(schedule.record(now, true, 0));
        assert_eq!(schedule.attempts_today, 1);
        assert_eq!(schedule.retry_at_unix, Some(now + RETRY_DELAY_SECS));

        assert!(!schedule.should_run(now + RETRY_DELAY_SECS - 1, true));
        assert!(schedule.should_run(now + RETRY_DELAY_SECS, true));

        let retry = now + RETRY_DELAY_SECS;
        assert!(schedule.record(retry, true, 0));
        assert_eq!(schedule.attempts_today, 2);
        // One retry, then the next attempt waits for the next day.
        assert_eq!(schedule.retry_at_unix, None);
        assert_eq!(schedule.next_run_unix, retry + DAY_SECS);
        assert!(!schedule.should_run(retry + 60, true));
    }

    #[test]
    fn the_daily_cap_refuses_a_fourth_attempt() {
        let now = 10 * DAY_SECS + 1_000;
        let mut schedule = HealthSchedule::new(now, 0);
        schedule.next_run_unix = now;
        for _ in 0..MAX_ATTEMPTS_PER_DAY {
            assert!(schedule.record(now, true, 0));
        }
        assert!(!schedule.record(now + 10, true, 0), "the cap must refuse");
        assert_eq!(schedule.attempts_today, MAX_ATTEMPTS_PER_DAY);
    }

    #[test]
    fn a_new_day_resets_the_attempt_budget() {
        let day = 10 * DAY_SECS;
        let mut schedule = HealthSchedule::new(day + 1_000, 0);
        schedule.next_run_unix = day + 1_000;
        for _ in 0..MAX_ATTEMPTS_PER_DAY {
            schedule.record(day + 1_000, true, 0);
        }
        let next_day = day + DAY_SECS + 10;
        assert!(schedule.record(next_day, true, 0));
        assert_eq!(schedule.attempts_today, 1);
    }

    #[tokio::test]
    async fn the_stream_cache_is_never_touched() {
        let db = temp_database().await;
        let cache = StreamCache::new(db.clone());
        cache
            .put("yt:kept", "https://kept/audio", Client::WebRemix, 1_000)
            .await
            .expect("seed");
        let before = count_rows(&db).await;
        assert_eq!(before, 1);

        let web = healthy(Client::WebRemix);
        let sources: Vec<Arc<dyn StreamSource>> = vec![web];
        let report = run_once(&sources, &tracks(), CANARY, 0, ytdlp_absent()).await;
        assert_eq!(report.overall, OverallState::Ok);

        assert_eq!(count_rows(&db).await, before, "no row may be written");
        assert!(
            cache.get("yt:kept", 2_000).await.expect("get").is_some(),
            "the seeded row must survive"
        );
    }

    async fn count_rows(db: &Database) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM stream_cache")
            .fetch_one(db.reader())
            .await
            .expect("count")
    }

    #[tokio::test]
    async fn startup_is_not_blocked_and_a_panic_is_only_logged() {
        let sources: Arc<Vec<Arc<dyn StreamSource>>> = Arc::new(vec![Arc::new(Panicking)]);
        let start = now_unix() + 10 * DAY_SECS;
        let writer = test_writer("spawn");
        let handle = spawn_scheduler(
            sources,
            Arc::new(writer),
            HealthSchedule::new(start, 0),
            ytdlp_absent(),
            0,
            1,
            Arc::new(|| true),
        );
        assert!(!handle.is_finished(), "spawn_scheduler must return at once");
        handle.abort();

        let panicking: Arc<Vec<Arc<dyn StreamSource>>> = Arc::new(vec![Arc::new(Panicking)]);
        let joined = tokio::spawn(async move {
            run_once(&panicking, &TRACKS, CANARY, 0, ytdlp_absent()).await
        })
        .await;
        assert!(
            joined.is_err(),
            "the per-run task boundary must catch a panic"
        );
    }

    #[tokio::test]
    async fn log_report_writes_one_line_per_source_and_a_summary() {
        let writer = test_writer("report");
        let web = healthy(Client::WebRemix);
        let android = Scripted::new(Client::AndroidVr)
            .with(TRACK, transient("503"))
            .with(CANARY, permanent("no such video"));
        let sources: Vec<Arc<dyn StreamSource>> = vec![web, android];
        let report = run_once(&sources, &tracks(), CANARY, 0, ytdlp_absent()).await;

        log_report(&writer, &report);
        let text = std::fs::read_to_string(writer.log_dir().join(crate::logging::MAIN_LOG))
            .expect("log file");

        assert_eq!(text.matches("[health] source ").count(), report.sources.len());
        assert_eq!(text.matches("[health] summary ").count(), 1);
        assert!(text.contains("source client=android_vr result=transient"));
        assert!(text.contains("[WARN ] [health] source client=android_vr"));
        assert!(text.contains("summary overall=degraded"));
        assert!(text.contains("yt-dlp present=false"));
        assert!(!text.contains("classification drift"));
    }

    #[tokio::test]
    async fn drift_and_stale_ytdlp_are_warnings() {
        let writer = test_writer("warn");
        let web = Scripted::new(Client::WebRemix)
            .with(TRACK, ok("https://x/a.m4a"))
            .with(CANARY, ok("https://x/ghost.m4a"));
        let sources: Vec<Arc<dyn StreamSource>> = vec![web];
        let ytdlp = ytdlp_health(true, Some("2020.01.01"), 1_800_000_000);
        let report = run_once(&sources, &tracks(), CANARY, 1_800_000_000, ytdlp).await;

        log_report(&writer, &report);
        let text = std::fs::read_to_string(writer.log_dir().join(crate::logging::MAIN_LOG))
            .expect("log file");

        assert!(text.contains("[WARN ] [health] classification drift"));
        assert!(text.contains("stale=true"));
        assert!(text.contains("[WARN ] [health] yt-dlp is older than 60 days"));
    }

    fn test_writer(tag: &str) -> LogWriter {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!(
            "infi-g-health-{}-{nanos}-{tag}",
            std::process::id()
        ));
        LogWriter::with_limits(dir, 5 * 1024 * 1024, 5, LogLevel::Info).expect("writer")
    }
}
