//! Headless harness (DECISION #32 composition root): drives the whole
//! backend through `Core` only — no service construction outside the
//! core. Manual only (network + audio device), never CI. Each step is
//! best-effort: a failure prints and the harness continues. Set
//! `INFI_G_HARNESS_DOWNLOAD=1` to also run a real download of the
//! resolved stream, and `INFI_G_LISTENBRAINZ=1` +
//! `INFI_G_LISTENBRAINZ_TOKEN` to drain pending scrobbles for real
//! (the token enters `CoreConfig` in memory only, never persisted).

use std::sync::Mutex;
use std::time::{Duration, Instant};

use infi_g_core::playback::QueueItem;
use infi_g_core::{
    Core, CoreConfig, CoreEvent, DownloadFormat, DownloadRequest, DownloadSource, LibraryTrack,
    LyricsOutcome, LyricsQuery, MetadataQuery,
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

    let data_dir = std::env::var_os("INFI_G_DATA_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target/tmp/harness-data"));
    let log_dir = std::env::var_os("INFI_G_LOG_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target/tmp/harness-logs"));
    let mut config = CoreConfig::new(data_dir, log_dir);
    if let Some(path) = std::env::var_os("INFI_G_YTDLP") {
        config.yt_dlp_path = Some(std::path::PathBuf::from(path));
    }
    if std::env::var_os("INFI_G_LISTENBRAINZ").is_some() {
        config.listenbrainz_token = std::env::var("INFI_G_LISTENBRAINZ_TOKEN").ok();
    }
    let core = Core::open_async(config).await?;
    let actual_duration_ms = Mutex::new(duration_ms);

    // --- Resolve + play -------------------------------------------------
    {
        let core_ref = &core;
        let actual_duration_ms = &actual_duration_ms;
        let video_id = video_id.clone();
        step("resolve+play", async move {
            core_ref.resolve_and_load(&video_id).await?;
            core_ref.player_play();
            let deadline = Instant::now() + Duration::from_secs(play_seconds + 15);
            let mut loaded_at: Option<Instant> = None;
            while Instant::now() < deadline {
                for event in core_ref.poll_events() {
                    match event {
                        CoreEvent::Player { kind, duration_ms: Some(real_ms), .. }
                            if kind == "loaded" =>
                        {
                            println!("  loaded: {real_ms} ms");
                            *actual_duration_ms.lock().expect("dur lock") = real_ms as i64;
                            loaded_at = Some(Instant::now());
                        }
                        CoreEvent::Player { kind, error: Some(error), .. } if kind == "failed" => {
                            return Err(error.into());
                        }
                        _ => {}
                    }
                }
                if loaded_at.is_some_and(|start| start.elapsed() >= Duration::from_secs(play_seconds)) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            println!("  position after play: {} ms", core_ref.player_position_ms());
            core_ref.player_stop();
            Ok(())
        }.await);
    }

    // --- Queue persistence ---------------------------------------------
    // Shuffle/repeat controls are not on the Core surface yet; the
    // snapshot itself persists through queue_replace.
    step("queue", async {
        core.queue_replace(
            vec![
                QueueItem::new(format!("yt:{video_id}"), title.clone(), artist.clone(), duration_ms as u64),
                QueueItem::new("yt:second", "Second", "Artist", 180_000),
            ],
            0,
        )
        .await?;
        println!(
            "  current={:?} items={}",
            core.queue_current().map(|item| item.id),
            core.queue_items().len()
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
        core.library_upsert_track(&track).await?;
        let playlist_id = core.library_create_playlist("Harness Mix", None).await?;
        core.library_add_to_playlist(playlist_id, &track.id).await?;
        core.library_set_liked(&track.id, true).await?;
        core.library_record_track_ended(&track.id, duration_ms, Some(duration_ms), false).await?;
        println!(
            "  liked={} recent={}",
            core.library_list_liked().await?.len(),
            core.library_recent(5).await?.len()
        );
        Ok(())
    }.await);

    // --- Lyrics ------------------------------------------------------------
    step("lyrics", async {
        let query = LyricsQuery {
            track_id: format!("yt:{video_id}"),
            title: title.clone(),
            artists: vec![artist.clone()],
            album: None,
            audio_ms: Some(*actual_duration_ms.lock().expect("dur lock")),
            metadata_ms: Some(duration_ms),
        };
        match core.lyrics_get(query).await? {
            LyricsOutcome::Won { winner, .. } => {
                println!("  winner={} score={:?} lines={}", winner.provenance.provider, winner.score.map(|s| s.total), winner.lines.len());
            }
            LyricsOutcome::Instrumental { .. } => println!("  outcome=instrumental"),
            LyricsOutcome::NoLyrics { .. } => println!("  outcome=no lyrics"),
            LyricsOutcome::Cancelled => println!("  outcome=cancelled"),
        }
        Ok(())
    }.await);

    // --- Metadata ----------------------------------------------------------
    step("metadata", async {
        let query = MetadataQuery {
            track_id: format!("yt:{video_id}"),
            title: title.clone(),
            artists: vec![artist.clone()],
            duration_ms: Some(*actual_duration_ms.lock().expect("dur lock")),
            isrc: None,
        };
        let record = core.metadata_get(query).await?;
        println!(
            "  filled={} album={:?} genres={:?} artwork={}",
            record.fields.filled_count(),
            record.fields.album,
            record.fields.genres,
            record.fields.artwork.len()
        );
        Ok(())
    }.await);

    // --- Downloads -----------------------------------------------------------
    step("downloads", async {
        let jobs = core.downloads_list().await?;
        println!("  jobs recorded: {}", jobs.len());
        if std::env::var_os("INFI_G_HARNESS_DOWNLOAD").is_some() {
            let url = core.resolve_url(&video_id).await?;
            let job = core
                .downloads_download(DownloadRequest {
                    track: track.clone(),
                    source: DownloadSource::Url(url),
                    dest_dir: std::path::PathBuf::from("target/tmp/harness-downloads"),
                    format: DownloadFormat::M4a,
                })
                .await?;
            println!("  download status={:?} size={}", job.status, job.file_size);
        }
        Ok(())
    }.await);

    // --- Scrobbling ------------------------------------------------------------
    step("scrobble", async {
        let report = core.scrobble_listenbrainz_drain().await?;
        println!("  sent={} skipped={} remaining={}", report.sent, report.skipped_missing_track, report.remaining);
        Ok(())
    }.await);

    // --- Settings ---------------------------------------------------------------
    step("settings", async {
        println!("  {:?}", core.settings_snapshot());
        Ok(())
    }.await);

    step("events", async {
        println!("  drained={}", core.poll_events().len());
        Ok(())
    }.await);

    core.await_background().await;
    // close() blocks on runtime shutdown: run it off the harness runtime.
    tokio::task::spawn_blocking(move || core.close())
        .await
        .expect("close task");
    Ok(())
}
