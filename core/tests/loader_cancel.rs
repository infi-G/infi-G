//! DECISION #8, failure mode 2: cancelling a load must end the loader thread
//! and delete its spool file.
//!
//! This lives in its own test binary on purpose: spool files are named with the
//! process id (`infi-g-stream-<pid>-…`), so counting them here cannot see a
//! concurrent test's file, which is what makes the count meaningful.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use infi_g_core::playback::{PlaybackState, Player};
use infi_g_core::{AppError, ErrorSource, StreamRefresher};

/// Answers only after the engine has been told to stop.
struct NeverReturns;

impl StreamRefresher for NeverReturns {
    fn refresh(&self, _track_id: &str) -> Result<String, AppError> {
        std::thread::sleep(Duration::from_secs(10));
        Err(AppError::transient(
            ErrorSource::Playback,
            "this refresher never returns",
        ))
    }
}

/// A server that refuses every request, so the spool must ask the refresher.
fn refusing_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("addr");

    std::thread::spawn(move || {
        for incoming in listener.incoming() {
            let Ok(mut stream) = incoming else { break };
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer);
            let _ = write!(
                stream,
                "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
        }
    });

    format!("http://{address}/audio")
}

fn spools() -> std::collections::BTreeSet<String> {
    let prefix = format!("infi-g-stream-{}-", std::process::id());

    std::fs::read_dir(std::env::temp_dir())
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with(&prefix))
                .collect()
        })
        .unwrap_or_default()
}

/// Spool files carrying this process's pid prefix that were not in
/// `snapshot`. The property under test is about what *this* load creates:
/// a stale file from an interrupted earlier run that reused this pid must
/// not fail the test, and must not mask a leak from this load either
/// (DECISION #23).
fn new_spools(snapshot: &std::collections::BTreeSet<String>) -> std::collections::BTreeSet<String> {
    spools().difference(snapshot).cloned().collect()
}

#[test]
fn cancelling_a_load_ends_the_loader_and_leaves_no_spool() {
    // A stale spool from a previous interrupted run whose pid this process
    // reused. It predates the snapshot, so the assertions below must ignore
    // it — and must still catch a leak from this load.
    let stale_name = format!("infi-g-stream-{}-stale-fixture", std::process::id());
    let stale_path = std::env::temp_dir().join(&stale_name);
    std::fs::write(&stale_path, b"left behind by an interrupted earlier run")
        .expect("write stale fixture");

    let snapshot = spools();
    assert!(
        snapshot.contains(&stale_name),
        "fixture sanity: the snapshot must contain the stale file"
    );

    let player = Player::start(Arc::new(NeverReturns)).expect("engine starts");
    player.load("yt:test", refusing_server());

    // Wait until the loader has created its spool and is sitting in the refresh.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && new_spools(&snapshot).is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        new_spools(&snapshot).len(),
        1,
        "the loader must have created exactly one new spool file"
    );

    player.stop();

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !new_spools(&snapshot).is_empty() {
        std::thread::sleep(Duration::from_millis(20));
    }

    let leaked = new_spools(&snapshot);
    assert!(
        leaked.is_empty(),
        "cancelling left new spool files behind: {leaked:?}"
    );

    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline && player.loader_running() {
        std::thread::sleep(Duration::from_millis(10));
    }

    assert!(
        !player.loader_running(),
        "the loader thread outlived the cancel by more than 1 s"
    );
    assert_eq!(player.state(), PlaybackState::Idle);

    // Our own fixture: remove it so the next run starts clean.
    let _ = std::fs::remove_file(&stale_path);
}
