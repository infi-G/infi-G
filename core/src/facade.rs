//! Composition root (DECISION #32): `Core` is the only entry point a
//! host (UI shell, harness, C ABI) needs. It owns the database pools,
//! logger + tracing subscriber, sources/refresher, providers, one
//! tokio runtime created inside the core, and the health scheduler.
//!
//! Hosts never construct services, providers, sources, pools or a
//! runtime themselves. Player commands are synchronous and never
//! block; I/O methods are `async` and run on the core's runtime
//! (spawned internally), so they complete when polled by *any*
//! executor — including a plain thread with no runtime, via
//! [`Core::block_on`]. Events arrive through one bounded stream
//! ([`Core::poll_events`], 4,096 slots, drop-oldest with a counter
//! event — never silent loss).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::error::{AppError, ErrorSource};
use crate::library::imports::{ImportCredentials, ImportSource, ImportTarget};
use crate::library::model::{LibraryTrack, Playlist, PlaylistEntry, RecentPlay};
#[cfg(not(test))]
use crate::logging::{install_tracing, LogLevel};
use crate::logging::LogWriter;
use crate::playback::cache::AudioCache;
use crate::playback::presets::AudioPreset;
use crate::playback::{Advance, Player, PlayerEvent, Previous, Queue, QueueItem};
use crate::streaming::health::{
    log_report, run_once, HealthReport, HealthSchedule, OverallState, YtdlpHealth, CANARY, TRACKS,
};
use crate::streaming::{BrowseKind, BrowseService, StreamSource};

/// Bounded event-stream capacity (drop-oldest past this).
pub const EVENT_CAPACITY: usize = 4096;

/// Plain-data configuration: paths and optional placement values.
/// No trait objects, no closures. Secrets are never part of config
/// (tokens pass per call; see DECISIONS-GIVEN credential entry).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CoreConfig {
    /// Directory holding `infi-g.db`.
    pub data_dir: PathBuf,
    /// Directory receiving `infi-g.log` / `errors.log`.
    pub log_dir: PathBuf,
    /// Optional stored region override (`gl`), applied on open.
    pub region: Option<String>,
    /// Optional stored language override (`hl`), applied on open.
    pub language: Option<String>,
    /// Optional yt-dlp path (applied via `INFI_G_YTDLP` discovery).
    pub yt_dlp_path: Option<PathBuf>,
    /// Optional ffmpeg binary path (else env/default discovery).
    pub ffmpeg_path: Option<PathBuf>,
    /// ListenBrainz token for this Core session only (memory only,
    /// never persisted by the core; scrobbling also requires the
    /// settings toggle).
    pub listenbrainz_token: Option<String>,
}

impl CoreConfig {
    pub fn new(data_dir: impl Into<PathBuf>, log_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            log_dir: log_dir.into(),
            ..Default::default()
        }
    }
}

/// One event on the unified stream.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CoreEvent {
    Player {
        kind: String,
        state: Option<String>,
        position_ms: Option<u64>,
        duration_ms: Option<u64>,
        error: Option<AppError>,
    },
    DownloadFinished { track_id: String, status: String },
    ImportFinished {
        kind: String,
        status: String,
        imported: usize,
    },
    HealthChanged { overall: String },
    /// N events were dropped (oldest-first) since the last poll.
    Dropped { count: u64 },
}

struct EventQueue {
    events: VecDeque<CoreEvent>,
    dropped: u64,
}

fn permanent(detail: String) -> AppError {
    AppError::permanent(ErrorSource::Storage, detail, None)
}

/// Extracted video-banner frames on disk (looping playback in the UI).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BannerVideo {
    pub fps: u32,
    pub frames: Vec<String>,
}

fn banner_frame_paths(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("jpg"))
        .collect();
    list.sort();
    list
}

fn extract_banner_frames(
    ffmpeg: &str,
    source: &std::path::Path,
    dir: &std::path::Path,
) -> Result<BannerVideo, AppError> {
    const FPS: u32 = 10;
    std::fs::create_dir_all(dir).map_err(|error| permanent(format!("banner cache failed: {error}")))?;
    if banner_frame_paths(dir).is_empty() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
        let mut command = std::process::Command::new(ffmpeg);
        command
            .args(["-y", "-loglevel", "error", "-i"])
            .arg(source)
            .args(["-t", "10", "-vf", "fps=10,scale='min(360,iw)':-2", "-q:v", "5"])
            .arg(dir.join("frame_%04d.jpg"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let output = command
            .output()
            .map_err(|error| permanent(format!("ffmpeg could not start: {error}")))?;
        if !output.status.success() {
            let tail = String::from_utf8_lossy(&output.stderr);
            let line = tail.lines().last().unwrap_or("unknown error");
            return Err(permanent(format!("ffmpeg failed: {line}")));
        }
    }
    let frames = banner_frame_paths(dir);
    if frames.is_empty() {
        return Err(permanent("video has no decodable frames".to_owned()));
    }
    Ok(BannerVideo {
        fps: FPS,
        frames: frames
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
    })
}

/// Progress of the YouTube OAuth loopback flow (polled by the UI).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct YoutubeAuthProgress {
    /// idle | waiting | ok | error | cancelled
    pub status: String,
    pub url: Option<String>,
    pub error: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub expires_in: Option<i64>,
}

impl Default for YoutubeAuthProgress {
    fn default() -> Self {
        Self {
            status: "idle".to_owned(),
            url: None,
            error: None,
            access_token: None,
            refresh_token: None,
            expires_in: None,
        }
    }
}

/// One download attempt; when a URL source is refused (403/410) refresh
/// the cached stream URL and retry once. If refresh or the retry cannot
/// succeed, the original failed job is restored and returned.
async fn download_with_refresh(
    service: Arc<crate::downloads::DownloadService>,
    chain: Arc<crate::streaming::ResolveChain>,
    cache: crate::streaming::StreamCache,
    request: crate::downloads::DownloadRequest,
    now: i64,
) -> Result<crate::downloads::DownloadJob, AppError> {
    let first = service.download(&request, now).await?;
    let refused_url = matches!(request.source, crate::downloads::DownloadSource::Url(_))
        && first.status == crate::downloads::DownloadStatus::Failed
        && first.error_message.as_deref().is_some_and(|message| {
            message.contains("source http 403") || message.contains("source http 410")
        });
    if !refused_url {
        return Ok(first);
    }

    let fresh = match chain.refresh(&cache, &first.track_id).await {
        Ok(fresh) => fresh,
        Err(error) => {
            tracing::warn!(
                target: "downloads",
                "could not refresh refused URL for {}: {}",
                first.track_id,
                error
            );
            return Ok(first);
        }
    };
    let mut retry = request;
    if let crate::downloads::DownloadSource::Url(url) = &mut retry.source {
        *url = fresh.url;
    }
    match service.download(&retry, now).await {
        Ok(job) if job.status == crate::downloads::DownloadStatus::Done => Ok(job),
        Ok(job) => {
            tracing::warn!(
                target: "downloads",
                "retry with refreshed URL failed for {}: {:?}",
                first.track_id,
                job.error_message
            );
            let _ = service.restore_job(&first).await;
            Ok(first)
        }
        Err(error) => {
            tracing::warn!(
                target: "downloads",
                "retry with refreshed URL errored for {}: {}",
                first.track_id,
                error
            );
            let _ = service.restore_job(&first).await;
            Ok(first)
        }
    }
}

