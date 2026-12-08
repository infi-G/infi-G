//! Conformance gate for the pure-Rust Opus decoder (DECISION #4).
//!
//! The fixture is a committed 100 s stereo 48 kHz Opus/WebM file, generated
//! once with `ffmpeg` and smaller than 200 KB:
//!
//! ```bash
//! ffmpeg -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=100" \
//!        -f lavfi -i "sine=frequency=660:sample_rate=48000:duration=100" \
//!        -filter_complex "[0:a][1:a]amerge=inputs=2[a]" -map "[a]" \
//!        -c:a libopus -b:a 12k -ar 48000 -ac 2 core/tests/fixtures/opus_100s.webm
//! ```
//!
//! A second fixture is transient-rich on purpose. The sine never reaches a band
//! with more than eight short blocks, which is where the old vendored
//! collapse-mask panic lived (DECISION #10, retired with #12). Bursts of
//! decaying tones do:
//!
//! ```bash
//! ffmpeg -f lavfi -i "aevalsrc=0.9*sin(2*PI*440*t)*exp(-25*mod(t\,0.11))|\
//!        0.9*sin(2*PI*554.37*t)*exp(-25*mod(t+0.04\,0.13)):s=48000:d=6" \
//!        -ac 2 -c:a libopus -b:a 128k -frame_duration 20 -application audio \
//!        core/tests/fixtures/opus_transient.webm
//! ```
//!
//! A denser variant built from broadband noise bursts also reaches the wide
//! mask, but its decoded audio is far from the reference (`ffmpeg` and this
//! decoder inject different anti-collapse noise into the collapsed bands).
//! That divergence is not the mask bug; the tone bursts isolate it, and the
//! three real streams in the gate cover dense material. The upstream report
//! `docs/upstream/opus-decoder-vq-mask.md` is kept as history: the crate that
//! needed the patch is no longer used (#12).
//!
//! `ffmpeg` is a development tool for the reference decode, not a build
//! dependency: the decoder itself is pure Rust. Without it these tests print a
//! skip line and pass, because the gate is meaningless without a reference —
//! which is why the gate run sets `INFI_REQUIRE_FFMPEG=1`: then a missing
//! `ffmpeg` is a failure, not a skip (#4 review item 2).
//!
//! ```bash
//! INFI_REQUIRE_FFMPEG=1 cargo test -p infi-g-core --test opus_conformance -- --nocapture
//! ```

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use infi_g_core::playback::{Decoded, DecodedStream};
use infi_g_core::{AppError, ErrorSource, StreamRefresher};

/// The spool never needs a fresh URL in these tests.
struct NoRefresh;

impl StreamRefresher for NoRefresh {
    fn refresh(&self, track_id: &str) -> Result<String, AppError> {
        Err(AppError::transient(
            ErrorSource::Playback,
            format!("no refresh for {track_id} in a conformance test"),
        ))
    }
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("opus_100s.webm")
}

fn transient_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("opus_transient.webm")
}

/// Serve the fixture over HTTP with a real `Content-Range`, so `spool` sees one
/// complete resource instead of an open-ended body.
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

fn open(url: &str) -> DecodedStream {
    DecodedStream::open(url, "op:fixture", &NoRefresh).expect("the fixture must open")
}

fn drain(stream: &mut DecodedStream) -> Vec<f32> {
    let mut samples = Vec::new();

    while let Decoded::Samples(packet) = stream.next_packet().expect("decode") {
        samples.extend_from_slice(&packet);
    }

    samples
}

fn frames(samples: &[f32]) -> usize {
    samples.len() / 2
}

