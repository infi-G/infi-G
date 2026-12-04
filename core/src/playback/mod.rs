//! Playback engine.
//!
//! Spec: `1 Streaming Playback` → "Playback pipeline",
//! `10 Final Summary` → synchronized position/duration updates, seeking.
//!
//! Layout:
//!
//! - [`decoder`] — HTTP range source, symphonia demux/decode, PCM out.
//! - [`convert`] — channel folding and sample-rate conversion to the device
//!   format.
//! - [`output`] — the output stream (WASAPI on Windows through `cpal`) and the
//!   sample queue it drains.
//! - [`engine`] — the thread that owns decoder and output, and answers
//!   commands with [`PlayerEvent`]s.
//!
//! Decoding is pure Rust (symphonia), so the core builds with no native
//! toolchain. The LGPL FFmpeg shared build is vendored in `vendor/ffmpeg`
//! for a second backend behind the same decoder interface — see
//! `docs/API_DECISIONS.md` AD-12.

pub mod convert;
pub mod decoder;
pub mod engine;
pub mod output;

pub use convert::{to_stereo, ChannelFormat, RateConverter};
pub use decoder::DecodedStream;
pub use engine::{Player, PlayerEvent, PlaybackState};
pub use output::AudioOutput;
