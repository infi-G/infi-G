//! Live lyrics probe (DECISION #27, B4.1) through `Core`
//! (DECISION #32): run the fan-out for 10 real tracks of different
//! languages and eras. One-off and run by hand, never by CI;
//! per-provider detail lands in `infi-g.log` under `INFI_G_LOG_DIR`.
//! Durations here are metadata lengths; the senior #27 follow-up
//! reruns two tracks with resolved-stream durations via `Core`.

use std::path::PathBuf;

use infi_g_core::{Core, CoreConfig, LyricsOutcome, LyricsQuery};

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
    let data_dir = std::env::var_os("INFI_G_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/lyrics-data"));
    let log_dir = std::env::var_os("INFI_G_LOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/lyrics-logs"));
    let core = Core::open_async(CoreConfig::new(data_dir, log_dir)).await?;

    for track in &TRACKS {
        let query = LyricsQuery {
            track_id: format!("yt:{}", track.video_id),
            title: track.title.to_owned(),
            artists: vec![track.artist.to_owned()],
            album: None,
            audio_ms: None,
            metadata_ms: Some(track.duration_s * 1_000),
        };
        let outcome = core.lyrics_get(query).await?;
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

    core.await_background().await;
    tokio::task::spawn_blocking(move || core.close())
        .await
        .expect("close task");
    Ok(())
}