/// Decode `args` with the ffmpeg CLI into interleaved f32 at 48 kHz stereo.
fn ffmpeg(args: &[String]) -> Option<Vec<f32>> {
    let output = Command::new("ffmpeg")
        .arg("-v")
        .arg("error")
        .args(args)
        .arg("-f")
        .arg("f32le")
        .arg("-acodec")
        .arg("pcm_f32le")
        .arg("-ac")
        .arg("2")
        .arg("-ar")
        .arg("48000")
        .arg("-")
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    Some(
        output
            .stdout
            .chunks_exact(4)
            .map(|bytes| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .collect(),
    )
}

fn reference() -> Option<Vec<f32>> {
    ffmpeg(&["-i".to_owned(), fixture().to_string_lossy().into_owned()])
}

fn difference_dbfs(actual: &[f32], expected: &[f32], offset: i64) -> f64 {
    let a_start = offset.max(0) as usize * 2;
    let b_start = (-offset).max(0) as usize * 2;
    let compared = (actual.len() - a_start).min(expected.len() - b_start);
    assert!(compared > 0, "nothing to compare at offset {offset}");

    let sum: f64 = actual[a_start..a_start + compared]
        .iter()
        .zip(&expected[b_start..b_start + compared])
        .map(|(a, b)| {
            let difference = f64::from(*a) - f64::from(*b);
            difference * difference
        })
        .sum();

    20.0 * (sum / compared as f64).sqrt().log10()
}

/// The smallest difference over a small alignment window, with the offset that
/// produced it.
///
/// The pure-Rust decoder runs two frames (42 µs) behind libopus on this
/// bitstream — a constant offset, not drift: it is the same at 10 s, 50 s and
/// 95 s. Searching ±4 frames measures the audio difference without pretending
/// that a sub-millisecond aligment is sample-exact.
fn align(actual: &[f32], expected: &[f32], window: i64) -> (i64, f64) {
    let mut best = (0i64, f64::MAX);

    for offset in -window..=window {
        let dbfs = difference_dbfs(actual, expected, offset);
        if dbfs < best.1 {
            best = (offset, dbfs);
        }
    }

    best
}

/// Compare with a fractional shift, interpolating the reference (Catmull-Rom,
/// so a 440 Hz tone is not limited by the interpolator). A seek lands within
/// the millisecond, so an integer-only comparison would measure phase error
/// rather than audio error.
fn align_fractional(actual: &[f32], expected: &[f32], window: i64) -> (f64, f64) {
    let at = |index: i64| -> f64 {
        let clamped = index.clamp(0, expected.len() as i64 - 1) as usize;
        f64::from(expected[clamped])
    };

    let interpolate = |index: f64| -> f64 {
        let base = index.floor() as i64;
        let t = index - base as f64;

        let p0 = at(base - 1);
        let p1 = at(base);
        let p2 = at(base + 1);
        let p3 = at(base + 2);

        0.5 * ((2.0 * p1)
            + (-p0 + p2) * t
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t
            + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t * t * t)
    };

    let mut best = (0.0f64, f64::MAX);

    for step in -(window * 4)..=(window * 4) {
        let shift = step as f64 / 4.0;

        // Only compare pairs that exist on both sides.
        let first = (-shift).ceil().max(0.0) as usize;
        let last = ((expected.len() as f64 - shift).min(actual.len() as f64)).max(0.0) as usize;
        let compared = last.saturating_sub(first).max(1);

        let sum: f64 = (first..last)
            .map(|n| {
                let difference = f64::from(actual[n]) - interpolate(n as f64 + shift);
                difference * difference
            })
            .sum();
        let dbfs = 20.0 * (sum / compared as f64).sqrt().log10();

        if dbfs < best.1 {
            best = (shift, dbfs);
        }
    }

    best
}

#[test]
fn fractional_alignment_finds_a_synthetic_shift() {
    let expected: Vec<f32> = (0..2_000).map(|i| (i as f32 * 0.31).sin()).collect();
    let actual: Vec<f32> = (0..2_000).map(|i| ((i as f32 + 12.5) * 0.31).sin()).collect();

    let (shift, dbfs) = align_fractional(&actual, &expected, 32);

    assert!((shift - 12.5).abs() <= 0.25, "shift was {shift}");
    assert!(dbfs < -60.0, "{dbfs}");
}

fn skip_without_ffmpeg() -> bool {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        // `cargo test` alone is not a gate: without a reference decode these
        // tests prove nothing. The gate run sets `INFI_REQUIRE_FFMPEG=1`, and
        // then a missing `ffmpeg` fails instead of skipping (#4 review item 2).
        let required = std::env::var("INFI_REQUIRE_FFMPEG").ok().as_deref() == Some("1");
        assert!(
            !required,
            "INFI_REQUIRE_FFMPEG=1 but the ffmpeg CLI is not on PATH: this run is not a gate"
        );

        eprintln!("SKIPPED: the ffmpeg CLI is not on PATH, so no reference decode is possible");
        return true;
    }

    false
}

