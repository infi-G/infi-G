//! Headless harness (B7 preparation): drive the whole backend with no
//! UI — resolve, play, queue persistence, library, lyrics, metadata,
//! downloads, scrobbling, settings. Manual only (network + audio
//! device), never CI. Each step is best-effort: a failure prints and
//! the harness continues. Set `INFI_G_HARNESS_DOWNLOAD=1` to also run
//! a real download of the resolved stream, and
//! `INFI_G_LISTENBRAINZ_TOKEN` to drain pending scrobbles for real.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use infi_g_core::db::Database;
use infi_g_core::downloads::{DownloadRequest, DownloadService, DownloadSource};
use infi_g_core::library::model::LibraryTrack;
use infi_g_core::library::store::{
    add_to_playlist, create_playlist, list_liked, list_recent, set_liked, upsert_track,
};
use infi_g_core::library::LibraryService;
use infi_g_core::logging::{flush_tracing, install_tracing, LogLevel, LogWriter};
use infi_g_core::lyrics::providers::default_providers as lyrics_providers;
use infi_g_core::lyrics::{LyricsOutcome, LyricsQuery, LyricsService};
use infi_g_core::metadata::providers::{
    CoverArtArchiveProvider, CoverArtProvider, DeezerProvider, ItunesProvider,
    MusicBrainzProvider,
};
use infi_g_core::metadata::{MetadataProvider, MetadataQuery, MetadataService};
use infi_g_core::playback::{Player, PlayerEvent, Queue, RepeatMode};
use infi_g_core::settings::load_settings;
use infi_g_core::streaming::{
    default_sources, now_unix, ChainRefresher, InnertubeSource, ResolveChain, StreamCache,
};

type StepResult = Result<(), Box<dyn std::error::Error>>;

