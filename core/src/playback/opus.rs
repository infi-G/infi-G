//! Pure-Rust Opus decoding for `audio/webm` streams.
//!
//! Spec: `1 Streaming Playback` → format fallback; DECISION #4, #12.
//!
//! YouTube serves its best audio as Opus in WebM. Symphonia demuxes Matroska
//! and hands each packet over, but it has no Opus codec, so the packets are
//! decoded by `rusty-opus` (pure Rust, no FFmpeg, no libclang).
//!
//! Two facts from RFC 7845 shape this wrapper:
//!
//! 1. Opus always decodes at **48 kHz**, whatever the container or the
//!    original input rate says.
//! 2. The first samples of the stream are encoder preroll, and a seek needs
//!    decoder preroll before the target. The preroll is discarded and the exact
//!    trim to the target is applied from the packet timestamps, so the engine's
//!    position stays honest to the sample.
//!
//! The seek pre-roll is 320 ms, not the 80 ms minimum from RFC 7845 §4.6: the
//! #12 evaluation measured that an 80 ms pre-roll leaves the first 80 ms after
//! a seek at -44.9/-36.0/-76.4 dBFS against the continuous decode, while 320 ms
//! reaches -116.4/-107.5/-149.8 dBFS on the three real streams. The longer
//! pre-roll costs about 2 ms of decode time at `rusty-opus` speed.

use std::panic::{catch_unwind, AssertUnwindSafe};

use rusty_opus::OpusDecoder;

use crate::error::{AppError, ErrorSource};

/// Opus always decodes at 48 kHz (RFC 7845 §5.1).
pub const OPUS_SAMPLE_RATE: u32 = 48_000;

/// How far before the target a seek starts, so the decoder has state before
/// the first audible sample. RFC 7845 §4.6 asks for at least 80 ms; the #12
/// measurements on three real streams need 320 ms to meet the -60 dBFS gate
/// (DECISION #12).
pub const OPUS_PREROLL_MS: u64 = 320;

/// The longest preroll the timestamp trim trusts: the 320 ms seek pre-roll
/// plus 100 ms of cluster slack, at 48 kHz. Beyond this the container's
/// timestamp is not describing the packet we just read, so no trim is applied.
pub const MAX_TIMESTAMP_TRIM_FRAMES: u64 = OPUS_PREROLL_MS * 48 + 4_800;

/// The most samples per channel one Opus packet can produce: 120 ms at 48 kHz
/// (RFC 6716 §3.1). The output buffer is sized once from this.
const MAX_PACKET_FRAMES: usize = 5_760;

/// The `OpusHead` fields this wrapper needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpusHead {
    /// Encoder preroll, in samples at 48 kHz. Discarded from the first packet.
    pub pre_skip: u64,
    /// Output channels, 1 or 2.
    pub channels: u16,
}

impl Default for OpusHead {
    fn default() -> Self {
        // A header the demuxer did not hand over: no preroll to drop, stereo.
        Self {
            pre_skip: 0,
            channels: 2,
        }
    }
}

impl OpusHead {
    /// Parse the `CodecPrivate` blob. Anything unexpected yields `None`, and
    /// the caller uses [`OpusHead::default`] rather than failing the track.
    pub fn parse(extra_data: Option<&[u8]>) -> Option<Self> {
        let data = extra_data?;
        if data.len() < 19 || &data[..8] != b"OpusHead" {
            return None;
        }

        let channels = data[9];
        if channels == 0 || channels > 2 {
            return None;
        }

        Some(Self {
            pre_skip: u64::from(u16::from_le_bytes([data[10], data[11]])),
            channels: u16::from(channels),
        })
    }
}

/// One Opus stream: the crate's decoder plus the preroll bookkeeping.
pub struct OpusAudio {
    decoder: OpusDecoder,
    channels: u16,
    /// Samples per channel still to drop from the front of the output.
    skip_frames: u64,
    /// Reused output buffer, so a packet does not allocate.
    buffer: Vec<f32>,
    /// Test-only seam: panic inside the next decode call (DECISION #10).
    panic_next: bool,
}