#[test]
fn opus_decodes_the_whole_track_and_matches_the_reference() {
    if skip_without_ffmpeg() {
        return;
    }

    let url = serve(std::fs::read(fixture()).expect("fixture"));
    let mut stream = open(&url);

    assert_eq!(stream.sample_rate, 48_000, "Opus always decodes at 48 kHz");
    assert_eq!(stream.channels, 2);
    assert!(
        stream.duration_ms.abs_diff(100_000) <= 50,
        "duration was {} ms",
        stream.duration_ms
    );

    let decoded = drain(&mut stream);
    let expected = reference().expect("reference decode");

    // DECISION #4: within 20 ms of the reference after the pre-skip.
    let difference = frames(&decoded).abs_diff(frames(&expected));
    assert!(
        difference <= 960,
        "sample count differs by {difference} frames ({} vs {})",
        frames(&decoded),
        frames(&expected)
    );

    let (offset, dbfs) = align(&decoded, &expected, 4);
    assert!(
        dbfs <= -60.0,
        "decoded audio differs from the reference by {dbfs:.1} dBFS at the best offset ({offset})"
    );

    println!(
        "opus: {} frames vs {} reference, best offset {offset} frames, difference {dbfs:.1} dBFS",
        frames(&decoded),
        frames(&expected)
    );
}

/// DECISION #10: the fixture that reaches a band with more than eight short
/// blocks (and therefore the `u8` shift mask that panicked on real music).
///
/// Before the vendored fix this test panics inside the decoder
/// (`attempt to shift left with overflow` at `src/celt/vq.rs`); after it, the
/// bytes decode and match the `ffmpeg` reference within the same bounds as the
/// long fixture.
#[test]
fn transient_fixture_reaches_the_wide_collapse_mask_and_matches_the_reference() {
    if skip_without_ffmpeg() {
        return;
    }

    let path = transient_fixture();
    let url = serve(std::fs::read(&path).expect("transient fixture"));
    let mut stream = open(&url);

    assert_eq!(stream.sample_rate, 48_000);
    assert_eq!(stream.channels, 2);

    let decoded = drain(&mut stream);
    let expected = ffmpeg(&["-i".to_owned(), path.to_string_lossy().into_owned()])
        .expect("reference decode");

    let difference = frames(&decoded).abs_diff(frames(&expected));
    assert!(
        difference <= 960,
        "sample count differs by {difference} frames ({} vs {})",
        frames(&decoded),
        frames(&expected)
    );

    let (offset, dbfs) = align(&decoded, &expected, 4);
    assert!(
        dbfs <= -60.0,
        "decoded audio differs from the reference by {dbfs:.1} dBFS at the best offset ({offset})"
    );

    println!(
        "opus transient: {} frames vs {} reference, best offset {offset} frames, difference {dbfs:.1} dBFS",
        frames(&decoded),
        frames(&expected)
    );
}

/// DECISION #9: the reported position is exact to the millisecond; the decoded
/// audio may land within one Opus packet (20 ms). These four targets span the
/// file, including one just before the end where the container has the least
/// room to place a block.
const SEEK_TARGETS_MS: [u64; 4] = [10_000, 45_500, 90_000, 99_000];

#[test]
fn seek_lands_within_one_packet_at_four_targets() {
    let url = serve(std::fs::read(fixture()).expect("fixture"));

    // The reference for a seek is the same decoder's continuous decode: the
    // samples at the target must be the samples a seek produces.
    let mut continuous = open(&url);
    let full = drain(&mut continuous);

    let mut stream = open(&url);
    let _ = stream.next_packet().expect("first packet");

    for target in SEEK_TARGETS_MS {
        stream.seek(target).expect("seek");

        let mut head = Vec::new();
        while head.len() < 3_840 * 2 {
            match stream.next_packet().expect("decode after seek") {
                Decoded::Samples(packet) => head.extend_from_slice(&packet),
                Decoded::End | Decoded::Wait => break,
            }
        }

        assert!(
            head.len() >= 3_840 * 2,
            "the seek to {target} ms produced less than 80 ms ({} samples)",
            head.len()
        );
        head.truncate(3_840 * 2);

        let at = target as usize * 48 * 2;
        let expected = &full[at..at + 3_840 * 2];

        // Search 30 ms either way, so a failure prints the real offset instead
        // of clamping at the one-packet bound.
        let (shift, dbfs) = align_fractional(&head, expected, 1_440);
        let error_ms = shift / 48.0;

        println!(
            "opus seek {target} ms: {shift:+.1} frames ({error_ms:+.2} ms), first 80 ms within {dbfs:.1} dBFS"
        );

        assert!(
            shift.abs() <= 960.0,
            "the seek to {target} ms landed {error_ms:+.2} ms away, more than one Opus packet (20 ms)"
        );
        assert!(
            dbfs <= -60.0,
            "the first 80 ms after seeking to {target} ms differ from the continuous decode by {dbfs:.1} dBFS (shift {shift:+.1} frames)"
        );
    }
}


