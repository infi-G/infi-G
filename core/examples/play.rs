//! Live playback smoke test through `Core` (DECISION #32): resolve a
//! track and play it for a few seconds.
//!
//! ```bash
//! cargo run --example play -- dQw4w9WgXcQ 10
//! ```
//!
//! Needs network and an audio output device. Prints the playback
//! events; a moving position proves the sound card consumed decoded
//! frames.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use infi_g_core::{Core, CoreConfig, CoreEvent};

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
    // Optional fourth argument: issue a mid-track seek after this many
    // seconds of playback (acceptance check for DECISION #14).
    let seek_after: Option<u64> = std::env::args().nth(4).and_then(|value| value.parse().ok());

    // Test-only knob (DECISION #16): force the resolve chain's Opus
    // pass so a real WebM/Opus stream can be exercised. Compiled only
    // with the `test-knob` feature, which no production build enables.
    #[cfg(feature = "test-knob")]
    if std::env::var_os("INFI_G_TEST_OPUS_ONLY").is_some() {
        infi_g_core::force_opus_for_tests(true);
        println!("knob:   forcing the Opus pass (DECISION #16 live proof)");
    }

    let data_dir = std::env::var_os("INFI_G_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/play-data"));
    let log_dir = std::env::var_os("INFI_G_LOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/play-logs"));
    let core = Core::open_async(CoreConfig::new(data_dir, log_dir)).await?;

    let url = core.resolve_url(&track_id).await?;
    println!("track:  {track_id}");
    println!("format: {}", format_hint(&url));
    println!("url:    {} bytes", url.len());

    let load_started = Instant::now();
    core.resolve_and_load(&track_id).await?;

    // Issue #11 DECISION smoke test: seek immediately after load,
    // while the loader is still running, then play. The engine must
    // apply the seek before the first audible sample. With a fourth
    // argument this is skipped so the seek happens mid-track instead
    // (DECISION #14 check).
    if seek_after.is_none() {
        if let Some(target) = seek_to {
            println!("seek -> {:.1} s (before Loaded)", target as f64 / 1000.0);
            core.player_seek(target);
        }
    }

    core.player_play();
    let mut playback_started: Option<Instant> = None;

    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut last_printed = u64::MAX;
    let mut mid_seek_done = false;

    while Instant::now() < deadline {
        if let (Some(after), Some(target), false) = (seek_after, seek_to, mid_seek_done) {
            if playback_started.is_some_and(|start| start.elapsed() >= Duration::from_secs(after)) {
                println!(
                    "mid-track seek -> {:.1} s from {:.1} s",
                    target as f64 / 1000.0,
                    core.player_position_ms() as f64 / 1000.0
                );
                core.player_seek(target);
                mid_seek_done = true;
            }
        }
        for event in core.poll_events() {
            match event {
                CoreEvent::Player {
                    kind,
                    duration_ms: Some(duration_ms),
                    ..
                } if kind == "loaded" => println!(
                    "loaded after {:.2} s: {:.1} s",
                    load_started.elapsed().as_secs_f64(),
                    duration_ms as f64 / 1000.0
                ),
                CoreEvent::Player {
                    kind,
                    state: Some(state),
                    ..
                } if kind == "state" => {
                    println!("state:  {state}")
                }
                CoreEvent::Player {
                    kind,
                    position_ms: Some(position_ms),
                    duration_ms,
                    ..
                } if kind == "progress" => {
                    if position_ms > 0 && playback_started.is_none() {
                        playback_started = Some(Instant::now());
                    }
                    let second = position_ms / 1000;
                    if second != last_printed {
                        last_printed = second;
                        println!(
                            "at {:>5.1} s / {:.1} s (wall {:.1} s)",
                            position_ms as f64 / 1000.0,
                            duration_ms.unwrap_or_default() as f64 / 1000.0,
                            playback_started.map_or(0.0, |s| s.elapsed().as_secs_f64())
                        );
                    }
                }
                CoreEvent::Player { kind, .. } if kind == "ended" => {
                    println!("ended");
                }
                CoreEvent::Player {
                    kind,
                    error: Some(error),
                    ..
                } if kind == "failed" => {
                    println!("failed: {error}");
                }
                _ => {}
            }
        }

        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    println!(
        "final: {} at {:.1} s",
        core.player_state().as_str(),
        core.player_position_ms() as f64 / 1000.0
    );

    // Live-check probe (DECISION #26): with INFI_G_PLAY_PROBE_WARN set,
    // load an unroutable URL so the engine emits its WARN ("playback
    // failed"), which the subscriber mirrors into errors.log.
    if std::env::var_os("INFI_G_PLAY_PROBE_WARN").is_some() {
        core.player_load("yt:probe", "http://127.0.0.1:9/nope");
        tokio::time::sleep(Duration::from_secs(4)).await;
    }

    tokio::task::spawn_blocking(move || core.close())
        .await
        .expect("close task");
    Ok(())
}

/// Container the resolved URL advertises. The chain returns one stream
/// with no format tag (DECISION #16); `googlevideo` URLs carry the mime
/// type, so the smoke test can report which pass produced it.
fn format_hint(url: &str) -> &'static str {
    if url.contains("mime=audio%2Fwebm") || url.contains("mime=audio/webm") {
        "WebM/Opus"
    } else if url.contains("mime=audio%2Fmp4") || url.contains("mime=audio/mp4") {
        "MP4/AAC"
    } else {
        "unknown container"
    }
}
