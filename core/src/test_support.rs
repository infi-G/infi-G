//! Test-only helpers shared by module tests.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::db::Database;

/// A fresh, migrated database in the OS temp directory.
///
/// Each call gets its own file, so tests can run in parallel.
pub async fn temp_database() -> Database {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let path = std::env::temp_dir().join(format!(
        "infi-g-test-{}-{nanos}-{unique}.db",
        std::process::id()
    ));

    Database::connect(&path).await.expect("connect temp database")
}
