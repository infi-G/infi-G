//! The metadata chain service (DECISION #29, B4.3): stage 1 asks
//! Deezer, iTunes and MusicBrainz at the same time under per-provider
//! limiters; the best-matching record anchors a precedence merge with
//! per-field provenance; stage 2 asks the Cover Art Archive only when
//! a MusicBrainz release id exists. Metadata never blocks or fails a
//! load or a play: provider failures leave fields empty and the rest
//! of the chain runs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::task::JoinSet;

use crate::db::Database;
use crate::lyrics::providers::{now_unix, ProviderError};
use crate::metadata::cache::{
    metadata_cache_get, metadata_cache_put, metadata_cache_put_negative, MetadataCacheLookup,
};
use crate::metadata::providers::{CoverArtProvider, MetadataProvider};
use crate::metadata::record::{
    artwork_provenance, contributors, match_query, merge_records, select_anchor,
    select_artwork_sizes, MetadataQuery, MetadataRecord, ProviderRecord,
};

/// Stage-1 per-provider timeout.
pub const PROVIDER_TIMEOUT: Duration = Duration::from_secs(4);
/// Stage-1 deadline.
pub const STAGE1_DEADLINE: Duration = Duration::from_secs(6);
/// Stage-2 (Cover Art Archive) timeout.
pub const CAA_TIMEOUT: Duration = Duration::from_secs(3);

/// Deezer: at least 0.1 s between requests.
pub const DEEZER_MIN_INTERVAL: Duration = Duration::from_millis(100);
/// iTunes: at least 3 s between requests (our conservative spacing).
pub const ITUNES_MIN_INTERVAL: Duration = Duration::from_secs(3);
/// MusicBrainz: at least 1.1 s between requests (their 1 req/s policy).
pub const MUSICBRAINZ_MIN_INTERVAL: Duration = Duration::from_millis(1_100);

/// One provider's part in a chain run, for the log line.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderRun {
    pub provider: String,
    pub status: String,
    pub latency_ms: u128,
}

/// Spacing between requests to the same provider. Acquiring reserves
/// the next slot, so concurrent callers are spaced correctly.
pub struct RateLimiter {
    intervals: HashMap<String, Duration>,
    last_start: Mutex<HashMap<String, Instant>>,
}

impl RateLimiter {
    pub fn production() -> Self {
        let mut intervals = HashMap::new();
        intervals.insert("deezer".to_owned(), DEEZER_MIN_INTERVAL);
        intervals.insert("itunes".to_owned(), ITUNES_MIN_INTERVAL);
        intervals.insert("musicbrainz".to_owned(), MUSICBRAINZ_MIN_INTERVAL);
        Self::with_intervals(intervals)
    }

    pub fn with_intervals(intervals: HashMap<String, Duration>) -> Self {
        Self {
            intervals,
            last_start: Mutex::new(HashMap::new()),
        }
    }

    /// Wait until this provider may be asked again, then reserve the slot.
    pub async fn acquire(&self, provider: &str) {
        let Some(interval) = self.intervals.get(provider).copied() else {
            return;
        };
        let wait = {
            let mut held = self.last_start.lock().expect("limiter lock");
            let now = Instant::now();
            let earliest = held
                .get(provider)
                .map(|last| *last + interval)
                .filter(|slot| *slot > now);
            match earliest {
                Some(slot) => {
                    held.insert(provider.to_owned(), slot);
                    slot - now
                }
                None => {
                    held.insert(provider.to_owned(), now);
                    Duration::ZERO
                }
            }
        };
        if wait > Duration::ZERO {
            tokio::time::sleep(wait).await;
        }
    }
}

struct CompletedFetch {
    run: ProviderRun,
    records: Vec<ProviderRecord>,
    retry_after_secs: Option<u64>,
}

