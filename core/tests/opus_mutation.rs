//! Committed regression guard for the #12 hardening run.
//!
//! The big probe (100,000 mutated packets per stream, debug and release) lives
//! outside the repository on purpose. This is the small deterministic version
//! that stays: 2,000 mutated packets from the transient fixture, fixed seed.
//!
//! The mutation kinds are the ones the probe uses: single-byte flips,
//! truncations, random lengths from 0 to 1275, random TOC bytes, and packets of
//! random bytes. A panic caught by the wrapper's guard still counts as a
//! failure here, so the hook below watches for one.

use std::fs::File;
use std::panic;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use infi_g_core::playback::opus::{OpusAudio, OpusHead};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

const SEED: u64 = 0x5EED_2026_1208;
const ITERS: usize = 2_000;

static PANICS: AtomicUsize = AtomicUsize::new(0);

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn packets() -> Vec<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("opus_transient.webm");
    let file = File::open(path).expect("fixture");
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let probed = symphonia::default::get_probe()
        .format(
            &Hint::new(),
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .expect("probe");
    let mut reader = probed.format;
    let track_id = reader.default_track().expect("track").id;

    let mut out = Vec::new();
    while let Ok(packet) = reader.next_packet() {
        if packet.track_id() == track_id {
            out.push(packet.data.to_vec());
        }
    }
    assert!(out.len() > 100, "fixture yielded {} packets", out.len());
    out
}

#[test]
fn mutated_packets_never_panic_or_exceed_the_opus_packet_cap() {
    let packets = packets();
    let mut rng = Rng(SEED);
    let mut audio = OpusAudio::new(OpusHead {
        pre_skip: 0,
        channels: 2,
    })
    .expect("decoder");

    PANICS.store(0, Ordering::Relaxed);
    panic::set_hook(Box::new(|_| {
        PANICS.fetch_add(1, Ordering::Relaxed);
    }));

    let mut decoded = 0usize;
    let mut rejected = 0usize;

    for i in 0..ITERS {
        let mut packet = packets[(rng.next() as usize) % packets.len()].clone();
        match i % 5 {
            0 => {
                if !packet.is_empty() {
                    for _ in 0..1 + (rng.next() as usize) % 4 {
                        let at = (rng.next() as usize) % packet.len();
                        packet[at] ^= 1u8 << ((rng.next() as usize) % 8);
                    }
                }
            }
            1 => {
                let len = (rng.next() as usize) % (packet.len() + 1);
                packet.truncate(len);
            }
            2 => {
                let len = (rng.next() as usize) % 1276;
                packet.resize(len, 0);
                for byte in packet.iter_mut() {
                    *byte = rng.next() as u8;
                }
            }
            3 => {
                if !packet.is_empty() {
                    packet[0] = rng.next() as u8;
                }
            }
            _ => {
                let len = (rng.next() as usize) % 1276;
                packet = (0..len).map(|_| rng.next() as u8).collect();
            }
        }

        match audio.decode(&packet) {
            Ok(samples) => {
                decoded += 1;
                let frames = samples.len() / 2;
                assert!(
                    frames <= 5_760,
                    "iteration {i} produced {frames} samples per channel"
                );
            }
            Err(_) => rejected += 1,
        }
    }

    let hook_panics = PANICS.load(Ordering::Relaxed);
    let _ = panic::take_hook();

    assert_eq!(
        hook_panics, 0,
        "{hook_panics} panics in {ITERS} mutated packets (seed {SEED:#x}); decoded {decoded}, rejected {rejected}"
    );
    assert_eq!(decoded + rejected, ITERS);
}
