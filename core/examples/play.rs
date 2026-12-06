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
use infi_g_core::playback::{Player, PlayerEvent};
use infi_g_core::streaming::{ChainRefresher, InnertubeSource, ResolveChain, StreamCache};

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

    let db = Database::connect("infi-g-smoke.db").await?;
    let cache = StreamCache::new(db);

    let sources = InnertubeSource::sources().await?;
    let chain = Arc::new(ResolveChain::new(sources));
    let resolved = chain.resolve(&cache, &track_id).await?;

    println!("track:  {track_id}");
    println!("client: {}", resolved.client);
    println!("url:    {} bytes", resolved.url.len());

    let refresher = Arc::new(ChainRefresher::new(
        Arc::clone(&chain),
        cache.clone(),
        tokio::runtime::Handle::current(),
    ));

    let player = Player::start(refresher)?;
    let load_started = Instant::now();
    player.load(track_id.clone(), resolved.url.clone());
    player.play();

    let deadline = Instant::now() + Duration::from_secs(seconds);
    let seek_at = Instant::now() + Duration::from_secs(seconds / 2);
    let mut seeked = false;
    let mut last_printed = u64::MAX;

    while Instant::now() < deadline {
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
                    let second = position_ms / 1000;
                    if second != last_printed {
                        last_printed = second;
                        println!(
                            "at {:>5.1} s / {:.1} s",
                            position_ms as f64 / 1000.0,
                            duration_ms as f64 / 1000.0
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

        if let Some(target) = seek_to {
            if !seeked && Instant::now() >= seek_at {
                seeked = true;
                println!("seek -> {:.1} s", target as f64 / 1000.0);
                player.seek(target);
                last_printed = u64::MAX;
            }
        }

        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    println!(
        "final: {} at {:.1} s",
        player.state().as_str(),
        player.position_ms() as f64 / 1000.0
    );

    player.stop();

    Ok(())
}