/// The metadata chain over the `metadata_cache`.
pub struct MetadataService {
    db: Database,
    providers: Vec<Arc<dyn MetadataProvider>>,
    cover_art: Option<Arc<dyn CoverArtProvider>>,
    limiter: Arc<RateLimiter>,
    skip_until: Arc<Mutex<HashMap<String, i64>>>,
    provider_timeout: Duration,
    stage1_deadline: Duration,
    caa_timeout: Duration,
    background: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
impl MetadataService {
    pub fn new(
        db: Database,
        providers: Vec<Arc<dyn MetadataProvider>>,
        cover_art: Option<Arc<dyn CoverArtProvider>>,
    ) -> Self {
        Self {
            db,
            providers,
            cover_art,
            limiter: Arc::new(RateLimiter::production()),
            skip_until: Arc::new(Mutex::new(HashMap::new())),
            provider_timeout: PROVIDER_TIMEOUT,
            stage1_deadline: STAGE1_DEADLINE,
            caa_timeout: CAA_TIMEOUT,
            background: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Test/advanced wiring: replace the limiter (tests pin tiny
    /// intervals) and the stage timings.
    pub fn with_limiter(mut self, limiter: RateLimiter) -> Self {
        self.limiter = Arc::new(limiter);
        self
    }

    pub fn with_timeouts(
        mut self,
        provider_timeout: Duration,
        stage1_deadline: Duration,
        caa_timeout: Duration,
    ) -> Self {
        self.provider_timeout = provider_timeout;
        self.stage1_deadline = stage1_deadline;
        self.caa_timeout = caa_timeout;
        self
    }

    fn track_background(&self, handle: tokio::task::JoinHandle<()>) {
        self.background.lock().expect("background lock").push(handle);
    }

    /// Join background writes/revalidations spawned so far.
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

    /// The merged record for `query`: cache first (a stale entry is
    /// returned at once and revalidated in the background), otherwise
    /// the stage-1/stage-2 chain. Never errors for the caller: a total
    /// failure is an empty record (and a negative cache entry).
    pub async fn get(&self, query: &MetadataQuery) -> MetadataRecord {
        let now = now_unix();
        match metadata_cache_get(&self.db, &query.track_id, now, false)
            .await
            .unwrap_or(MetadataCacheLookup::Miss)
        {
            MetadataCacheLookup::Hit(entry) => entry.record,
            MetadataCacheLookup::StaleHit(entry) => {
                let record = entry.record.clone();
                self.spawn_revalidation(query.clone());
                record
            }
            MetadataCacheLookup::Negative { .. } => MetadataRecord::empty(),
            MetadataCacheLookup::Miss => {
                let (record, negative) = self.run_chain(query).await;
                let db = self.db.clone();
                let track_id = query.track_id.clone();
                if negative {
                    self.track_background(tokio::spawn(async move {
                        let _ = metadata_cache_put_negative(&db, &track_id, now).await;
                    }));
                } else {
                    let stored = record.clone();
                    self.track_background(tokio::spawn(async move {
                        let _ = metadata_cache_put(&db, &track_id, &stored, now).await;
                    }));
                }
                record
            }
        }
    }

    /// Run stage 1 + merge + stage 2. Returns (record, is_negative).
    async fn run_chain(&self, query: &MetadataQuery) -> (MetadataRecord, bool) {
        let (records, runs) = self.run_stage1(query).await;
        let matching: Vec<(usize, crate::metadata::record::MatchKind)> = records
            .iter()
            .enumerate()
            .filter_map(|(index, record)| {
                match_query(query, record).map(|kind| (index, kind))
            })
            .collect();

        if matching.is_empty() {
            tracing::info!(target: "metadata", "{}", format_metadata_log(query, &runs, None, 0));
            return (MetadataRecord::empty(), true);
        }

        let Some(anchor) = select_anchor(&records, &matching) else {
            return (MetadataRecord::empty(), true);
        };
        let anchor_provider = anchor.provider.clone();
        let chosen = contributors(&records, &matching, anchor);
        let mut merged = merge_records(&chosen);

        // Stage 2: Cover Art Archive, only with a MusicBrainz release id.
        if let (Some(cover_art), Some(ids)) = (&self.cover_art, &merged.fields.musicbrainz) {
            if let Some(release_mbid) = &ids.release {
                let fetched = tokio::time::timeout(
                    self.caa_timeout,
                    cover_art.fetch_artwork(release_mbid),
                )
                .await;
                if let Ok(Ok(entries)) = fetched {
                    let mut all = merged.fields.artwork.clone();
                    all.extend(entries);
                    merged.fields.artwork = select_artwork_sizes(&all);
                    merged.provenance.artwork = artwork_provenance(&merged.fields.artwork);
                }
            }
        }

        let filled = merged.fields.filled_count();
        tracing::info!(target: "metadata", "{}", format_metadata_log(query, &runs, Some(&anchor_provider), filled));
        (merged, false)
    }

    async fn run_stage1(&self, query: &MetadataQuery) -> (Vec<ProviderRecord>, Vec<ProviderRun>) {
        let now = now_unix();
        let mut runs: Vec<ProviderRun> = Vec::new();
        let mut records: Vec<ProviderRecord> = Vec::new();
        let mut tasks: JoinSet<CompletedFetch> = JoinSet::new();

        {
            let skip_until = self.skip_until.lock().expect("skip lock");
            for provider in &self.providers {
                let id = provider.id();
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
                let limiter = self.limiter.clone();
                let timeout = self.provider_timeout;
                tasks.spawn(async move {
                    let started = Instant::now();
                    limiter.acquire(provider.id()).await;
                    let (status, fetched, retry_after) =
                        match tokio::time::timeout(timeout, provider.fetch(&query_owned)).await {
                            Ok(Ok(records)) => ("ok".to_owned(), records, None),
                            Ok(Err(ProviderError::RateLimited { retry_after_secs })) => (
                                "rate-limited".to_owned(),
                                Vec::new(),
                                Some(retry_after_secs),
                            ),
                            Ok(Err(ProviderError::Failed(_))) => {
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
                        records: fetched,
                        retry_after_secs: retry_after,
                    }
                });
            }
        }

        let started = Instant::now();
        while !tasks.is_empty() {
            if started.elapsed() >= self.stage1_deadline {
                break;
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
                    records.extend(done.records);
                }
                _ = tokio::time::sleep(Duration::from_millis(5)) => {}
            }
        }
        if !tasks.is_empty() {
            tasks.abort_all();
            while tasks.join_next().await.is_some() {}
        }
        (records, runs)
    }

    fn spawn_revalidation(&self, query: MetadataQuery) {
        let service = Arc::new(MetadataService {
            db: self.db.clone(),
            providers: self.providers.clone(),
            cover_art: self.cover_art.clone(),
            limiter: self.limiter.clone(),
            skip_until: self.skip_until.clone(),
            provider_timeout: self.provider_timeout,
            stage1_deadline: self.stage1_deadline,
            caa_timeout: self.caa_timeout,
            background: Arc::new(Mutex::new(Vec::new())),
        });
        let db = self.db.clone();
        self.track_background(tokio::spawn(async move {
            let (record, negative) = service.run_chain(&query).await;
            let now = now_unix();
            if negative {
                let _ = metadata_cache_put_negative(&db, &query.track_id, now).await;
            } else {
                let _ = metadata_cache_put(&db, &query.track_id, &record, now).await;
            }
        }));
    }
}

/// The one INFO line per chain run: provider statuses and latencies,
/// the anchor provider and how many fields were filled. Never URLs,
/// credentials or field values beyond counts.
pub fn format_metadata_log(
    query: &MetadataQuery,
    runs: &[ProviderRun],
    anchor_provider: Option<&str>,
    filled_fields: usize,
) -> String {
    let providers = runs
        .iter()
        .map(|run| format!("{}:{} {}ms", run.provider, run.status, run.latency_ms))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "track={} providers=[{}] anchor={} filled={}",
        query.track_id,
        providers,
        anchor_provider.unwrap_or("none"),
        filled_fields
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::cache::metadata_cache_get as cache_get;
    use crate::metadata::providers::{DeezerProvider, ItunesProvider};
    use crate::metadata::record::{ArtworkEntry, MetadataFields, MusicBrainzIds};
    use crate::streaming::BoxFuture;
    use crate::test_support::http::{serve, Step};
    use crate::test_support::temp_database;

    fn query() -> MetadataQuery {
        MetadataQuery {
            track_id: "yt:x".to_owned(),
            title: "Never Gonna Give You Up".to_owned(),
            artists: vec!["Rick Astley".to_owned()],
            duration_ms: Some(213_000),
            isrc: None,
        }
    }

    fn fields(album: &str) -> MetadataFields {
        MetadataFields {
            album: Some(album.to_owned()),
            ..Default::default()
        }
    }

    fn record(provider: &str, fields: MetadataFields) -> ProviderRecord {
        ProviderRecord {
            provider: provider.to_owned(),
            title: Some("Never Gonna Give You Up".to_owned()),
            artist: Some("Rick Astley".to_owned()),
            duration_ms: Some(213_000),
            fields,
        }
    }

    struct FakeProvider {
        id: &'static str,
        delay: Duration,
        result: Result<Vec<ProviderRecord>, ProviderError>,
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl MetadataProvider for FakeProvider {
        fn id(&self) -> &'static str {
            self.id
        }
        fn fetch<'a>(
            &'a self,
            _query: &'a MetadataQuery,
        ) -> BoxFuture<'a, Result<Vec<ProviderRecord>, ProviderError>> {
            let delay = self.delay;
            let result = self.result.clone();
            let calls = self.calls.clone();
            Box::pin(async move {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if delay > Duration::ZERO {
                    tokio::time::sleep(delay).await;
                }
                result
            })
        }
    }

    struct FakeCoverArt {
        entries: Vec<ArtworkEntry>,
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl CoverArtProvider for FakeCoverArt {
        fn fetch_artwork<'a>(
            &'a self,
            _release_mbid: &'a str,
        ) -> BoxFuture<'a, Result<Vec<ArtworkEntry>, ProviderError>> {
            let entries = self.entries.clone();
            let calls = self.calls.clone();
            Box::pin(async move {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(entries)
            })
        }
    }

