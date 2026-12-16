//! Live resolver health check (DECISION #19) through `Core`
//! (DECISION #32): one run against the real sources, printed as JSON.
//!
//! This example reaches the network and is run by hand, never by CI.
//! `INFI_G_LOG_DIR` / `INFI_G_DATA_DIR` point at scratch directories to
//! keep logs and the DB out of the repository root.

use std::path::PathBuf;

use infi_g_core::{Core, CoreConfig};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = std::env::var_os("INFI_G_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/health-data"));
    let log_dir = std::env::var_os("INFI_G_LOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/tmp/health-logs"));
    let core = Core::open_async(CoreConfig::new(data_dir, log_dir)).await?;

    let report = core.health_run().await?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    println!("overall: {}", report.overall.as_str());

    tokio::task::spawn_blocking(move || core.close())
        .await
        .expect("close task");
    Ok(())
}
