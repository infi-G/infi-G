//! Live lyrics probe (DECISION #27, B4.1): run the fan-out for 10 real
//! tracks of different languages and eras. One-off and run by hand,
//! never by CI; the per-provider detail lands in `infi-g.log` through
//! the tracing subscriber when `INFI_G_LOG_DIR` is set.

use std::sync::atomic::AtomicBool;

use infi_g_core::db::Database;
use infi_g_core::logging::{flush_tracing, install_tracing, LogLevel, LogWriter};
use infi_g_core::lyrics::providers::default_providers;
use infi_g_core::lyrics::{LyricsOutcome, LyricsQuery, LyricsService};
use infi_g_core::streaming::InnertubeSource;

struct ProbeTrack {
    video_id: &'static str,
    title: &'static str,
    artist: &'static str,
    duration_s: i64,
}

const TRACKS: [ProbeTrack; 10] = [
    ProbeTrack { video_id: "dQw4w9WgXcQ", title: "Never Gonna Give You Up", artist: "Rick Astley", duration_s: 213 },
    ProbeTrack { video_id: "kJQP7kiw5Fk", title: "Despacito", artist: "Luis Fonsi", duration_s: 282 },
    ProbeTrack { video_id: "9bZkp7q19f0", title: "Gangnam Style", artist: "PSY", duration_s: 252 },
    ProbeTrack { video_id: "hTWKbfoikeg", title: "Smells Like Teen Spirit", artist: "Nirvana", duration_s: 279 },
    ProbeTrack { video_id: "fJ9rUzIMcZQ", title: "Bohemian Rhapsody", artist: "Queen", duration_s: 354 },
    ProbeTrack { video_id: "YQHsXMVTCx8", title: "Hello", artist: "Adele", duration_s: 295 },
    ProbeTrack { video_id: "Ugr4KKK_SqY", title: "Explorer", artist: "Justice", duration_s: 249 },
    ProbeTrack { video_id: "RgKAFK5djSk", title: "See You Again", artist: "Wiz Khalifa", duration_s: 237 },
    ProbeTrack { video_id: "pRpeEdMmmQ0", title: "Waka Waka (This Time for Africa)", artist: "Shakira", duration_s: 202 },
    ProbeTrack { video_id: "Zi_XLOBDo_Y", title: "Billie Jean", artist: "Michael Jackson", duration_s: 294 },
];

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let log_dir = std::env::var("INFI_G_LOG_DIR").unwrap_or_else(|_| ".".to_owned());
    let writer = std::sync::Arc::new(LogWriter::new(&log_dir, cfg!(target_os = "android"))?);
    writer.set_level(LogLevel::Info);
    install_tracing(std::sync::Arc::clone(&writer), LogLevel::Info);

    let db_path = std::env::var("INFI_G_LYRICS_DB")
        .unwrap_or_else(|_| "target/tmp/lyrics-probe.db".to_owned());
    let db = Database::connect(&db_path).await?;
    let session = InnertubeSource::session().await?;
    let service = LyricsService::new(db, default_providers(session));

    for track in &TRACKS {
        let query = LyricsQuery {
            track_id: format!("yt:{}", track.video_id),
            title: track.title.to_owned(),
            artists: vec![track.artist.to_owned()],
            album: None,
            audio_ms: None,
            metadata_ms: Some(track.duration_s * 1_000),
        };
        let outcome = service.get(&query, &AtomicBool::new(false)).await;
        match outcome {
            LyricsOutcome::Won { winner, runner_up, .. } => {
                let score = winner.score.map(|score| score.total).unwrap_or(-1);
                let first = winner.lines.first().map(|line| line.text.as_str()).unwrap_or("");
                println!(
                    "{} — {}: WINNER provider={} score={} granularity={:?} lines={} first={first:?}",
                    track.artist,
                    track.title,
                    winner.provenance.provider,
                    score,
                    winner.granularity,
                    winner.lines.len(),
                );
                if let Some(runner) = runner_up {
                    let runner_score = runner.score.map(|score| score.total).unwrap_or(-1);
                    println!(
                        "    runner-up provider={} score={}",
                        runner.provenance.provider, runner_score
                    );
                }
            }
            LyricsOutcome::Instrumental { .. } => {
                println!("{} — {}: INSTRUMENTAL", track.artist, track.title);
            }
            LyricsOutcome::NoLyrics { .. } => {
                println!("{} — {}: NO LYRICS", track.artist, track.title);
            }
            LyricsOutcome::Cancelled => {
                println!("{} — {}: CANCELLED", track.artist, track.title);
            }
        }
    }

    service.await_background().await;
    flush_tracing(std::time::Duration::from_secs(2));
    Ok(())
}
