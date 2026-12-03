//! Live smoke test: resolve a real track through the full chain.
//!
//! ```bash
//! cargo run --example resolve -- dQw4w9WgXcQ
//! ```
//!
//! Needs network. Prints which client won, the URL host, and the cache TTL.

use infi_g_core::db::Database;
use infi_g_core::streaming::{InnertubeSource, ResolveChain, StreamCache};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let track_id = std::env::args().nth(1).unwrap_or_else(|| "dQw4w9WgXcQ".into());

    let db = Database::connect("infi-g-smoke.db").await?;
    let cache = StreamCache::new(db);

    let sources = match InnertubeSource::sources().await {
        Ok(sources) => sources,
        Err(error) => {
            println!("session failed: {error}");
            return Err(error.into());
        }
    };
    println!("session ready: {} sources", sources.len());

    let chain = ResolveChain::new(sources);
    let url = chain.resolve(&cache, &track_id).await?;

    let host = url
        .url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or("<unparsed>");

    println!("track:     {track_id}");
    println!("client:    {}", url.client);
    println!("host:      {host}");
    println!("url:       {}", url.url);
    println!(
        "expires:   {} (in {} s)",
        url.expires_at,
        url.expires_at - url.resolved_at
    );
    println!(
        "cached:    {}",
        cache.get(&track_id, url.resolved_at + 1).await?.is_some()
    );

    Ok(())
}
