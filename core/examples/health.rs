//! Live resolver health check (DECISION #19): one run against the real
//! sources, written to the log files and printed as JSON.
//!
//! This example reaches the network and is run by hand, never by CI. Point
//! `INFI_G_LOG_DIR` at a scratch directory to keep the log out of the
//! repository root.

use infi_g_core::logging::{flush_tracing, install_tracing, LogLevel, LogWriter};
use infi_g_core::streaming::{default_sources_with_ytdlp, health, now_unix};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (sources, ytdlp) = default_sources_with_ytdlp().await?;
    let present = ytdlp.is_some();
    let version = ytdlp.as_ref().and_then(|tool| tool.version());

    let log_dir = std::env::var("INFI_G_LOG_DIR").unwrap_or_else(|_| ".".to_owned());
    let writer = std::sync::Arc::new(LogWriter::new(&log_dir, cfg!(target_os = "android"))?);
    writer.set_level(LogLevel::Info);
    install_tracing(std::sync::Arc::clone(&writer), LogLevel::Info);

    let now = now_unix();
    let report = health::run_once(
        &sources,
        &health::TRACKS,
        health::CANARY,
        now,
        health::ytdlp_health(present, version, now),
    )
    .await;
    health::log_report(&writer, &report);

    println!("{}", serde_json::to_string_pretty(&report)?);
    flush_tracing(std::time::Duration::from_secs(2));
    Ok(())
}
