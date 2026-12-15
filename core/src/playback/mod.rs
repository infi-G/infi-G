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
//! - [`queue`] — the play order: shuffle, repeat, next, and the 3-second
//!   previous rule. Pure state, so it is testable without a network or a
//!   sound card.
//!
//! Decoding is pure Rust: symphonia for AAC/MP4 and the other containers,
//! [`opus`] for Opus in WebM (DECISION #4), so the core builds with no native
//! toolchain and needs no libclang. The LGPL FFmpeg shared build stays vendored
//! in `vendor/ffmpeg` as an unused fallback — see `docs/API_DECISIONS.md`
//! AD-12.

pub mod convert;
pub mod decoder;
pub mod engine;
pub mod presets;
pub mod loader;
pub mod opus;
pub mod output;
pub mod queue;
pub mod refresh;

pub use convert::{to_stereo, ChannelFormat, RateConverter};
pub use decoder::{Decoded, DecodedStream, Seeked};
pub use engine::{Player, PlayerEvent, PlaybackState};
pub use loader::{Cancel, Loader};
pub use output::AudioOutput;
pub use presets::{AudioPreset, AudioSettings};
pub use queue::{Advance, Previous, Queue, QueueItem, QueueSnapshot, RepeatMode, PREVIOUS_WINDOW_MS};
pub use refresh::StreamRefresher;