    fn fake(
        id: &'static str,
        delay_ms: u64,
        result: Result<Vec<ProviderRecord>, ProviderError>,
    ) -> (Arc<FakeProvider>, Arc<std::sync::atomic::AtomicUsize>) {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        (
            Arc::new(FakeProvider {
                id,
                delay: Duration::from_millis(delay_ms),
                result,
                calls: calls.clone(),
            }),
            calls,
        )
    }

    fn test_service(
        db: Database,
        providers: Vec<Arc<dyn MetadataProvider>>,
        cover_art: Option<Arc<dyn CoverArtProvider>>,
    ) -> MetadataService {
        let mut intervals = HashMap::new();
        intervals.insert("deezer".to_string(), Duration::from_millis(1));
        intervals.insert("itunes".to_string(), Duration::from_millis(1));
        intervals.insert("musicbrainz".to_string(), Duration::from_millis(1));
        MetadataService::new(db, providers, cover_art)
            .with_limiter(RateLimiter::with_intervals(intervals))
            .with_timeouts(Duration::from_secs(4), Duration::from_secs(6), Duration::from_secs(3))
    }

    #[tokio::test]
    async fn limiter_spaces_requests_to_the_same_provider() {
        let mut intervals = HashMap::new();
        intervals.insert("musicbrainz".to_string(), Duration::from_millis(80));
        let limiter = RateLimiter::with_intervals(intervals);
        let started = Instant::now();
        limiter.acquire("musicbrainz").await;
        limiter.acquire("musicbrainz").await;
        limiter.acquire("musicbrainz").await;
        assert!(started.elapsed() >= Duration::from_millis(150), "elapsed {:?}", started.elapsed());
        // A provider without an interval is never delayed.
        let started = Instant::now();
        limiter.acquire("unknown").await;
        assert!(started.elapsed() < Duration::from_millis(50));
    }