/// The composition root. Open with [`Core::open`], close with
/// [`Core::close`] (or drop).
pub struct Core {
    runtime: Arc<tokio::runtime::Runtime>,
    config: CoreConfig,
    db: Database,
    player: Mutex<Player>,
    resolver: Arc<crate::streaming::ResolveChain>,
    stream_cache: crate::streaming::StreamCache,
    audio_cache: AudioCache,
    search: Arc<crate::streaming::SearchService>,
    browse: Arc<BrowseService>,
    lyrics: Arc<crate::lyrics::LyricsService>,
    metadata: Arc<crate::metadata::MetadataService>,
    downloads: Arc<crate::downloads::DownloadService>,
    sources: Vec<Arc<dyn StreamSource>>,
    ytdlp_health: YtdlpHealth,
    queue: Arc<Mutex<Queue>>,
    settings: Arc<Mutex<crate::settings::Settings>>,
    current_preset: Arc<Mutex<AudioPreset>>,
    events: Arc<Mutex<EventQueue>>,
    health_cache: Arc<Mutex<Option<HealthReport>>>,
    scheduler: Option<tokio::task::JoinHandle<()>>,
    session: Arc<innertube_rs::Innertube>,
    youtube_auth: Arc<Mutex<YoutubeAuthProgress>>,
}

impl Core {
    fn make_runtime() -> Result<Arc<tokio::runtime::Runtime>, AppError> {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("infi-g-core")
            .build()
            .map(Arc::new)
            .map_err(|error| permanent(format!("core runtime failed: {error}")))
    }

    /// Build everything inside the core. Blocking entry point for
    /// plain threads and the C-ABI adapter: must NOT be called from
    /// within a tokio runtime context (it blocks on the core's own
    /// runtime). Async hosts call [`Core::open_async`] instead.
    pub fn open(config: CoreConfig) -> Result<Self, AppError> {
        let runtime = Self::make_runtime()?;
        let for_build = Arc::clone(&runtime);
        runtime.block_on(Self::build(config, for_build))
    }

    /// Async construction callable from any executor, including
    /// inside another host runtime: construction awaits on the
    /// caller's executor, the returned `Core` owns its own runtime.
    pub async fn open_async(config: CoreConfig) -> Result<Self, AppError> {
        let runtime = Self::make_runtime()?;
        Self::build(config, runtime).await
    }

    async fn build(
        config: CoreConfig,
        runtime: Arc<tokio::runtime::Runtime>,
    ) -> Result<Self, AppError> {
        if let Some(path) = &config.yt_dlp_path {
            // Discovery reads this env var; setting it is the
            // documented override point (process-wide, done once).
            std::env::set_var("INFI_G_YTDLP", path);
        }
        let handle = runtime.handle().clone();

        let log_writer = Arc::new(
            LogWriter::new(&config.log_dir, cfg!(target_os = "android"))
                .map_err(|error| permanent(format!("log writer failed: {error}")))?,
        );
        // Process-global subscriber: installed once per process.
        // Skipped in unit-test builds so the logging tests remain the
        // sole installer and stay deterministic (they assert the
        // first-install/second-no-op contract on a pristine flag).
        #[cfg(not(test))]
        install_tracing(Arc::clone(&log_writer), LogLevel::Info);
        #[cfg(not(test))]
        crate::logging::install_panic_hook(config.log_dir.clone());

        let db_path = config.data_dir.join("infi-g.db");
        let db = Database::connect(&db_path).await?;
        // Region/language config seeds stored settings once.
        for (key, value) in [
            ("region", &config.region),
            ("language", &config.language),
        ] {
            if let Some(value) = value {
                let _ = sqlx::query(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                     ON CONFLICT(key) DO NOTHING",
                )
                .bind(key)
                .bind(value)
                .execute(db.writer())
                .await;
            }
        }
        let session = crate::streaming::InnertubeSource::session().await?;
        let (sources, ytdlp) = crate::streaming::default_sources_with_ytdlp().await?;
        let (ytdlp_present, ytdlp_version) = match &ytdlp {
            Some(source) => (true, source.version().map(str::to_owned)),
            None => (false, None),
        };

        let stream_cache = crate::streaming::StreamCache::new(db.clone());
        let resolver = Arc::new(crate::streaming::ResolveChain::new(sources.clone()));
        let refresher = Arc::new(crate::streaming::ChainRefresher::new(
            Arc::clone(&resolver),
            stream_cache.clone(),
            handle.clone(),
        ));
        let audio_cache = AudioCache::new(config.data_dir.join("cache").join("audio"));
        let player = Mutex::new(Player::start_with_cache(
            refresher,
            Some(audio_cache.clone()),
        )?);

        let search = Arc::new(crate::streaming::SearchService::from_session(
            Arc::clone(&session),
            db.clone(),
        ));
        let browse = Arc::new(BrowseService::new(
            db.clone(),
            Arc::clone(&session),
            Some(Arc::clone(&log_writer)),
        ));
        let lyrics = Arc::new(
            crate::lyrics::LyricsService::new(
                db.clone(),
                crate::lyrics::providers::default_providers(Arc::clone(&session)),
            )
            .with_custom_lyrics_dir(config.data_dir.join("custom-lyrics")),
        );
        let metadata = Arc::new(crate::metadata::MetadataService::new(
            db.clone(),
            vec![
                Arc::new(crate::metadata::providers::DeezerProvider::new())
                    as Arc<dyn crate::metadata::providers::MetadataProvider>,
                Arc::new(crate::metadata::providers::ItunesProvider::new()),
                Arc::new(crate::metadata::providers::MusicBrainzProvider::new()),
            ],
            Some(Arc::new(crate::metadata::providers::CoverArtArchiveProvider::new())
                as Arc<dyn crate::metadata::providers::CoverArtProvider>),
        ));
        let downloads = Arc::new(match &config.ffmpeg_path {
            Some(path) => crate::downloads::DownloadService::with_tools(
                db.clone(),
                path.to_string_lossy().into_owned(),
                "ffprobe".to_owned(),
            ),
            None => crate::downloads::DownloadService::new(db.clone()),
        });

        let settings = crate::settings::load_settings(&db).await?;
        let queue_snapshot = crate::library::store::load_queue_snapshot(&db).await?;
        let queue = match queue_snapshot {
            Some(snapshot) => Queue::restore(snapshot),
            None => Queue::new(),
        };

        let events = Arc::new(Mutex::new(EventQueue {
            events: VecDeque::new(),
            dropped: 0,
        }));
        let health_cache = Arc::new(Mutex::new(None::<HealthReport>));
        let ytdlp_health = crate::streaming::health::ytdlp_health(
            ytdlp_present,
            ytdlp_version.as_deref(),
            crate::streaming::now_unix(),
        );

        // Daily health scheduler on the core runtime, driven by the
        // tested `HealthSchedule` policy (first-delay spread, one
        // hourly retry on failure, daily attempt cap).
        let scheduler = {
            let sources = sources.clone();
            let health_cache = Arc::clone(&health_cache);
            let events = Arc::clone(&events);
            let ytdlp_health = ytdlp_health.clone();
            let log_writer = Arc::clone(&log_writer);
            handle.spawn(async move {
                let mut schedule = HealthSchedule::new(crate::streaming::now_unix(), 0);
                loop {
                    let now = crate::streaming::now_unix();
                    let wake_at = schedule.retry_at_unix.unwrap_or(schedule.next_run_unix);
                    let delay = (wake_at - now).clamp(0, 86_400) as u64;
                    tokio::time::sleep(Duration::from_secs(delay)).await;
                    let now = crate::streaming::now_unix();
                    if !schedule.should_run(now, true) {
                        continue;
                    }
                    let report = run_once(
                        &sources,
                        &TRACKS,
                        CANARY,
                        now,
                        ytdlp_health.clone(),
                    )
                    .await;
                    log_report(&log_writer, &report);
                    let failed = report.overall != OverallState::Ok;
                    schedule.record(now, failed, 0);
                    let overall = report.overall.as_str().to_owned();
                    *health_cache.lock().expect("health lock") = Some(report);
                    push_event(&events, CoreEvent::HealthChanged { overall });
                }
            })
        };

        Ok(Self {
            runtime,
            config,
            db,
            player,
            resolver,
            stream_cache,
            audio_cache,
            search,
            browse,
            lyrics,
            metadata,
            downloads,
            sources,
            ytdlp_health,
            queue: Arc::new(Mutex::new(queue)),
            settings: Arc::new(Mutex::new(settings)),
            current_preset: Arc::new(Mutex::new(AudioPreset::Default)),
            events,
            health_cache,
            scheduler: Some(scheduler),
            session,
            youtube_auth: Arc::new(Mutex::new(YoutubeAuthProgress::default())),
        })
    }