impl OpusAudio {
    pub fn new(head: OpusHead) -> Result<Self, AppError> {
        let channels = head.channels.max(1);
        let decoder = OpusDecoder::new(OPUS_SAMPLE_RATE as i32, channels as usize)
            .map_err(|error| permanent(format!("cannot start the Opus decoder: {error}")))?;

        Ok(Self {
            decoder,
            channels,
            skip_frames: head.pre_skip,
            buffer: Vec::new(),
            panic_next: false,
        })
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Test-only seam for the panic guard (DECISION #10). Deliberately not
    /// `#[cfg(test)]`: the integration and release gates exercise the same
    /// code the app runs.
    #[doc(hidden)]
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn panic_on_next_decode(&mut self) {
        self.panic_next = true;
    }

    /// Decode one Opus packet into interleaved `f32`, dropping any preroll that
    /// is still owed.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<f32>, AppError> {
        // `rusty-opus` wants the packet's own frame count, not a capacity, so
        // the TOC is read here exactly as libopus does (RFC 6716 §3.1).
        let frames_per_channel = packet_frames(packet)
            .ok_or_else(|| permanent("cannot decode the Opus packet: invalid TOC".to_owned()))?;

        if frames_per_channel > MAX_PACKET_FRAMES {
            return Err(permanent(format!(
                "cannot decode the Opus packet: {frames_per_channel} samples per channel exceeds the 120 ms Opus maximum"
            )));
        }

        let interleaved = frames_per_channel * self.channels as usize;
        self.buffer.resize(interleaved, 0.0);

        // A decoder fault must surface as `Failed`, never as a crash in the
        // audio thread (the guard added for DECISION #10 stays in force).
        let decoded = catch_unwind(AssertUnwindSafe(|| {
            if self.panic_next {
                self.panic_next = false;
                panic!("test seam: opus decoder panic");
            }
            self.decoder
                .decode(packet, frames_per_channel, &mut self.buffer)
        }));

        let frames = match decoded {
            Ok(Ok(frames)) => frames,
            Ok(Err(error)) => {
                return Err(permanent(format!("cannot decode the Opus packet: {error}")));
            }
            Err(payload) => {
                let detail = payload
                    .downcast_ref::<&str>()
                    .map(|text| (*text).to_owned())
                    .or_else(|| payload.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "panic without a message".to_owned());
                return Err(permanent(format!("opus decoder fault: {detail}")));
            }
        };

        let interleaved = frames * self.channels as usize;
        Ok(self.drop_preroll(self.buffer[..interleaved].to_vec()))
    }

    /// Forget the decoder state. The caller seeks *before* the target and then
    /// trims to it, so no fixed skip is queued here.
    pub fn reset_after_seek(&mut self) {
        // `rusty-opus` has no public reset. Rebuilding is equivalent: the
        // constructor only fails on a rate or channel count this wrapper has
        // already validated (48 kHz, 1 or 2 channels).
        if let Ok(decoder) = OpusDecoder::new(OPUS_SAMPLE_RATE as i32, self.channels as usize) {
            self.decoder = decoder;
        }
        self.skip_frames = 0;
    }

    /// Drop `frames` more samples from the front of the output. Used to land
    /// exactly on the seek target when the container starts a packet earlier.
    pub fn discard(&mut self, frames: u64) {
        self.skip_frames = self.skip_frames.saturating_add(frames);
    }

    fn drop_preroll(&mut self, samples: Vec<f32>) -> Vec<f32> {
        if self.skip_frames == 0 {
            return samples;
        }

        let channels = self.channels as usize;
        let frames = samples.len() / channels;

        if frames as u64 <= self.skip_frames {
            self.skip_frames -= frames as u64;
            return Vec::new();
        }

        let drop = self.skip_frames as usize * channels;
        self.skip_frames = 0;

        samples[drop..].to_vec()
    }
}

/// Samples per channel in one Opus packet, from the TOC byte and the frame
/// count code (RFC 6716 §3.1). `None` for an empty or invalid packet.
fn packet_frames(packet: &[u8]) -> Option<usize> {
    let toc = *packet.first()?;
    let config = toc >> 3;

    let frame_samples = match config {
        0..=3 => [480, 960, 1_920, 2_880][usize::from(config)],
        4..=7 => [480, 960, 1_920, 2_880][usize::from(config - 4)],
        8..=11 => [480, 960, 1_920, 2_880][usize::from(config - 8)],
        12..=13 => [480, 960][usize::from(config - 12)],
        14..=15 => [480, 960][usize::from(config - 14)],
        16..=19 => [120, 240, 480, 960][usize::from(config - 16)],
        20..=23 => [120, 240, 480, 960][usize::from(config - 20)],
        24..=27 => [120, 240, 480, 960][usize::from(config - 24)],
        28..=31 => [120, 240, 480, 960][usize::from(config - 28)],
        _ => return None,
    };

    let count = match toc & 0b11 {
        0 => 1,
        1 | 2 => 2,
        3 => usize::from(*packet.get(1)? & 0x3F),
        _ => return None,
    };

    if count == 0 {
        return None;
    }

    Some(frame_samples * count)
}

fn permanent(message: String) -> AppError {
    AppError::permanent(ErrorSource::Playback, message, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(pre_skip: u16, channels: u8) -> Vec<u8> {
        let mut data = b"OpusHead".to_vec();
        data.push(1); // version
        data.push(channels);
        data.extend_from_slice(&pre_skip.to_le_bytes());
        data.extend_from_slice(&48_000u32.to_le_bytes());
        data.extend_from_slice(&0i16.to_le_bytes());
        data.push(0); // mapping family
        data
    }

    #[test]
    fn reads_preroll_and_channels_from_a_real_looking_header() {
        let parsed = OpusHead::parse(Some(&head(312, 2))).expect("header");
        assert_eq!(parsed.pre_skip, 312);
        assert_eq!(parsed.channels, 2);
    }

    #[test]
    fn a_missing_or_foreign_header_falls_back_to_defaults() {
        assert_eq!(OpusHead::parse(None), None);
        assert_eq!(OpusHead::parse(Some(b"not opus at all")), None);

        let defaults = OpusHead::default();
        assert_eq!(defaults.pre_skip, 0);
        assert_eq!(defaults.channels, 2);
    }

    #[test]
    fn a_panic_inside_the_decoder_becomes_an_opus_fault_error() {
        let mut audio = OpusAudio::new(OpusHead::default()).expect("decoder");
        audio.panic_on_next_decode();

        let error = audio.decode(&[0u8; 2]).expect_err("the seam must panic");

        match error {
            AppError::Permanent { message, .. } => assert!(
                message.starts_with("opus decoder fault: "),
                "message was {message}"
            ),
            other => panic!("expected a permanent error, got {other:?}"),
        }

        // The decoder is still usable after a caught fault: the seam fires
        // once, so the next call runs the decoder instead of faulting again.
        match audio.decode(&[0u8; 2]) {
            Err(AppError::Permanent { message, .. })
                if message.starts_with("opus decoder fault: ") =>
            {
                panic!("the seam must fire only once")
            }
            Ok(_) | Err(_) => {}
        }
    }

    #[test]
    fn packets_shorter_than_the_preroll_are_swallowed() {
        let mut audio = OpusAudio::new(OpusHead {
            pre_skip: 4,
            channels: 2,
        })
        .expect("decoder");

        // Feed the preroll logic directly: decoding real packets needs a bitstream.
        assert!(audio.drop_preroll(vec![0.0; 6]).is_empty()); // 3 frames < 4
        assert_eq!(audio.skip_frames, 1);

        let kept = audio.drop_preroll(vec![1.0, 1.0, 2.0, 2.0]); // 2 frames, 1 dropped
        assert_eq!(kept, vec![2.0, 2.0]);
        assert_eq!(audio.skip_frames, 0);
    }
}
