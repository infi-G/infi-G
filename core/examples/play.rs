//! Live playback smoke test: resolve a track and play it for a few seconds.
//!
//! ```bash
//! cargo run --example play -- dQw4w9WgXcQ 10
//! ```
//!
//! Needs network and an audio output device. Prints the playback events; a
//! moving position proves the sound card consumed decoded frames.

use std::sync::Arc;
use std::time::{Duration, Instant};

use infi_g_core::db::Database;
use infi_g_core::logging::{flush_tracing, install_tracing, LogLevel, LogWriter};
use infi_g_core::playback::{Player, PlayerEvent};
use infi_g_core::streaming::{default_sources, ChainRefresher, ResolveChain, StreamCache};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let track_id = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "dQw4w9WgXcQ".into());
    let seconds: u64 = std::env::args()
        .nth(2)
        .and_then(|value| value.parse().ok())
        .unwrap_or(10);
    // Optional third argument: seek here halfway through the run.
    let seek_to: Option<u64> = std::env::args().nth(3).and_then(|value| value.parse().ok());
    // Optional fourth argument: issue a mid-track seek after this many seconds
    // of playback (acceptance check for DECISION #14).
    let seek_after: Option<u64> = std::env::args().nth(4).and_then(|value| value.parse().ok());

    // Connect `tracing` events to the log files (DECISION #26) so the
    // engine's "loaded in ... ms" INFO line lands in infi-g.log.
    let log_dir = std::env::var("INFI_G_LOG_DIR").unwrap_or_else(|_| ".".to_owned());
    let log_writer = Arc::new(LogWriter::new(&log_dir, cfg!(target_os = "android"))?);
    log_writer.set_level(LogLevel::Info);
    install_tracing(Arc::clone(&log_writer), LogLevel::Info);

    // Test-only knob (DECISION #16): force the resolve chain's Opus pass so a
    // real WebM/Opus stream can be exercised. Compiled only with the
    // `test-knob` feature, which no production build enables.
    #[cfg(feature = "test-knob")]
    if std::env::var_os("INFI_G_TEST_OPUS_ONLY").is_some() {
        infi_g_core::streaming::force_opus_for_tests(true);
        println!("knob:   forcing the Opus pass (DECISION #16 live proof)");
    }

    let db = Database::connect("infi-g-smoke.db").await?;
    let cache = StreamCache::new(db);

    let sources = default_sources().await?;
    let chain = Arc::new(ResolveChain::new(sources));
    let resolved = chain.resolve(&cache, &track_id).await?;

    println!("track:  {track_id}");
    println!("client: {}", resolved.client);
    println!("format: {}", format_hint(&resolved.url));
    println!("url:    {} bytes", resolved.url.len());

    let refresher = Arc::new(ChainRefresher::new(
        Arc::clone(&chain),
        cache.clone(),
        tokio::runtime::Handle::current(),
    ));

    let player = Player::start(refresher)?;
    let load_started = Instant::now();
    player.load(track_id.clone(), resolved.url.clone());

    // Issue #11 DECISION smoke test: seek immediately after `load()`, while the
    // loader is still running, then play. The engine must apply the seek before
    // the first audible sample. With a fourth argument this is skipped so the
    // seek happens mid-track instead (DECISION #14 check).
    if seek_after.is_none() {
        if let Some(target) = seek_to {
            println!("seek -> {:.1} s (before Loaded)", target as f64 / 1000.0);
            player.seek(target);
        }
    }

    player.play();
    let mut playback_started: Option<Instant> = None;

    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut last_printed = u64::MAX;
    let mut mid_seek_done = false;

    while Instant::now() < deadline {
        if let (Some(after), Some(target), false) = (seek_after, seek_to, mid_seek_done) {
            if playback_started.is_some_and(|start| start.elapsed() >= Duration::from_secs(after))
            {
                println!(
                    "mid-track seek -> {:.1} s from {:.1} s",
                    target as f64 / 1000.0,
                    player.position_ms() as f64 / 1000.0
                );
                player.seek(target);
                mid_seek_done = true;
            }
        }
        while let Some(event) = player.poll() {
            match event {
                PlayerEvent::Loaded {
                    duration_ms,
                    sample_rate,
                    channels,
                } => println!(
                    "loaded after {:.2} s: {:.1} s at {sample_rate} Hz, {channels} ch",
                    load_started.elapsed().as_secs_f64(),
                    duration_ms as f64 / 1000.0
                ),
                PlayerEvent::State(state) => println!("state:  {}", state.as_str()),
                PlayerEvent::Progress {
                    position_ms,
                    duration_ms,
                } => {
                    if position_ms > 0 && playback_started.is_none() {
                        playback_started = Some(Instant::now());
                    }
                    let second = position_ms / 1000;
                    if second != last_printed {
                        last_printed = second;
                        println!(
                            "at {:>5.1} s / {:.1} s (wall {:.1} s)",
                            position_ms as f64 / 1000.0,
                            duration_ms as f64 / 1000.0,
                            playback_started.map_or(0.0, |s| s.elapsed().as_secs_f64())
                        );
                    }
                }
                PlayerEvent::Ended => {
                    println!("ended");
                    break;
                }
                PlayerEvent::Failed(error) => {
                    println!("failed: {error}");
                    break;
                }
            }
        }

        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    println!(
        "final: {} at {:.1} s",
        player.state().as_str(),
        player.position_ms() as f64 / 1000.0
    );

    // Live-check probe (DECISION #26): with INFI_G_PLAY_PROBE_WARN set, load
    // an unroutable URL so the engine emits its WARN ("playback failed"),
    // which the subscriber mirrors into errors.log.
    if std::env::var_os("INFI_G_PLAY_PROBE_WARN").is_some() {
        player.load("yt:probe".to_owned(), "http://127.0.0.1:9/nope".to_owned());
        tokio::time::sleep(Duration::from_secs(4)).await;
    }

    player.stop();
    flush_tracing(Duration::from_secs(2));

    Ok(())
}

/// Container the resolved URL advertises. The chain returns one stream with no
/// format tag (DECISION #16); `googlevideo` URLs carry the mime type, so the
/// smoke test can report which pass produced it.
fn format_hint(url: &str) -> &'static str {
    if url.contains("mime=audio%2Fwebm") || url.contains("mime=audio/webm") {
        "WebM/Opus"
    } else if url.contains("mime=audio%2Fmp4") || url.contains("mime=audio/mp4") {
        "MP4/AAC"
    } else {
        "unknown container"
    }
}
