//! Sample format conversion.
//!
//! Spec: `1 Streaming Playback` → "Playback pipeline". Two conversions sit
//! between the decoder and the output:
//!
//! - channel folding, because tracks arrive as mono, stereo or surround and
//!   the output stream is always stereo;
//! - sample-rate conversion, because `cpal`'s WASAPI backend requires the
//!   device mix rate and does not ask Windows to convert, so the engine has to
//!   (`docs/ERRORS.md` E-008).
//!
//! Both are pure functions or streaming state machines, so they are tested
//! without an audio device.

use rubato::{FftFixedInOut, Resampler as _};

use crate::error::{AppError, ErrorSource};

/// Frames per resampler pass. 1024 keeps the added latency around 20 ms at
/// 48 kHz, which is short enough for a responsive seek, and large enough for
/// an efficient FFT ratio (44100/48000 becomes 1029 → 1120 frames).
const CHUNK_FRAMES: usize = 1024;

/// The channel shapes the decoder can hand over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelFormat {
    /// One channel: duplicated to both output channels.
    Mono,
    /// Two channels: passed through untouched.
    Stereo,
    /// More than two: the front pair (channels 0 and 1) is kept.
    Surround(u16),
}

impl ChannelFormat {
    /// Classify a decoded channel count. Zero is treated as mono.
    pub fn from_count(channels: u16) -> Self {
        match channels {
            0 | 1 => ChannelFormat::Mono,
            2 => ChannelFormat::Stereo,
            other => ChannelFormat::Surround(other),
        }
    }

    /// Samples per frame in the input.
    pub fn channels(self) -> u16 {
        match self {
            ChannelFormat::Mono => 1,
            ChannelFormat::Stereo => 2,
            ChannelFormat::Surround(channels) => channels,
        }
    }
}

/// Fold interleaved `samples` down to interleaved stereo `f32`.
///
/// Surround layouts put the front left/right pair first in every layout
/// YouTube and the common file containers use, so keeping channels 0 and 1 is
/// the cheapest defensible downmix. A proper centre/LFE mix is a follow-up;
/// it belongs with the FFmpeg backend, which reports the channel layout.
pub fn to_stereo(samples: &[f32], format: ChannelFormat) -> Vec<f32> {
    match format {
        ChannelFormat::Stereo => samples.to_vec(),
        ChannelFormat::Mono => samples.iter().flat_map(|sample| [*sample, *sample]).collect(),
        ChannelFormat::Surround(channels) => {
            let channels = channels.max(1) as usize;
            let frames = samples.len() / channels;
            let mut stereo = Vec::with_capacity(frames * 2);
            for frame in samples.chunks_exact(channels).take(frames) {
                stereo.push(frame[0]);
                stereo.push(frame[1]);
            }
            stereo
        }
    }
}

/// Streaming sample-rate converter from the track rate to the device rate.
///
/// Input is interleaved stereo at `source_rate`; output is interleaved stereo
/// at `device_rate`. When the rates already match the converter is a
/// pass-through and holds no state.
pub struct RateConverter {
    inner: Option<FftFixedInOut<f32>>,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl RateConverter {
    pub fn new(source_rate: u32, device_rate: u32) -> Result<Self, AppError> {
        let inner = if source_rate == 0 || source_rate == device_rate {
            None
        } else {
            Some(
                FftFixedInOut::<f32>::new(
                    source_rate as usize,
                    device_rate as usize,
                    CHUNK_FRAMES,
                    2,
                )
                .map_err(|error| {
                    AppError::permanent(
                        ErrorSource::Playback,
                        format!(
                            "cannot resample {source_rate} Hz to the device rate \
                             {device_rate} Hz: {error}"
                        ),
                        None,
                    )
                })?,
            )
        };

        Ok(Self {
            inner,
            left: Vec::new(),
            right: Vec::new(),
        })
    }

    /// True when the converter only copies samples through.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn is_pass_through(&self) -> bool {
        self.inner.is_none()
    }

