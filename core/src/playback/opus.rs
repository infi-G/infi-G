//! Pure-Rust Opus decoding for `audio/webm` streams.
//!
//! Spec: `1 Streaming Playback` → format fallback; DECISION #4.
//!
//! YouTube serves its best audio as Opus in WebM. Symphonia demuxes Matroska
//! and hands each packet over, but it has no Opus codec, so the packets are
//! decoded by `opus-decoder` (pure Rust, no FFmpeg, no libclang).
//!
//! Two facts from RFC 7845 shape this wrapper:
//!
//! 1. Opus always decodes at **48 kHz**, whatever the container or the
//!    original input rate says.
//! 2. The first samples of the stream are encoder preroll, and a seek needs
//!    80 ms of decoder preroll before the target. The preroll is discarded and
//!    the exact trim to the target is applied from the packet timestamps, so
//!    the engine's position stays honest to the sample.

use opus_decoder::OpusDecoder;

use crate::error::{AppError, ErrorSource};

/// Opus always decodes at 48 kHz (RFC 7845 §5.1).
pub const OPUS_SAMPLE_RATE: u32 = 48_000;

/// How far before the target a seek starts, so the decoder has state before
/// the first audible sample (RFC 7845 §4.6 asks for 80 ms).
pub const OPUS_PREROLL_MS: u64 = 80;

/// The longest preroll the timestamp trim trusts. Beyond this the container's
/// timestamp is not describing the packet we just read, so no trim is applied.
pub const MAX_TIMESTAMP_TRIM_FRAMES: u64 = 12_000;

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
}

impl OpusAudio {
    pub fn new(head: OpusHead) -> Result<Self, AppError> {
        let channels = head.channels.max(1);
        let decoder = OpusDecoder::new(OPUS_SAMPLE_RATE, channels as usize)
            .map_err(|error| permanent(format!("cannot start the Opus decoder: {error}")))?;

        Ok(Self {
            decoder,
            channels,
            skip_frames: head.pre_skip,
            buffer: Vec::new(),
        })
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Decode one Opus packet into interleaved `f32`, dropping any preroll that
    /// is still owed.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<f32>, AppError> {
        let capacity = self.decoder.max_frame_size_per_channel() * self.channels as usize;
        self.buffer.resize(capacity, 0.0);

        let frames = self
            .decoder
            .decode_float(packet, &mut self.buffer, false)
            .map_err(|error| permanent(format!("cannot decode the Opus packet: {error}")))?;

        let interleaved = frames * self.channels as usize;
        Ok(self.drop_preroll(self.buffer[..interleaved].to_vec()))
    }

    /// Forget the decoder state. The caller seeks *before* the target and then
    /// trims to it, so no fixed skip is queued here.
    pub fn reset_after_seek(&mut self) {
        self.decoder.reset();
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
