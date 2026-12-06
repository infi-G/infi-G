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

#[test]
fn cancelling_a_load_ends_the_loader_and_leaves_no_spool() {
    assert!(
        spools().is_empty(),
        "this binary must start with no spool files of its own"
    );

    let player = Player::start(Arc::new(NeverReturns)).expect("engine starts");
    player.load("yt:test", refusing_server());

    // Wait until the loader has created its spool and is sitting in the refresh.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && spools().is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        spools().len(),
        1,
        "the loader must have exactly one spool file"
    );

    player.stop();

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !spools().is_empty() {
        std::thread::sleep(Duration::from_millis(20));
    }

    assert!(
        spools().is_empty(),
        "cancelling left spool files behind: {:?}",
        spools()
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
}
