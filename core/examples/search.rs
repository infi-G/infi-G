//! Live smoke test: search YouTube Music and print one page of results.
//!
//! ```bash
//! cargo run --example search -- arijit singh
//! ```
//!
//! Needs network. Prints the suggestion count, the first ten hits with their
//! namespaced ids, the reported durations, and whether a continuation token
//! came back.

use infi_g_core::streaming::{InnertubeSource, MusicSearch};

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

    let search = MusicSearch::new(session);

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

    Ok(())
}