    #[tokio::test]
    async fn stage1_runs_at_once_and_failures_leave_a_partial_record() {
        let db = temp_database().await;
        let (deezer, _) = fake("deezer", 300, Ok(vec![record("deezer", fields("Deezer Album"))]));
        let (itunes, _) = fake("itunes", 300, Err(ProviderError::Failed("boom".to_owned())));
        let (musicbrainz, _) = fake("musicbrainz", 300, Ok(vec![record("musicbrainz", MetadataFields {
            label: Some("Label".to_owned()),
            ..fields("MB Album")
        })]));
        let svc = test_service(db, vec![deezer, itunes, musicbrainz], None);
        let started = Instant::now();
        let merged = svc.get(&query()).await;
        assert!(started.elapsed() < Duration::from_millis(650), "elapsed {:?}", started.elapsed());
        // Deezer precedence for album; the failed iTunes supplies nothing;
        // MusicBrainz still contributes its label.
        assert_eq!(merged.fields.album.as_deref(), Some("Deezer Album"));
        assert_eq!(merged.fields.label.as_deref(), Some("Label"));
        assert_eq!(merged.provenance.album.expect("prov").provider, "deezer");
        svc.await_background().await;
    }

    #[tokio::test]
    async fn all_providers_failing_yields_an_empty_record_not_an_error() {
        let db = temp_database().await;
        let (deezer, _) = fake("deezer", 0, Err(ProviderError::Failed("down".to_owned())));
        let svc = test_service(db, vec![deezer], None);
        let merged = svc.get(&query()).await;
        assert!(merged.fields.is_empty());
        svc.await_background().await;
        // And it is cached negative: a second lookup asks nobody.
        let lookup = cache_get(&svc.db, "yt:x", now_unix(), false).await.expect("get");
        assert!(matches!(lookup, MetadataCacheLookup::Negative { .. }), "got {lookup:?}");
    }

