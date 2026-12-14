//! Live smoke test: fetch the home, charts and moods/genres browse feeds
//! through the cached `BrowseService` and print shelf/item counts plus
//! cache flags (DECISION #21, B3.2/B3.3).
//!
//! ```bash
//! INFI_G_LOG_DIR=target/tmp/browse cargo run --example browse
//! ```
//!
//! Needs network on a cold cache. A second run answers fresh entries from
//! `browse_cache` in `infi-g-browse-smoke.db` with no requests. Point
//! `INFI_G_LOG_DIR` at a scratch directory to keep the log out of the
//! repository root.

use std::sync::Arc;

use infi_g_core::db::Database;
use infi_g_core::logging::{flush_tracing, install_tracing, LogLevel, LogWriter};
use infi_g_core::streaming::{BrowseService, InnertubeSource};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let session = InnertubeSource::session().await?;
    println!("session ready");

    let log_dir = std::env::var("INFI_G_LOG_DIR").unwrap_or_else(|_| ".".to_owned());
    let writer = Arc::new(LogWriter::new(&log_dir, cfg!(target_os = "android"))?);
    writer.set_level(LogLevel::Info);
    install_tracing(Arc::clone(&writer), LogLevel::Info);

    let db = Database::connect("infi-g-browse-smoke.db").await?;
    let browse = BrowseService::new(db, session, Some(writer));

    for (label, result) in [
        ("home", browse.feed(infi_g_core::streaming::BrowseKind::Home).await),
        (
            "charts",
            browse.feed(infi_g_core::streaming::BrowseKind::Charts).await,
        ),
        (
            "moods",
            browse
                .feed(infi_g_core::streaming::BrowseKind::MoodsGenres)
                .await,
        ),
    ] {
        match result {
            Ok(result) => {
                let feed = &result.feed;
                let items: usize = feed.shelves.iter().map(|s| s.items.len()).sum();
                println!(
                    "{label}: {} shelves, {items} items (continuation: {}, unknown: {}, stale: {}, offline: {}, cache: {})",
                    feed.shelves.len(),
                    feed.continuation.is_some(),
                    feed.unknown_shelves,
                    result.stale,
                    result.offline,
                    result.from_cache
                );
                if let Some(shelf) = feed.shelves.first() {
                    println!(
                        "  first shelf: {:?} [{}] {} items",
                        shelf.title,
                        shelf.kind.as_str(),
                        shelf.items.len()
                    );
                }
            }
            Err(error) => println!("{label}: error {error}"),
        }
    }

    browse.await_background().await;
    flush_tracing(std::time::Duration::from_secs(2));
    Ok(())
}
