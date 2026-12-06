//! Live smoke test: search YouTube Music and print one page of results.
//!
//! ```bash
//! cargo run --example search -- arijit singh
//! ```
//!
//! Needs network. Prints the local first paint, the suggestion count, the
//! first ten hits with their namespaced ids, the reported durations, and
//! whether a continuation token came back.

use infi_g_core::db::Database;
use infi_g_core::streaming::{InnertubeSource, SearchService};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let query = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let query = if query.trim().is_empty() {
        "arijit singh".to_owned()
    } else {
        query
    };

    let session = match InnertubeSource::session().await {
        Ok(session) => session,
        Err(error) => {
            println!("session failed: {error}");
            return Err(error.into());
        }
    };
    println!("session ready");

    // The same construction the UI uses: network search with the local
    // library as its offline fallback and a prefix cache.
    let db = Database::connect("infi-g-smoke.db").await?;
    let search = SearchService::from_session(session, db);

    let local = search.local(&query).await?;
    println!("local paint: {} hits", local.len());

    let suggestions = search.suggestions(&query).await?;
    println!("query:       {query}");
    println!("suggestions: {}", suggestions.len());
    for suggestion in suggestions.iter().take(5) {
        println!("  - {suggestion}");
    }

    let page = search.songs(&query).await?;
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
        let next = search.more(&query, token).await?;
        println!("page 2:      {} hits", next.hits.len());
    }

    let results = search.all(&query).await?;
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

    Ok(())
}