    #[tokio::test]
    async fn cover_art_runs_only_after_a_release_id_exists() {
        // With a release id: CAA is asked and its artwork merged in.
        let db = temp_database().await;
        let mut mb_fields = fields("MB Album");
        mb_fields.musicbrainz = Some(MusicBrainzIds {
            recording: Some("rec".to_owned()),
            release: Some("rel-1".to_owned()),
            artist_ids: vec![],
        });
        let (musicbrainz, _) = fake("musicbrainz", 0, Ok(vec![record("musicbrainz", mb_fields)]));
        let caa_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let caa = Arc::new(FakeCoverArt {
            entries: vec![ArtworkEntry {
                url: "http://caa.example/front.jpg".to_owned(),
                width: Some(500),
                kind: "Front".to_owned(),
                source: "coverartarchive".to_owned(),
            }],
            calls: caa_calls.clone(),
        });
        let svc = test_service(db, vec![musicbrainz], Some(caa));
        let merged = svc.get(&query()).await;
        assert_eq!(caa_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(merged.fields.artwork.iter().any(|entry| entry.source == "coverartarchive"));
        svc.await_background().await;

        // Without a release id: CAA is never asked.
        let db2 = temp_database().await;
        let (musicbrainz2, _) = fake("musicbrainz", 0, Ok(vec![record("musicbrainz", fields("MB Album"))]));
        let caa_calls2 = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let caa2 = Arc::new(FakeCoverArt {
            entries: vec![],
            calls: caa_calls2.clone(),
        });
        let svc2 = test_service(db2, vec![musicbrainz2], Some(caa2));
        let _ = svc2.get(&query()).await;
        assert_eq!(caa_calls2.load(std::sync::atomic::Ordering::SeqCst), 0);
        svc2.await_background().await;
    }

    #[tokio::test]
    async fn cache_hit_avoids_a_second_chain() {
        let db = temp_database().await;
        let (deezer, calls) = fake("deezer", 0, Ok(vec![record("deezer", fields("Cached Album"))]));
        let svc = test_service(db, vec![deezer], None);
        let first = svc.get(&query()).await;
        assert_eq!(first.fields.album.as_deref(), Some("Cached Album"));
        svc.await_background().await;
        let second = svc.get(&query()).await;
        assert_eq!(second.fields.album.as_deref(), Some("Cached Album"));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn deezer_http_adapter_end_to_end_one_request() {
        // The live 2026 shape: totals but zero rows -> no candidates, no error.
        let server = serve(br#"{"data":[],"total":68}"#.to_vec(), vec![Step::Send { limit: None }]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let svc = test_service(db, vec![Arc::new(DeezerProvider::with_base_url(base))], None);
        let merged = svc.get(&query()).await;
        assert!(merged.fields.is_empty());
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1);
        svc.await_background().await;
    }

    #[tokio::test]
    async fn itunes_http_adapter_end_to_end_one_request() {
        let body = r#"{"resultCount":1,"results":[{"trackName":"Never Gonna Give You Up","artistName":"Rick Astley","collectionName":"Whenever You Need Somebody","trackTimeMillis":213573,"releaseDate":"1987-07-27T07:00:00Z","primaryGenreName":"Pop","trackNumber":1,"trackExplicitness":"notExplicit","artworkUrl100":"http://x/100x100bb.jpg"}]}"#;
        let server = serve(body.as_bytes().to_vec(), vec![Step::Send { limit: None }]);
        let base = server.url.trim_end_matches("/audio").to_owned();
        let db = temp_database().await;
        let svc = test_service(db, vec![Arc::new(ItunesProvider::with_base_url(base))], None);
        let merged = svc.get(&query()).await;
        assert_eq!(merged.fields.album.as_deref(), Some("Whenever You Need Somebody"));
        assert_eq!(merged.fields.genres, vec!["Pop".to_owned()]);
        assert_eq!(server.ranges.lock().expect("ranges").len(), 1);
        svc.await_background().await;
    }

    #[test]
    fn metadata_log_line_carries_no_urls_or_values() {
        let mut q = query();
        q.track_id = "yt:x".to_owned();
        let runs = vec![ProviderRun {
            provider: "deezer".to_owned(),
            status: "ok".to_owned(),
            latency_ms: 12,
        }];
        let line = format_metadata_log(&q, &runs, Some("deezer"), 3);
        assert!(line.contains("anchor=deezer"), "{line}");
        assert!(!line.contains("http"), "a URL leaked: {line}");
    }
}
