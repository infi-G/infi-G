//! Opus decode throughput (DECISION #4, gate item 6).
//!
//! A separate test binary on purpose: the conformance tests spawn `ffmpeg`
//! and decode the same fixture in parallel, and CPU contention would measure
//! the scheduler instead of the decoder.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use infi_g_core::playback::{Decoded, DecodedStream};
use infi_g_core::{AppError, ErrorSource, StreamRefresher};

const RATE: usize = 48_000;

struct NoRefresh;

impl StreamRefresher for NoRefresh {
    fn refresh(&self, track_id: &str) -> Result<String, AppError> {
        Err(AppError::transient(
            ErrorSource::Playback,
            format!("no refresh for {track_id} in a throughput test"),
        ))
    }
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("opus_100s.webm")
}

fn serve(body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let body = Arc::new(body);

    std::thread::spawn(move || {
        for incoming in listener.incoming() {
            let Ok(mut stream) = incoming else { break };

            let mut buffer = [0u8; 2048];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]);

            let start = request
                .lines()
                .find(|line| line.to_ascii_lowercase().starts_with("range:"))
                .and_then(|line| line.split('=').nth(1))
                .and_then(|value| value.split('-').next())
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0)
                .min(body.len());

            let chunk = &body[start..];
            let _ = write!(
                stream,
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\
                 Content-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                chunk.len(),
                start,
                body.len().saturating_sub(1),
                body.len()
            );
            let _ = stream.write_all(chunk);
        }
    });

    format!("http://{addr}/audio")
}

#[test]
fn opus_decodes_at_least_ten_times_realtime() {
    let url = serve(std::fs::read(fixture()).expect("fixture"));
    let mut stream = DecodedStream::open(&url, "op:fixture", &NoRefresh).expect("open");

    let started = Instant::now();
    let mut frames = 0usize;

    while let Decoded::Samples(packet) = stream.next_packet().expect("decode") {
        frames += packet.len() / 2;
    }

    let elapsed = started.elapsed().as_secs_f64();
    let seconds = frames as f64 / RATE as f64;
    let speed = seconds / elapsed;

    assert!(
        speed >= 10.0,
        "decoded {seconds:.1} s in {elapsed:.3} s, only {speed:.1}x realtime"
    );

    println!("opus throughput: {speed:.1}x realtime ({seconds:.1} s of audio)");
}
