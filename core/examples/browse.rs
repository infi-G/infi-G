//! Live smoke test: fetch the home, charts and moods/genres browse
//! feeds through `Core` (DECISION #32; feeds DECISION #21) and print
//! shelf/item counts plus cache flags.
//!
//! ```bash
//! cargo run --example browse
//! ```
//!
//! Needs network on a cold cache. A second run answers fresh entries
//! from the browse cache with no requests. `INFI_G_LOG_DIR` /
//! `INFI_G_DATA_DIR` point at scratch directories.

use std::path::PathBuf;

use infi_g_core::{BrowseKind, Core, CoreConfig};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = std::env::var_os("INFI_G_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/browse-data"));
    let log_dir = std::env::var_os("INFI_G_LOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/browse-logs"));
    let core = Core::open_async(CoreConfig::new(data_dir, log_dir)).await?;
    println!("session ready");

    for (label, kind) in [
        ("home", BrowseKind::Home),
        ("charts", BrowseKind::Charts),
        ("moods", BrowseKind::MoodsGenres),
    ] {
        match core.browse_feed(kind).await {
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

    core.await_background().await;
    tokio::task::spawn_blocking(move || core.close())
        .await
        .expect("close task");
    Ok(())
}