    /// Shut down in order: stop player, flush logs, stop runtime.
    /// Must not be called from a thread driving the core runtime
    /// (async hosts close from a plain thread, as the tests do).
    pub fn close(self) {
        let Self {
            runtime,
            scheduler,
            player,
            ..
        } = self;
        if let Some(handle) = scheduler {
            handle.abort();
        }
        player.lock().expect("player lock").stop();
        crate::logging::flush_tracing(Duration::from_secs(2));
        match Arc::try_unwrap(runtime) {
            Ok(runtime) => runtime.shutdown_timeout(Duration::from_secs(2)),
            Err(_) => {
                // An in-flight call still holds the runtime; when it
                // finishes, the runtime drops with the last reference.
            }
        }
    }

    /// Run a future on the core runtime from any thread (sync hosts /
    /// the C-ABI adapter). Async methods below instead spawn onto the
    /// runtime and complete through a join handle, so they work from
    /// any executor.
    pub fn block_on<Fut: std::future::Future + Send + 'static>(
        &self,
        fut: Fut,
    ) -> Fut::Output {
        self.runtime.block_on(fut)
    }

    async fn run<T: Send + 'static>(
        &self,
        fut: impl std::future::Future<Output = Result<T, AppError>> + Send + 'static,
    ) -> Result<T, AppError> {
        self.runtime
            .spawn(fut)
            .await
            .map_err(|error| AppError::transient(
                ErrorSource::Network,
                format!("core task failed: {error}"),
            ))?
    }

    pub fn now(&self) -> i64 {
        crate::streaming::now_unix()
    }

    // ------------------------------------------------------------- player

    pub fn player_load(&self, track_id: &str, url: &str) {
        self.player.lock().expect("player lock").load(track_id.to_owned(), url.to_owned());
    }

    /// Load a user-owned local audio file (downloaded track or My files
    /// entry) in place: no network resolve, no spool copy, and the file is
    /// left untouched when playback stops.
    pub fn player_load_local(&self, track_id: &str, path: &str) -> Result<(), AppError> {
        if !std::path::Path::new(path).is_file() {
            return Err(AppError::permanent(
                ErrorSource::Playback,
                format!("local file not found: {path}"),
                None,
            ));
        }
        self.player.lock().expect("player lock").load(
            track_id.to_owned(),
            format!("local-file://{path}"),
        );
        Ok(())
    }

    /// Resolve a track id to a stream URL through the chain (using
    /// the stream cache) without loading the player. Used by the
    /// download flow, which needs the URL directly.
    pub async fn resolve_url(&self, track_id: &str) -> Result<String, AppError> {
        let chain = Arc::clone(&self.resolver);
        let cache = self.stream_cache.clone();
        let owned = track_id.to_owned();
        self.run(async move { chain.resolve(&cache, &owned).await.map(|u| u.url) })
            .await
    }

    /// Load a track into the player. A completed download already in the
    /// audio cache plays straight from disk without resolving or downloading
    /// again; otherwise the id is resolved through the chain and loaded.
    pub async fn resolve_and_load(&self, track_id: &str) -> Result<(), AppError> {
        if let Some(path) = self.audio_cache.get(track_id) {
            let path_text = path.to_string_lossy().into_owned();
            match self.player_load_local(track_id, &path_text) {
                Ok(()) => return Ok(()),
                Err(error) => {
                    tracing::warn!(
                        target: "playback",
                        "cached audio for {track_id} is unreadable ({error}); fetching again"
                    );
                    self.audio_cache.remove(track_id);
                }
            }
        }
        let url = self.resolve_url(track_id).await?;
        self.player.lock().expect("player lock").load(track_id.to_owned(), url);
        Ok(())
    }

    pub fn player_play(&self) {
        self.player.lock().expect("player lock").play();
    }

    pub fn player_pause(&self) {
        self.player.lock().expect("player lock").pause();
    }

    pub fn player_seek(&self, position_ms: u64) {
        self.player.lock().expect("player lock").seek(position_ms);
    }

    pub fn player_stop(&self) {
        self.player.lock().expect("player lock").stop();
    }

    pub fn player_set_volume(&self, volume: f32) {
        self.player.lock().expect("player lock").set_volume(volume);
    }

    pub fn youtube_auth_status(&self) -> YoutubeAuthProgress {
        self.youtube_auth.lock().expect("oauth lock").clone()
    }

    pub fn youtube_auth_cancel(&self) {
        let mut state = self.youtube_auth.lock().expect("oauth lock");
        if state.status == "waiting" {
            state.status = "cancelled".to_owned();
            state.url = None;
        }
    }

    /// Start the Desktop-app loopback OAuth flow. Returns the consent URL
    /// in `url`; the UI opens it in a browser and polls `youtube_auth_status`.
    pub async fn youtube_auth_start(&self) -> Result<YoutubeAuthProgress, AppError> {
        self.youtube_auth_cancel();
        let config = crate::library::google::GoogleOAuthConfig::from_env().ok_or_else(|| {
            AppError::auth(
                ErrorSource::Account,
                "Set INFI_G_GOOGLE_CLIENT_ID and INFI_G_GOOGLE_CLIENT_SECRET first".to_owned(),
                crate::error::AuthAction::EnableProxy,
            )
        })?;
        let listener = crate::library::google::LoopbackListener::bind()?;
        let redirect_uri = listener.redirect_uri();
        let state = format!(
            "{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let url = crate::library::google::authorization_url(&config, &redirect_uri, &state);
        {
            let mut progress = self.youtube_auth.lock().expect("oauth lock");
            *progress = YoutubeAuthProgress {
                status: "waiting".to_owned(),
                url: Some(url),
                ..YoutubeAuthProgress::default()
            };
        }
        let progress = Arc::clone(&self.youtube_auth);
        self.runtime.spawn(async move {
            let outcome = async {
                let (code, redirect) = listener.wait_for_code().await?;
                let client = crate::library::google::GoogleOAuthClient::new(config);
                client.exchange_code(&code, &redirect).await
            }
            .await;
            let mut state = progress.lock().expect("oauth lock");
            if state.status != "waiting" {
                return;
            }
            match outcome {
                Ok(tokens) => {
                    *state = YoutubeAuthProgress {
                        status: "ok".to_owned(),
                        url: None,
                        error: None,
                        access_token: Some(tokens.access_token),
                        refresh_token: tokens.refresh_token,
                        expires_in: tokens.expires_in,
                    };
                }
                Err(error) => {
                    *state = YoutubeAuthProgress {
                        status: "error".to_owned(),
                        url: None,
                        error: Some(error.to_string()),
                        access_token: None,
                        refresh_token: None,
                        expires_in: None,
                    };
                }
            }
        });
        Ok(self.youtube_auth_status())
    }

    /// Import the signed-in user's YouTube playlists and tracks into the
    /// local library using the OAuth access token from the sign-in flow.
    pub async fn youtube_import_library(&self) -> Result<crate::library::ImportReport, AppError> {
        let token = {
            let state = self.youtube_auth.lock().expect("oauth lock");
            if state.status != "ok" {
                return Err(AppError::auth(
                    ErrorSource::Account,
                    "Sign in to YouTube first".to_owned(),
                    crate::error::AuthAction::EnableProxy,
                ));
            }
            state.access_token.clone().ok_or_else(|| {
                AppError::auth(
                    ErrorSource::Account,
                    "YouTube access token is missing".to_owned(),
                    crate::error::AuthAction::EnableProxy,
                )
            })?
        };
        let playlists = crate::library::google::fetch_library_playlists(&token).await?;
        let db = self.db.clone();
        let events = Arc::clone(&self.events);
        let now = self.now();
        let report = self
            .run(async move {
                let kind = crate::library::AccountKind::Ytm;
                let mut imported = 0usize;
                let mut first_playlist = None;
                for playlist in &playlists {
                    if playlist.candidates.is_empty() {
                        continue;
                    }
                    let pid = crate::library::imports::import_candidate_list(
                        &db,
                        kind,
                        &playlist.candidates,
                        Some(&playlist.title),
                        now,
                    )
                    .await?;
                    if first_playlist.is_none() {
                        first_playlist = pid;
                    }
                    imported += playlist.candidates.len();
                }
                crate::library::imports::upsert_account(
                    &db,
                    kind,
                    crate::library::AccountStatus::Connected,
                    &["playlists".to_owned()],
                    now,
                    true,
                )
                .await?;
                Ok::<_, AppError>(crate::library::ImportReport {
                    kind,
                    status: crate::library::AccountStatus::Connected,
                    imported,
                    playlist_id: first_playlist,
                })
            })
            .await?;
        push_event(
            &events,
            CoreEvent::ImportFinished {
                kind: report.kind.as_str().to_owned(),
                status: report.status.as_str().to_owned(),
                imported: report.imported,
            },
        );
        Ok(report)
    }

    /// Extract looping video-banner frames with ffmpeg into the data dir
    /// (10 fps, first 10 seconds, max width 360 px) and return their paths.
    pub async fn banner_video_frames(&self, path: String) -> Result<BannerVideo, AppError> {
        let source = PathBuf::from(&path);
        if !source.is_file() {
            return Err(permanent(format!("banner video not found: {path}")));
        }
        use std::hash::{Hash, Hasher};
        let stamp = std::fs::metadata(&source)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        path.hash(&mut hasher);
        stamp.hash(&mut hasher);
        let dir = self
            .config
            .data_dir
            .join("banner-video")
            .join(format!("{:x}", hasher.finish()));
        let ffmpeg = self.downloads.ffmpeg_path().to_owned();
        self.run(async move {
            tokio::task::spawn_blocking(move || extract_banner_frames(&ffmpeg, &source, &dir))
                .await
                .map_err(|error| permanent(format!("banner video task failed: {error}")))?
        })
        .await
    }

    /// Apply arbitrary audio settings (audio drawer speed, pitch, FX, EQ).
    pub fn player_set_audio_settings(
        &self,
        settings: crate::playback::presets::AudioSettings,
    ) {
        self.player
            .lock()
            .expect("player lock")
            .set_audio_settings(settings);
    }

    /// Apply a preset, gated by quality tier (DECISION #32 ruling):
    /// on the low (Performance-equivalent) tier presets are ignored
    /// unless `force` is set. Returns the preset now in effect.
    pub fn player_set_preset(&self, preset: AudioPreset, force: bool) -> AudioPreset {
        let low_tier = self
            .settings
            .lock()
            .expect("settings lock")
            .audio_quality
            == crate::settings::AudioQuality::Low;
        if low_tier && preset != AudioPreset::Default && !force {
            return *self.current_preset.lock().expect("preset lock");
        }
        *self.current_preset.lock().expect("preset lock") = preset;
        self.player.lock().expect("player lock").set_preset(preset);
        preset
    }

    pub fn player_current_preset(&self) -> AudioPreset {
        *self.current_preset.lock().expect("preset lock")
    }

    pub fn player_position_ms(&self) -> u64 {
        self.player.lock().expect("player lock").position_ms()
    }

    pub fn player_state(&self) -> crate::playback::PlaybackState {
        self.player.lock().expect("player lock").state()
    }

    // -------------------------------------------------------------- queue

    pub async fn queue_replace(&self, items: Vec<QueueItem>, start: usize) -> Result<(), AppError> {
        let queue = Arc::clone(&self.queue);
        let db = self.db.clone();
        let now = self.now();
        self.run(async move {
            let snapshot = {
                let mut guard = queue.lock().expect("queue lock");
                guard.replace(items, start);
                guard.snapshot()
            };
            crate::library::store::save_queue_snapshot(&db, &snapshot, now).await
        })
        .await
    }

    pub async fn queue_next(&self) -> Result<Advance, AppError> {
        let queue = Arc::clone(&self.queue);
        let db = self.db.clone();
        let now = self.now();
        self.run(async move {
            let (advance, snapshot) = {
                let mut guard = queue.lock().expect("queue lock");
                let advance = guard.on_next();
                (advance, guard.snapshot())
            };
            crate::library::store::save_queue_snapshot(&db, &snapshot, now).await?;
            Ok(advance)
        })
        .await
    }

    pub async fn queue_previous(&self, position_ms: u64) -> Result<Previous, AppError> {
        let queue = Arc::clone(&self.queue);
        let db = self.db.clone();
        let now = self.now();
        self.run(async move {
            let (previous, snapshot) = {
                let mut guard = queue.lock().expect("queue lock");
                let previous = guard.on_previous(position_ms);
                (previous, guard.snapshot())
            };
            crate::library::store::save_queue_snapshot(&db, &snapshot, now).await?;
            Ok(previous)
        })
        .await
    }

    pub async fn queue_ended(&self) -> Result<Advance, AppError> {
        let queue = Arc::clone(&self.queue);
        let db = self.db.clone();
        let now = self.now();
        self.run(async move {
            let (advance, snapshot) = {
                let mut guard = queue.lock().expect("queue lock");
                let advance = guard.on_ended();
                (advance, guard.snapshot())
            };
            crate::library::store::save_queue_snapshot(&db, &snapshot, now).await?;
            Ok(advance)
        })
        .await
    }

    pub fn queue_current(&self) -> Option<QueueItem> {
        self.queue.lock().expect("queue lock").current().cloned()
    }

    pub fn queue_items(&self) -> Vec<QueueItem> {
        self.queue.lock().expect("queue lock").items().to_vec()
    }

    pub async fn queue_set_shuffle(&self, on: bool) -> Result<(), AppError> {
        let queue = Arc::clone(&self.queue);
        let db = self.db.clone();
        let now = self.now();
        self.run(async move {
            let snapshot = {
                let mut guard = queue.lock().expect("queue lock");
                guard.set_shuffle(on);
                guard.snapshot()
            };
            crate::library::store::save_queue_snapshot(&db, &snapshot, now).await
        })
        .await
    }

    pub async fn queue_set_repeat(&self, mode: crate::playback::RepeatMode) -> Result<(), AppError> {
        let queue = Arc::clone(&self.queue);
        let db = self.db.clone();
        let now = self.now();
        self.run(async move {
            let snapshot = {
                let mut guard = queue.lock().expect("queue lock");
                guard.set_repeat(mode);
                guard.snapshot()
            };
            crate::library::store::save_queue_snapshot(&db, &snapshot, now).await
        })
        .await
    }

    pub async fn queue_push_back(&self, item: QueueItem) -> Result<(), AppError> {
        let queue = Arc::clone(&self.queue);
        let db = self.db.clone();
        let now = self.now();
        self.run(async move {
            let snapshot = {
                let mut guard = queue.lock().expect("queue lock");
                guard.push_back(item);
                guard.snapshot()
            };
            crate::library::store::save_queue_snapshot(&db, &snapshot, now).await
        })
        .await
    }

    pub async fn queue_clear(&self) -> Result<(), AppError> {
        let queue = Arc::clone(&self.queue);
        let db = self.db.clone();
        let now = self.now();
        self.run(async move {
            let snapshot = {
                let mut guard = queue.lock().expect("queue lock");
                guard.clear();
                guard.snapshot()
            };
            crate::library::store::save_queue_snapshot(&db, &snapshot, now).await
        })
        .await
    }

    pub fn queue_shuffle(&self) -> bool {
        self.queue.lock().expect("queue lock").shuffle()
    }

    pub fn queue_repeat(&self) -> crate::playback::RepeatMode {
        self.queue.lock().expect("queue lock").repeat()
    }

    pub fn queue_len(&self) -> usize {
        self.queue.lock().expect("queue lock").len()
    }

    pub fn queue_is_empty(&self) -> bool {
        self.queue.lock().expect("queue lock").is_empty()
    }

    pub fn queue_current_index(&self) -> Option<usize> {
        self.queue.lock().expect("queue lock").current_index()
    }

    // ------------------------------------------------------------- search

    pub async fn search_songs(&self, query: &str) -> Result<crate::streaming::SearchPage, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        self.run(async move { service.songs(&owned).await }).await
    }

    pub async fn search_all(&self, query: &str) -> Result<crate::streaming::SearchResults, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        self.run(async move { service.all(&owned).await }).await
    }

    pub async fn search_suggestions(&self, query: &str) -> Result<Vec<String>, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        self.run(async move { service.suggestions(&owned).await }).await
    }

    pub async fn search_local(&self, query: &str) -> Result<Vec<crate::streaming::SearchHit>, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        self.run(async move { service.local(&owned).await }).await
    }

    pub async fn search_albums(&self, query: &str) -> Result<crate::streaming::AlbumPage, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        self.run(async move { service.albums(&owned).await }).await
    }

    pub async fn search_artists(&self, query: &str) -> Result<crate::streaming::ArtistPage, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        self.run(async move { service.artists(&owned).await }).await
    }

    pub async fn search_playlists(&self, query: &str) -> Result<crate::streaming::PlaylistPage, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        self.run(async move { service.playlists(&owned).await }).await
    }

    pub async fn search_more(&self, query: &str, continuation: &str) -> Result<crate::streaming::SearchPage, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        let cont = continuation.to_owned();
        self.run(async move { service.more(&owned, &cont).await }).await
    }

    pub async fn search_more_albums(&self, query: &str, continuation: &str) -> Result<crate::streaming::AlbumPage, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        let cont = continuation.to_owned();
        self.run(async move { service.more_albums(&owned, &cont).await }).await
    }

    pub async fn search_more_artists(&self, query: &str, continuation: &str) -> Result<crate::streaming::ArtistPage, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        let cont = continuation.to_owned();
        self.run(async move { service.more_artists(&owned, &cont).await }).await
    }

    pub async fn search_more_playlists(&self, query: &str, continuation: &str) -> Result<crate::streaming::PlaylistPage, AppError> {
        let service = Arc::clone(&self.search);
        let owned = query.to_owned();
        let cont = continuation.to_owned();
        self.run(async move { service.more_playlists(&owned, &cont).await }).await
    }

    // ------------------------------------------------------------- browse

    pub async fn browse_feed(&self, kind: BrowseKind) -> Result<crate::streaming::BrowseResult, AppError> {
        let service = Arc::clone(&self.browse);
        self.run(async move { service.feed(kind).await }).await
    }

    /// Select the country used for recommendations (`gl`). `None` or an empty
    /// string removes the override and falls back to the system locale.
    pub async fn browse_set_region(&self, region: Option<&str>) -> Result<(), AppError> {
        let db = self.db.clone();
        let region = region
            .map(|value| value.trim().to_ascii_uppercase())
            .filter(|value| !value.is_empty());
        self.run(async move {
            crate::db::set_setting(&db, "region", region.as_deref()).await?;
            crate::db::browse_cache_clear(&db).await
        })
        .await
    }

    /// Full album page from a YouTube Music browse id (`MPREb_…`).
    pub async fn browse_album(
        &self,
        browse_id: &str,
    ) -> Result<crate::streaming::AlbumDetail, AppError> {
        let service = Arc::clone(&self.search);
        let owned = browse_id.to_owned();
        self.run(async move { service.album(&owned).await }).await
    }

    /// Full artist page from a YouTube Music channel/artist id.
    pub async fn browse_artist(
        &self,
        browse_id: &str,
    ) -> Result<crate::streaming::ArtistDetail, AppError> {
        let service = Arc::clone(&self.search);
        let owned = browse_id.to_owned();
        self.run(async move { service.artist(&owned).await }).await
    }

    /// Full playlist page from a YouTube Music playlist/browse id.
    pub async fn browse_playlist(
        &self,
        browse_id: &str,
    ) -> Result<crate::streaming::PlaylistDetail, AppError> {
        let service = Arc::clone(&self.search);
        let owned = browse_id.to_owned();
        self.run(async move { service.playlist(&owned).await }).await
    }

    // -------------------------------------------------------------- lyrics

    pub async fn lyrics_get(
        &self,
        query: crate::lyrics::LyricsQuery,
    ) -> Result<crate::lyrics::LyricsOutcome, AppError> {
        let service = Arc::clone(&self.lyrics);
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        // The cancel flag lives for the call; Core has no per-call
        // cancellation surface yet (host-supersede is UI-layer).
        self.run(async move { Ok(service.get(&query, &cancelled).await) }).await
    }

    /// Save a custom lyrics override for a track (`<artist> - <title>.lrc`
    /// in the Core data directory). Empty `lyrics` removes the override.
    pub fn lyrics_save_custom(
        &self,
        title: &str,
        artist: &str,
        lyrics: &str,
    ) -> Result<(), AppError> {
        let dir = self.config.data_dir.join("custom-lyrics");
        let stem = crate::downloads::sanitize_filename(&format!("{artist} - {title}"));
        let path = dir.join(format!("{stem}.lrc"));
        let trimmed = lyrics.trim();
        if trimmed.is_empty() {
            return match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(permanent(format!("remove custom lyrics: {error}"))),
            };
        }
        std::fs::create_dir_all(&dir)
            .map_err(|error| permanent(format!("create custom lyrics dir: {error}")))?;
        std::fs::write(&path, trimmed)
            .map_err(|error| permanent(format!("write custom lyrics: {error}")))?;
        Ok(())
    }

    // ------------------------------------------------------------ metadata

    pub async fn metadata_get(
        &self,
        query: crate::metadata::MetadataQuery,
    ) -> Result<crate::metadata::MetadataRecord, AppError> {
        let service = Arc::clone(&self.metadata);
        self.run(async move { Ok(service.get(&query).await) }).await
    }

    // ------------------------------------------------------------- library

    pub async fn library_upsert_track(&self, track: &LibraryTrack) -> Result<(), AppError> {
        let db = self.db.clone();
        let owned = track.clone();
        let now = self.now();
        self.run(async move { crate::library::store::upsert_track(&db, &owned, now).await })
            .await
    }

    pub async fn library_create_playlist(&self, title: &str, description: Option<&str>) -> Result<i64, AppError> {
        let db = self.db.clone();
        let title = title.to_owned();
        let description = description.map(str::to_owned);
        let now = self.now();
        self.run(async move {
            crate::library::store::create_playlist(&db, &title, description.as_deref(), now).await
        })
        .await
    }

    pub async fn library_list_playlists(&self) -> Result<Vec<Playlist>, AppError> {
        let db = self.db.clone();
        self.run(async move { crate::library::store::list_playlists(&db).await }).await
    }

    pub async fn library_playlist_tracks(&self, playlist_id: i64) -> Result<Vec<PlaylistEntry>, AppError> {
        let db = self.db.clone();
        self.run(async move { crate::library::store::playlist_tracks(&db, playlist_id).await })
            .await
    }

    pub async fn library_add_to_playlist(&self, playlist_id: i64, track_id: &str) -> Result<bool, AppError> {
        let db = self.db.clone();
        let owned = track_id.to_owned();
        let now = self.now();
        self.run(async move { crate::library::store::add_to_playlist(&db, playlist_id, &owned, now).await })
            .await
    }

    pub async fn library_set_liked(&self, track_id: &str, liked: bool) -> Result<(), AppError> {
        let db = self.db.clone();
        let owned = track_id.to_owned();
        let now = self.now();
        self.run(async move { crate::library::store::set_liked(&db, &owned, liked, now).await })
            .await
    }

    pub async fn library_list_liked(&self) -> Result<Vec<LibraryTrack>, AppError> {
        let db = self.db.clone();
        self.run(async move { crate::library::store::list_liked(&db).await }).await
    }

    pub async fn library_recent(&self, limit: u32) -> Result<Vec<RecentPlay>, AppError> {
        let db = self.db.clone();
        self.run(async move { crate::library::store::list_recent(&db, limit).await }).await
    }

    pub async fn library_record_track_ended(
        &self,
        track_id: &str,
        duration_ms: i64,
        completed_ms: Option<i64>,
        skipped: bool,
    ) -> Result<(), AppError> {
        let db = self.db.clone();
        let owned = track_id.to_owned();
        let now = self.now();
        self.run(async move {
            crate::library::store::record_play(&db, &owned, now, duration_ms, completed_ms, skipped).await
        })
        .await
    }

    /// Record a play in History as soon as playback starts (history only,
    /// no scrobble event).
    pub async fn library_record_play(
        &self,
        track_id: &str,
        duration_ms: i64,
    ) -> Result<(), AppError> {
        let db = self.db.clone();
        let owned = track_id.to_owned();
        let now = self.now();
        self.run(async move {
            crate::library::store::record_history_play(&db, &owned, now, duration_ms).await
        })
        .await
    }

    /// Delete every row in History.
    pub async fn library_clear_history(&self) -> Result<u64, AppError> {
        let db = self.db.clone();
        self.run(async move { crate::library::store::clear_history(&db).await }).await
    }

    /// All local files persisted in the library (My files).
    pub async fn library_local_tracks(&self) -> Result<Vec<LibraryTrack>, AppError> {
        let db = self.db.clone();
        self.run(async move { crate::library::store::list_local_tracks(&db).await }).await
    }

    /// Read embedded tags and duration from one local audio file.
    pub fn local_inspect_file(&self, path: &str) -> Result<crate::library::local::LocalFileInfo, AppError> {
        crate::library::local::inspect_file(std::path::Path::new(path))
    }


    pub async fn library_update_playlist(
        &self,
        playlist_id: i64,
        title: &str,
        description: Option<&str>,
    ) -> Result<bool, AppError> {
        let db = self.db.clone();
        let title = title.to_owned();
        let description = description.map(str::to_owned);
        let now = self.now();
        self.run(async move {
            crate::library::store::update_playlist(&db, playlist_id, &title, description.as_deref(), now).await
        })
        .await
    }

    pub async fn library_delete_playlist(&self, playlist_id: i64) -> Result<bool, AppError> {
        let db = self.db.clone();
        self.run(async move { crate::library::store::delete_playlist(&db, playlist_id).await })
            .await
    }

    pub async fn library_remove_from_playlist(&self, playlist_id: i64, position: i64) -> Result<bool, AppError> {
        let db = self.db.clone();
        self.run(async move { crate::library::store::remove_from_playlist(&db, playlist_id, position).await })
            .await
    }

    pub async fn library_is_liked(&self, track_id: &str) -> Result<bool, AppError> {
        let db = self.db.clone();
        let owned = track_id.to_owned();
        self.run(async move { crate::library::store::is_liked(&db, &owned).await }).await
    }

    pub async fn library_list_accounts(&self) -> Result<Vec<crate::AccountRecord>, AppError> {
        let db = self.db.clone();
        self.run(async move { crate::library::imports::list_accounts(&db).await }).await
    }

    /// Zip the core log files into `dest` (host-chosen path); returns
    /// the number of files exported. Never includes secrets (the log
    /// writer input is already redacted by construction).
    pub async fn logs_export(&self, dest: &std::path::Path) -> Result<usize, AppError> {
        let log_dir = self.config.log_dir.clone();
        let dest = dest.to_path_buf();
        let now = self.now();
        self.run(async move { crate::settings::export_logs(&log_dir, &dest, now) })
            .await
    }

    // ----------------------------------------------------------- downloads

    pub async fn downloads_list(&self) -> Result<Vec<crate::downloads::DownloadJob>, AppError> {
        let service = Arc::clone(&self.downloads);
        self.run(async move { service.list_jobs().await }).await
    }

    pub async fn downloads_delete(&self, track_id: &str) -> Result<bool, AppError> {
        let service = Arc::clone(&self.downloads);
        let owned = track_id.to_owned();
        self.run(async move { service.delete_job(&owned).await }).await
    }

    pub async fn downloads_download(
        &self,
        request: crate::downloads::DownloadRequest,
    ) -> Result<crate::downloads::DownloadJob, AppError> {
        let service = Arc::clone(&self.downloads);
        let events = Arc::clone(&self.events);
        let chain = Arc::clone(&self.resolver);
        let cache = self.stream_cache.clone();
        let now = crate::streaming::now_unix();
        let job = self
            .run(async move { download_with_refresh(service, chain, cache, request, now).await })
            .await?;
        push_event(
            &events,
            CoreEvent::DownloadFinished {
                track_id: job.track_id.clone(),
                status: job.status.as_str().to_owned(),
            },
        );
        Ok(job)
    }

    // -------------------------------------------------------------- imports

    pub async fn imports_run(
        &self,
        kind: crate::library::AccountKind,
        credentials: ImportCredentials,
        target: ImportTarget,
        playlist_title: Option<String>,
    ) -> Result<crate::library::ImportReport, AppError> {
        let source: Arc<dyn ImportSource> = match kind {
            crate::library::AccountKind::Spotify => {
                Arc::new(crate::library::SpotifyProvider::new())
            }
            crate::library::AccountKind::Ytm => {
                Arc::new(crate::library::YtmImportProvider::new(Arc::clone(&self.session)))
            }
            crate::library::AccountKind::Apple => Arc::new(crate::library::AppleProvider),
            crate::library::AccountKind::Tidal => Arc::new(crate::library::TidalProvider),
            crate::library::AccountKind::Subsonic => {
                Arc::new(crate::library::SubsonicProvider::new())
            }
            crate::library::AccountKind::Jellyfin => {
                Arc::new(crate::library::JellyfinProvider::new())
            }
        };
        let db = self.db.clone();
        let events = Arc::clone(&self.events);
        let now = self.now();
        let report = self
            .run(async move {
                crate::library::imports::import_tracks(
                    &db,
                    source.as_ref(),
                    &credentials,
                    &target,
                    playlist_title.as_deref(),
                    now,
                )
                .await
            })
            .await?;
        push_event(
            &events,
            CoreEvent::ImportFinished {
                kind: kind.as_str().to_owned(),
                status: report.status.as_str().to_owned(),
                imported: report.imported,
            },
        );
        Ok(report)
    }

    // ------------------------------------------------------------ scrobble

    /// Drain pending scrobbles to ListenBrainz using the per-open
    /// token from `CoreConfig` (never persisted). Settings toggle
    /// must also be on. Returns remaining pending count either way.
    pub async fn scrobble_listenbrainz_drain(&self) -> Result<crate::scrobble::ScrobbleReport, AppError> {
        let enabled = self.settings.lock().expect("settings lock").scrobble_enabled;
        let token = self.config.listenbrainz_token.clone();
        match (enabled, token) {
            (true, Some(token)) if !token.trim().is_empty() => {
                let client = crate::scrobble::ListenBrainzClient::new(token);
                let db = self.db.clone();
                let now = self.now();
                self.run(async move { client.drain(&db, now).await }).await
            }
            _ => {
                let db = self.db.clone();
                let remaining = self
                    .run(async move { crate::library::store::pending_scrobbles(&db).await })
                    .await?
                    .len();
                Ok(crate::scrobble::ScrobbleReport {
                    sent: 0,
                    skipped_missing_track: 0,
                    remaining,
                })
            }
        }
    }

    // ------------------------------------------------------------- settings

    pub fn settings_snapshot(&self) -> crate::settings::Settings {
        self.settings.lock().expect("settings lock").clone()
    }

    pub async fn settings_save(&self, settings: crate::settings::Settings) -> Result<(), AppError> {
        let db = self.db.clone();
        let owned = settings.clone();
        self.run(async move { crate::settings::save_settings(&db, &owned).await })
            .await?;
        *self.settings.lock().expect("settings lock") = settings;
        Ok(())
    }

    // --------------------------------------------------------------- health

    pub async fn health_run(&self) -> Result<HealthReport, AppError> {
        let sources = self.sources.clone();
        let ytdlp = self.ytdlp_health.clone();
        let cache = Arc::clone(&self.health_cache);
        let events = Arc::clone(&self.events);
        let report = self
            .run(async move {
                Ok(crate::streaming::health::run_once(
                    &sources,
                    &TRACKS,
                    CANARY,
                    crate::streaming::now_unix(),
                    ytdlp,
                )
                .await)
            })
            .await?;
        push_event(
            &events,
            CoreEvent::HealthChanged {
                overall: report.overall.as_str().to_owned(),
            },
        );
        *cache.lock().expect("health lock") = Some(report.clone());
        Ok(report)
    }

    pub fn health_cached(&self) -> Option<HealthReport> {
        self.health_cache.lock().expect("health lock").clone()
    }

    // --------------------------------------------------------------- events

    /// Drain player events into the bounded queue and return all
    /// queued events without blocking. Drop-oldest past the bound,
    /// reported as a leading `Dropped` counter event.
    pub fn poll_events(&self) -> Vec<CoreEvent> {
        while let Some(event) = self.player.lock().expect("player lock").poll() {
            push_event(&self.events, player_event_to_core(event));
        }
        let mut held = self.events.lock().expect("events lock");
        let mut out: Vec<CoreEvent> = Vec::with_capacity(held.events.len() + 1);
        if held.dropped > 0 {
            out.push(CoreEvent::Dropped { count: held.dropped });
            held.dropped = 0;
        }
        out.extend(held.events.drain(..));
        out
    }

    /// Join background work (health scheduler tick is long-lived and
    /// excluded; service background writes are awaited by callers
    /// through their own handles where needed).
    pub async fn await_background(&self) {
        self.browse.await_background().await;
        self.lyrics.await_background().await;
        self.metadata.await_background().await;
    }
}

