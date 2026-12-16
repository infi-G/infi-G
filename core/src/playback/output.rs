//! Audio output.
//!
//! Spec: `1 Streaming Playback` → "Playback pipeline",
//! `10 Final Summary` → position/duration at 60 fps UI with 8 dp.
//!
//! The stream runs on the platform's audio thread and pulls samples from a
//! queue the engine fills. The callback never waits for the decoder, so a slow
//! network cannot stall the audio thread; it writes silence instead.
//!
//! On Windows this is WASAPI through `cpal`. When the device mix format is
//! 48 kHz and the track is 44.1 kHz, the engine resamples before pushing (see
//! [`crate::playback::convert::RateConverter`]).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};

use crate::error::{AppError, ErrorSource};

/// Two seconds of audio: enough to ride out a decode hiccup, short enough
/// that pause and seek feel immediate.
const BUFFER_SECS: usize = 2;

/// The output stream plus the queue feeding it.
pub struct AudioOutput {
    /// Dropping the stream stops playback, so it is kept alive here.
    _stream: cpal::Stream,
    queue: Arc<Mutex<VecDeque<f32>>>,
    active: Arc<AtomicBool>,
    frames_played: Arc<AtomicU64>,
    volume: Arc<AtomicU32>,
    sample_rate: u32,
    channels: u16,
    capacity_samples: usize,
}

impl AudioOutput {
    /// Open the default output device at its default mix format.
    ///
    /// `cpal`'s WASAPI backend requires the device mix format (it does not
    /// set `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM`), and the mix format is
    /// 32-bit float on every modern Windows install.
    pub fn open() -> Result<Self, AppError> {
        // Opening a device is the slowest thing the engine does on Windows, and
        // it is *much* slower when several tests open one at the same time: 8 s
        // against 0.75 s idle, which is what made a_refused_stream_is_refreshed_
        // and_loads flaky under the parallel suite. The lib suite therefore takes
        // this lock for the open itself and lets go before returning, so a test
        // waits at most one device open.
        #[cfg(test)]
        let device_gate = crate::test_support::audio_device();

        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| unavailable("no audio output device was found"))?;

        let supported = device
            .default_output_config()
            .map_err(|error| unavailable(format!("cannot query the audio output: {error}")))?;

        if supported.sample_format() != SampleFormat::F32 {
            return Err(unavailable(format!(
                "the audio output does not accept 32-bit float samples (it uses {:?})",
                supported.sample_format()
            )));
        }

        let config: StreamConfig = supported.config();
        let sample_rate = config.sample_rate.0;
        let channels = config.channels;
        let frame_samples = channels as usize;
        let capacity_samples = sample_rate as usize * frame_samples * BUFFER_SECS;

        let queue = Arc::new(Mutex::new(VecDeque::with_capacity(capacity_samples)));
        let active = Arc::new(AtomicBool::new(false));
        let frames_played = Arc::new(AtomicU64::new(0));
        let volume = Arc::new(AtomicU32::new(1.0f32.to_bits()));

        let callback_queue = Arc::clone(&queue);
        let callback_active = Arc::clone(&active);
        let callback_frames = Arc::clone(&frames_played);
        let callback_volume = Arc::clone(&volume);

        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    if !callback_active.load(Ordering::Acquire) {
                        data.fill(0.0);
                        return;
                    }

                    let gain = f32::from_bits(callback_volume.load(Ordering::Relaxed));
                    let mut filled = 0usize;

                    {
                        let mut queue = callback_queue
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());

                        for sample in data.iter_mut() {
                            match queue.pop_front() {
                                Some(value) => {
                                    *sample = value * gain;
                                    filled += 1;
                                }
                                None => *sample = 0.0,
                            }
                        }
                    }

                    callback_frames
                        .fetch_add((filled / frame_samples) as u64, Ordering::Relaxed);
                },
                // Audit (DECISION #26): this error callback is the one
                // allowed `tracing` site on the audio thread — the
                // subscriber hands off through a bounded channel to the
                // writer thread, so it never blocks or does I/O here. The
                // data callback above must never log (queue + atomics only).
                move |error| {
                    tracing::warn!(target: "playback", "audio output stream error: {error}");
                },
                None,
            )
            .map_err(|error| unavailable(format!("cannot open the audio output: {error}")))?;

        stream
            .play()
            .map_err(|error| unavailable(format!("cannot start the audio output: {error}")))?;

        #[cfg(test)]
        drop(device_gate);

        Ok(Self {
            _stream: stream,
            queue,
            active,
            frames_played,
            volume,
            sample_rate,
            channels,
            capacity_samples,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Queue capacity in samples (two seconds).
    pub fn capacity_samples(&self) -> usize {
        self.capacity_samples
    }

    /// Samples waiting in the queue.
    pub fn queued_samples(&self) -> usize {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }

    /// Push interleaved samples; returns how many the queue accepted.
    pub fn push(&self, samples: &[f32]) -> usize {
        let mut queue = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let room = self.capacity_samples.saturating_sub(queue.len());
        let accepted = room.min(samples.len());
        queue.extend(samples[..accepted].iter().copied());

        accepted
    }

    /// Drop queued audio. Called on seek and when a track is replaced.
    pub fn clear(&self) {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    /// True when the callback consumes samples. `false` silences the output
    /// without stopping the stream, which is what pause needs.
    pub fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Release);
    }

    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    /// Frames the sound card actually played since the stream opened.
    pub fn frames_played(&self) -> u64 {
        self.frames_played.load(Ordering::Relaxed)
    }

    /// 0.0 is mute, 1.0 is unity gain.
    pub fn set_volume(&self, volume: f32) {
        self.volume
            .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
}

fn unavailable(message: impl Into<String>) -> AppError {
    AppError::permanent(ErrorSource::Playback, message, None)
}
