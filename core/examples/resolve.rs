//! Live smoke test: resolve a real track through the full chain via
//! `Core` (DECISION #32).
//!
//! ```bash
//! cargo run --example resolve -- dQw4w9WgXcQ
//! ```
//!
//! Needs network. Prints the URL host and whether a second resolve
//! returns the identical URL (stream-cache path).

use std::path::PathBuf;

use infi_g_core::{Core, CoreConfig};

fn dirs() -> (PathBuf, PathBuf) {
    let data = std::env::var_os("INFI_G_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/resolve-data"));
    let logs = std::env::var_os("INFI_G_LOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/resolve-logs"));
    (data, logs)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let track_id = std::env::args().nth(1).unwrap_or_else(|| "dQw4w9WgXcQ".into());
    let (data_dir, log_dir) = dirs();
    let core = Core::open_async(CoreConfig::new(data_dir, log_dir)).await?;
    println!("session ready");

    let url = core.resolve_url(&track_id).await?;
    let host = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or("<unparsed>");

    println!("track:     {track_id}");
    println!("host:      {host}");
    println!("url:       {url}");

    let again = core.resolve_url(&track_id).await?;
    println!("cached:    {}", again == url);

    tokio::task::spawn_blocking(move || core.close())
        .await
        .expect("close task");
    Ok(())
}