fn push_event(queue: &Arc<Mutex<EventQueue>>, event: CoreEvent) {
    let mut held = queue.lock().expect("events lock");
    if held.events.len() >= EVENT_CAPACITY {
        held.events.pop_front();
        held.dropped += 1;
    }
    held.events.push_back(event);
}

fn player_event_to_core(event: PlayerEvent) -> CoreEvent {
    match event {
        PlayerEvent::Loaded { duration_ms, .. } => CoreEvent::Player {
            kind: "loaded".to_owned(),
            state: None,
            position_ms: None,
            duration_ms: Some(duration_ms),
            error: None,
        },
        PlayerEvent::State(state) => CoreEvent::Player {
            kind: "state".to_owned(),
            state: Some(state.as_str().to_owned()),
            position_ms: None,
            duration_ms: None,
            error: None,
        },
        PlayerEvent::Progress { position_ms, duration_ms } => CoreEvent::Player {
            kind: "progress".to_owned(),
            state: None,
            position_ms: Some(position_ms),
            duration_ms: Some(duration_ms),
            error: None,
        },
        PlayerEvent::Ended => CoreEvent::Player {
            kind: "ended".to_owned(),
            state: None,
            position_ms: None,
            duration_ms: None,
            error: None,
        },
        PlayerEvent::Failed(error) => CoreEvent::Player {
            kind: "failed".to_owned(),
            state: None,
            position_ms: None,
            duration_ms: None,
            error: Some(error),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_config() -> CoreConfig {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let base = std::env::temp_dir().join(format!(
            "infi-g-core-{}-{stamp}-{unique}",
            std::process::id()
        ));
        CoreConfig::new(base.join("data"), base.join("logs"))
    }

    #[test]
    fn open_close_twice_on_the_same_dirs() {
        let config = temp_config();
        let core = Core::open(config.clone()).expect("open 1");
        core.close();
        let core = Core::open(config.clone()).expect("open 2");
        core.close();
    }

    fn close_off_thread(core: Core) {
        std::thread::spawn(move || core.close())
            .join()
            .expect("close thread");
    }

    #[tokio::test]
    async fn settings_round_trip_through_core() {
        let core = Core::open_async(temp_config()).await.expect("open");
        let mut settings = core.settings_snapshot();
        settings.online_lyrics = false;
        core.settings_save(settings.clone()).await.expect("save");
        assert_eq!(core.settings_snapshot(), settings);
        close_off_thread(core);
    }

    #[test]
    fn call_from_plain_thread_without_runtime() {
        let core = Core::open(temp_config()).expect("open");
        let core_ref = &core;
        let result = std::thread::scope(|scope| {
            scope.spawn(|| core_ref.settings_snapshot()).join()
        });
        assert!(result.is_ok());
        core.close();
    }

    #[tokio::test]
    async fn call_from_inside_another_executor() {
        let core = Core::open_async(temp_config()).await.expect("open");
        // This future runs on the test's runtime; Core spawns onto its own.
        let recent = core.library_recent(5).await.expect("recent");
        assert!(recent.is_empty());
        close_off_thread(core);
    }

    #[tokio::test]
    async fn preset_gate_respects_low_tier() {
        let core = Core::open_async(temp_config()).await.expect("open");
        let mut settings = core.settings_snapshot();
        settings.audio_quality = crate::settings::AudioQuality::Low;
        core.settings_save(settings).await.expect("save");
        let applied = core.player_set_preset(AudioPreset::Nightcore, false);
        assert_eq!(applied, AudioPreset::Default, "Performance tier ignores presets");
        close_off_thread(core);
    }

    #[test]
    fn event_queue_bounded_drops_oldest_with_counter() {
        let queue = Arc::new(Mutex::new(EventQueue {
            events: VecDeque::new(),
            dropped: 0,
        }));
        for _ in 0..(EVENT_CAPACITY + 5) {
            push_event(&queue, CoreEvent::Dropped { count: 0 });
        }
        let held = queue.lock().expect("lock");
        assert_eq!(held.events.len(), EVENT_CAPACITY);
        assert_eq!(held.dropped, 5);
    }

    #[tokio::test]
    async fn queue_ops_persist_and_restore() {
        let config = temp_config();
        let core = Core::open_async(config.clone()).await.expect("open");
        core.queue_replace(
            vec![
                QueueItem::new("yt:1", "One", "A", 100_000),
                QueueItem::new("yt:2", "Two", "B", 100_000),
            ],
            0,
        )
        .await
        .expect("replace");
        let _ = core.queue_next().await.expect("next");
        assert_eq!(
            core.queue_current().map(|item| item.id),
            Some("yt:2".to_owned())
        );
        close_off_thread(core);

        let reopened = Core::open_async(config).await.expect("reopen");
        assert_eq!(
            reopened.queue_current().map(|item| item.id),
            Some("yt:2".to_owned()),
            "queue snapshot restored"
        );
        close_off_thread(reopened);
    }
}