    /// Drop buffered input. Called on seek, so stale audio never leaks into
    /// the new position.
    pub fn reset(&mut self) {
        self.left.clear();
        self.right.clear();
        if let Some(inner) = &mut self.inner {
            inner.reset();
        }
    }

    /// Convert one interleaved stereo block. Output is whatever the
    /// resampler could render from the frames seen so far; it may be empty
    /// until a full chunk has arrived.
    pub fn process(&mut self, stereo: &[f32]) -> Vec<f32> {
        let Some(inner) = &mut self.inner else {
            return stereo.to_vec();
        };

        for frame in stereo.chunks_exact(2) {
            self.left.push(frame[0]);
            self.right.push(frame[1]);
        }

        let mut output = Vec::new();

        loop {
            let chunk = inner.input_frames_next();
            if self.left.len() < chunk {
                break;
            }

            let input = [
                self.left[..chunk].to_vec(),
                self.right[..chunk].to_vec(),
            ];

            let rendered = match inner.process(&input, None) {
                Ok(rendered) => rendered,
                Err(error) => {
                    tracing::warn!(
                        target: "playback",
                        "resampler pass failed, dropping buffered audio: {error}"
                    );
                    self.left.clear();
                    self.right.clear();
                    break;
                }
            };

            for (left, right) in rendered[0].iter().zip(rendered[1].iter()) {
                output.push(*left);
                output.push(*right);
            }

            self.left.drain(..chunk);
            self.right.drain(..chunk);
        }

        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_folds_to_duplicated_stereo() {
        assert_eq!(
            to_stereo(&[0.5, -0.5], ChannelFormat::Mono),
            vec![0.5, 0.5, -0.5, -0.5]
        );
    }

    #[test]
    fn stereo_passes_through() {
        assert_eq!(
            to_stereo(&[0.1, 0.2, 0.3, 0.4], ChannelFormat::Stereo),
            vec![0.1, 0.2, 0.3, 0.4]
        );
    }

    #[test]
    fn surround_keeps_the_front_pair() {
        assert_eq!(
            to_stereo(&[0.1, 0.2, 0.3, 0.4, 0.5, 0.6], ChannelFormat::Surround(6)),
            vec![0.1, 0.2]
        );
    }

    #[test]
    fn channel_counts_classify() {
        assert_eq!(ChannelFormat::from_count(0), ChannelFormat::Mono);
        assert_eq!(ChannelFormat::from_count(1), ChannelFormat::Mono);
        assert_eq!(ChannelFormat::from_count(2), ChannelFormat::Stereo);
        assert_eq!(ChannelFormat::from_count(6), ChannelFormat::Surround(6));
        assert_eq!(ChannelFormat::Surround(6).channels(), 6);
    }

    #[test]
    fn equal_rates_are_a_pass_through() {
        let mut converter = RateConverter::new(44_100, 44_100).expect("converter");
        assert!(converter.is_pass_through());
        assert_eq!(converter.process(&[0.1, 0.2, 0.3, 0.4]), vec![0.1, 0.2, 0.3, 0.4]);
    }

    #[test]
    fn upsamples_44100_hz_to_48000_hz() {
        let mut converter = RateConverter::new(44_100, 48_000).expect("converter");
        assert!(!converter.is_pass_through());

        let mut rendered = Vec::new();
        for _ in 0..4 {
            let frame: Vec<f32> = (0..4_410)
                .flat_map(|index| {
                    let value = index as f32 / 4_410.0;
                    [value, value]
                })
                .collect();
            rendered.extend(converter.process(&frame));
        }

        let frames = rendered.len() / 2;
        // 4 x 100 ms of 44.1 kHz input is 4 x 100 ms of 48 kHz output, minus
        // whatever the last partial chunk still holds.
        assert!(
            (frames as i64 - 19_200).abs() < 300,
            "expected about 19200 frames, rendered {frames}"
        );
    }

    #[test]
    fn reset_drops_buffered_input() {
        let mut converter = RateConverter::new(44_100, 48_000).expect("converter");
        converter.process(&[0.1, 0.2, 0.3, 0.4]);
        converter.reset();
        assert!(converter.process(&[]).is_empty());
    }
}