fn step(name: &str, result: StepResult) {
    match result {
        Ok(()) => println!("STEP {name}: ok"),
        Err(error) => println!("STEP {name}: FAILED ({error})"),
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let video_id = std::env::args().nth(1).unwrap_or_else(|| "dQw4w9WgXcQ".into());
    let title = std::env::args().nth(2).unwrap_or_else(|| "Never Gonna Give You Up".into());
    let artist = std::env::args().nth(3).unwrap_or_else(|| "Rick Astley".into());
    let duration_ms: i64 = std::env::args()
        .nth(4)
        .and_then(|value| value.parse().ok())
        .unwrap_or(213_000);
    let play_seconds: u64 = std::env::args().nth(5).and_then(|v| v.parse().ok()).unwrap_or(3);

    let log_dir = std::env::var("INFI_G_LOG_DIR").unwrap_or_else(|_| ".".to_owned());
    let writer = Arc::new(LogWriter::new(&log_dir, cfg!(target_os = "android"))?);
    writer.set_level(LogLevel::Info);
    install_tracing(Arc::clone(&writer), LogLevel::Info);

    let db_path =
        std::env::var("INFI_G_HARNESS_DB").unwrap_or_else(|_| "target/tmp/harness.db".to_owned());
    let db = Database::connect(&db_path).await?;
    let now = now_unix();

    // --- Resolve + play -------------------------------------------------
    let session = InnertubeSource::session().await?;
    let cache = StreamCache::new(db.clone());
    let chain = Arc::new(ResolveChain::new(default_sources().await?));
    let resolved_url: Arc<std::sync::Mutex<Option<String>>> = Arc::new(std::sync::Mutex::new(None));
    let actual_duration_ms = Arc::new(std::sync::Mutex::new(duration_ms));
    {
        let resolved_url = Arc::clone(&resolved_url);
        let actual_duration_ms = Arc::clone(&actual_duration_ms);
        let chain = Arc::clone(&chain);
        let cache = cache.clone();
        let video_id = video_id.clone();
        step("resolve+play", async move {
            let resolved = chain.resolve(&cache, &video_id).await?;
            println!("  client={} format_hint_len={}", resolved.client, resolved.url.len());
            *resolved_url.lock().expect("url lock") = Some(resolved.url.clone());
            let refresher = Arc::new(ChainRefresher::new(
                Arc::clone(&chain),
                cache,
                tokio::runtime::Handle::current(),
            ));
            let player = Player::start(refresher)?;
            player.load(video_id.clone(), resolved.url.clone());
            player.play();
            let deadline = Instant::now() + Duration::from_secs(play_seconds + 15);
            let mut loaded_at: Option<Instant> = None;
            while Instant::now() < deadline {
                while let Some(event) = player.poll() {
                    match event {
                        PlayerEvent::Loaded { duration_ms, .. } => {
                            println!("  loaded: {duration_ms} ms");
                            *actual_duration_ms.lock().expect("dur lock") = duration_ms as i64;
                            loaded_at = Some(Instant::now());
                        }
                        PlayerEvent::Failed(error) => return Err(error.into()),
                        _ => {}
                    }
                }
                if loaded_at.is_some_and(|start| start.elapsed() >= Duration::from_secs(play_seconds)) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            println!("  position after play: {} ms", player.position_ms());
            player.stop();
            Ok(())
        }.await);
    }

    // --- Queue persistence ---------------------------------------------
    let library = LibraryService::new(db.clone());
    step("queue", async {
        let mut queue = Queue::with_seed(42);
        queue.replace(
            vec![
                infi_g_core::playback::QueueItem::new(
                    format!("yt:{video_id}"), title.clone(), artist.clone(), duration_ms as u64,
                ),
                infi_g_core::playback::QueueItem::new("yt:second", "Second", "Artist", 180_000),
            ],
            0,
        );
        queue.set_shuffle(true);
        queue.set_repeat(RepeatMode::All);
        let current_before = queue.current().map(|item| item.id.clone());
        library.save_queue(&queue, now).await?;
        let restored = library.load_queue().await?;
        println!(
            "  current before={current_before:?} restored={:?} shuffle={}",
            restored.current().map(|item| item.id.clone()),
            restored.shuffle()
        );
        Ok(())
    }.await);

    // --- Library ---------------------------------------------------------
    let track = LibraryTrack {
        album: None,
        isrc: None,
        video_id: Some(video_id.clone()),
        release_year: None,
        genre: None,
        explicit: false,
        artwork_250: None,
        ..LibraryTrack::new(
            format!("yt:{video_id}"),
            title.clone(),
            artist.clone(),
            duration_ms,
            "ytm",
        )
    };
    step("library", async {
        upsert_track(&db, &track, now).await?;
        let playlist_id = create_playlist(&db, "Harness Mix", None, now).await?;
        add_to_playlist(&db, playlist_id, &track.id, now).await?;
        set_liked(&db, &track.id, true, now).await?;
        library
            .record_track_ended(&track.id, now, duration_ms, Some(duration_ms), false)
            .await?;
        println!(
            "  liked={} recent={}",
            list_liked(&db).await?.len(),
            list_recent(&db, 5).await?.len()
        );
        Ok(())
    }.await);

    // --- Lyrics ------------------------------------------------------------
    step("lyrics", async {
        let service = LyricsService::new(db.clone(), lyrics_providers(session.clone()));
        let query = LyricsQuery {
            track_id: format!("yt:{video_id}"),
            title: title.clone(),
            artists: vec![artist.clone()],
            album: None,
            audio_ms: Some(*actual_duration_ms.lock().expect("dur lock")),
            metadata_ms: Some(duration_ms),
        };
        match service.get(&query, &AtomicBool::new(false)).await {
            LyricsOutcome::Won { winner, .. } => {
                println!("  winner={} score={:?} lines={}", winner.provenance.provider, winner.score.map(|s| s.total), winner.lines.len());
            }
            other => println!("  outcome={}", match other {
                LyricsOutcome::Instrumental { .. } => "instrumental",
                LyricsOutcome::NoLyrics { .. } => "no lyrics",
                LyricsOutcome::Cancelled => "cancelled",
                LyricsOutcome::Won { .. } => unreachable!(),
            }),
        }
        service.await_background().await;
        Ok(())
    }.await);

    // --- Metadata ----------------------------------------------------------
    step("metadata", async {
        let providers: Vec<Arc<dyn MetadataProvider>> = vec![
            Arc::new(DeezerProvider::new()),
            Arc::new(ItunesProvider::new()),
            Arc::new(MusicBrainzProvider::new()),
        ];
        let service = MetadataService::new(
            db.clone(),
            providers,
            Some(Arc::new(CoverArtArchiveProvider::new()) as Arc<dyn CoverArtProvider>),
        );
        let query = MetadataQuery {
            track_id: format!("yt:{video_id}"),
            title: title.clone(),
            artists: vec![artist.clone()],
            duration_ms: Some(*actual_duration_ms.lock().expect("dur lock")),
            isrc: None,
        };
        let record = service.get(&query).await;
        println!(
            "  filled={} album={:?} genres={:?} artwork={}",
            record.fields.filled_count(),
            record.fields.album,
            record.fields.genres,
            record.fields.artwork.len()
        );
        service.await_background().await;
        Ok(())
    }.await);

    // --- Downloads -----------------------------------------------------------
    step("downloads", async {
        let service = DownloadService::new(db.clone());
        let jobs = service.list_jobs().await?;
        println!("  jobs recorded: {}", jobs.len());
        if std::env::var_os("INFI_G_HARNESS_DOWNLOAD").is_some() {
            let resolved = resolved_url.lock().expect("url lock").clone();
            if let Some(url) = resolved {
                let job = service
                    .download(
                        &DownloadRequest {
                            track: track.clone(),
                            source: DownloadSource::Url(url),
                            dest_dir: std::path::PathBuf::from("target/tmp/harness-downloads"),
                            format: infi_g_core::downloads::DownloadFormat::M4a,
                        },
                        now,
                    )
                    .await?;
                println!("  download status={:?} size={}", job.status, job.file_size);
            }
        }
        Ok(())
    }.await);

    // --- Scrobbling ------------------------------------------------------------
    step("scrobble", async {
        match std::env::var("INFI_G_LISTENBRAINZ_TOKEN") {
            Ok(token) if !token.trim().is_empty() => {
                let client = infi_g_core::scrobble::ListenBrainzClient::new(token);
                let report = client.drain(&db, now).await?;
                println!("  sent={} skipped={} remaining={}", report.sent, report.skipped_missing_track, report.remaining);
            }
            _ => {
                let pending = infi_g_core::library::store::pending_scrobbles(&db).await?;
                println!("  pending={} (set INFI_G_LISTENBRAINZ_TOKEN to drain)", pending.len());
            }
        }
        Ok(())
    }.await);

    // --- Settings ---------------------------------------------------------------
    step("settings", async {
        let settings = load_settings(&db).await?;
        println!("  {:?}", settings);
        Ok(())
    }.await);

    flush_tracing(Duration::from_secs(2));
    Ok(())
}
