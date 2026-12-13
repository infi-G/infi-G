//! Live smoke test: fetch the home, charts and moods/genres browse feeds
//! and print their shelf/item counts (DECISION #21, B3.2).
//!
//! ```bash
//! INFI_G_LOG_DIR=target/tmp/browse cargo run --example browse
//! ```
//!
//! Needs network. Prints one line per feed plus the first shelf title and
//! item count per feed. Unknown-shelf skips are counted in the feed and
//! logged under the `browse` category in the log directory.

use std::sync::Arc;

use infi_g_core::logging::{LogLevel, LogWriter};
use infi_g_core::streaming::{InnertubeSource, MusicBrowse};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let session = InnertubeSource::session().await?;
    println!("session ready");

    let log_dir = std::env::var("INFI_G_LOG_DIR").unwrap_or_else(|_| ".".to_owned());
    let writer = Arc::new(LogWriter::new(&log_dir, cfg!(target_os = "android"))?);
    writer.set_level(LogLevel::Info);

    let browse = MusicBrowse::new(session, Some(writer));

    for (label, feed) in [
        ("home", browse.home().await),
        ("charts", browse.charts().await),
        ("moods", browse.moods_genres().await),
    ] {
        match feed {
            Ok(feed) => {
                let items: usize = feed.shelves.iter().map(|s| s.items.len()).sum();
                println!(
                    "{label}: {} shelves, {items} items (continuation: {}, unknown: {})",
                    feed.shelves.len(),
                    feed.continuation.is_some(),
                    feed.unknown_shelves
                );
                if let Some(shelf) = feed.shelves.first() {
                    println!(
                        "  first shelf: {:?} [{}] {} items",
                        shelf.title,
                        shelf.kind.as_str(),
                        shelf.items.len()
                    );
                    if let Some(item) = shelf.items.first() {
                        println!(
                            "  first item:  {:?} [{}] {}",
                            item.title,
                            item.kind.as_str(),
                            item.id
                        );
                    }
                }
            }
            Err(error) => println!("{label}: error {error}"),
        }
    }

    Ok(())
}
