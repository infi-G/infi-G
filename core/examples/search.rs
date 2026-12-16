//! Live smoke test: search YouTube Music through `Core`
//! (DECISION #32) and print one page of results.
//!
//! ```bash
//! cargo run --example search -- arijit singh
//! ```
//!
//! Needs network. Prints the local first paint, the suggestion count,
//! the first ten hits with their namespaced ids, the reported
//! durations, whether a continuation token came back, and the
//! first/second page counts for the albums, artists and playlists
//! groups.

use std::path::PathBuf;

use infi_g_core::{Core, CoreConfig};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let query = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let query = if query.trim().is_empty() {
        "arijit singh".to_owned()
    } else {
        query
    };

    let data_dir = std::env::var_os("INFI_G_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/search-data"));
    let log_dir = std::env::var_os("INFI_G_LOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/search-logs"));
    let core = Core::open_async(CoreConfig::new(data_dir, log_dir)).await?;
    println!("session ready");

    let local = core.search_local(&query).await?;
    println!("local paint: {} hits", local.len());

    let suggestions = core.search_suggestions(&query).await?;
    println!("query:       {query}");
    println!("suggestions: {}", suggestions.len());
    for suggestion in suggestions.iter().take(5) {
        println!("  - {suggestion}");
    }

    let page = core.search_songs(&query).await?;
    println!(
        "hits:        {} (continuation: {})",
        page.hits.len(),
        page.continuation.is_some()
    );
    println!("missing duration: {}", page.hits.iter().filter(|h| h.duration_ms == 0).count());

    for (i, hit) in page.hits.iter().take(10).enumerate() {
        println!(
            "  [{:2}] {} — {} [{}] {:02}:{:02}{}",
            i + 1,
            hit.title,
            hit.artist,
            hit.id,
            hit.duration_ms / 60_000,
            (hit.duration_ms / 1_000) % 60,
            if hit.explicit { " (explicit)" } else { "" }
        );
    }

    if let Some(token) = page.continuation.as_deref() {
        let next = core.search_more(&query, token).await?;
        println!("page 2:      {} hits", next.hits.len());
    }

    let results = core.search_all(&query).await?;
    println!(
        "all groups:  songs {}, albums {}, artists {}, playlists {} (continuation: {}, local: {})",
        results.songs.len(),
        results.albums.len(),
        results.artists.len(),
        results.playlists.len(),
        results.continuation.is_some(),
        results.local
    );
    if let Some(album) = results.albums.first() {
        println!(
            "  album:     {} — {} ({}, {} tracks) [{}]",
            album.title,
            album.artist.as_deref().unwrap_or("unknown artist"),
            album.year.as_deref().unwrap_or("year unknown"),
            album
                .track_count
                .map(|n| n.to_string())
                .unwrap_or_else(|| "?".to_owned()),
            album.browse_id
        );
    }
    if let Some(artist) = results.artists.first() {
        println!(
            "  artist:    {} ({}) [{}]",
            artist.name,
            artist.subscribers.as_deref().unwrap_or("subscribers unknown"),
            artist.browse_id
        );
    }
    if let Some(playlist) = results.playlists.first() {
        println!(
            "  playlist:  {} — {} ({} tracks) [{}]",
            playlist.title,
            playlist.author.as_deref().unwrap_or("unknown author"),
            playlist
                .track_count
                .map(|n| n.to_string())
                .unwrap_or_else(|| "?".to_owned()),
            playlist.browse_id
        );
    }

    // Group pagination probe (DECISION #21, B3.1): each group is
    // reported independently so one unpageable group does not hide
    // the others.
    match core.search_albums(&query).await {
        Ok(page) => {
            println!(
                "albums p1:   {} hits (continuation: {}, local: {})",
                page.hits.len(),
                page.continuation.is_some(),
                page.local
            );
            if let Some(token) = page.continuation.as_deref() {
                match core.search_more_albums(&query, token).await {
                    Ok(next) => println!(
                        "albums p2:   {} hits (continuation: {}, local: {})",
                        next.hits.len(),
                        next.continuation.is_some(),
                        next.local
                    ),
                    Err(error) => println!("albums p2:   error {error}"),
                }
            }
        }
        Err(error) => println!("albums p1:   error {error}"),
    }

    match core.search_artists(&query).await {
        Ok(page) => {
            println!(
                "artists p1:  {} hits (continuation: {}, local: {})",
                page.hits.len(),
                page.continuation.is_some(),
                page.local
            );
            if let Some(token) = page.continuation.as_deref() {
                match core.search_more_artists(&query, token).await {
                    Ok(next) => println!(
                        "artists p2:  {} hits (continuation: {}, local: {})",
                        next.hits.len(),
                        next.continuation.is_some(),
                        next.local
                    ),
                    Err(error) => println!("artists p2:  error {error}"),
                }
            }
        }
        Err(error) => println!("artists p1:  error {error}"),
    }

    match core.search_playlists(&query).await {
        Ok(page) => {
            println!(
                "playlists p1: {} hits (continuation: {}, local: {})",
                page.hits.len(),
                page.continuation.is_some(),
                page.local
            );
            if let Some(token) = page.continuation.as_deref() {
                match core.search_more_playlists(&query, token).await {
                    Ok(next) => println!(
                        "playlists p2: {} hits (continuation: {}, local: {})",
                        next.hits.len(),
                        next.continuation.is_some(),
                        next.local
                    ),
                    Err(error) => println!("playlists p2: error {error}"),
                }
            }
        }
        Err(error) => println!("playlists p1: error {error}"),
    }

    tokio::task::spawn_blocking(move || core.close())
        .await
        .expect("close task");
    Ok(())
}
