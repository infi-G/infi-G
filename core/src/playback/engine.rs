//! The playback thread.
//!
//! Spec: `1 Streaming Playback` → "Playback pipeline",
//! `10 Final Summary` → position/duration events, seeking.
//!
//! [`Player`] is the only handle the UI needs. It owns two channels: commands
//! in, events out, plus a small block of atomics the UI can read without
//! waiting (position, duration, state). Every blocking or `!Send` thing — the
//! HTTP source, the decoder, the `cpal` stream — lives on the engine thread.
//!
//! ```text
//! UI ── Command ──▶ engine ──▶ decoder ──▶ RateConverter ──▶ AudioOutput
//! UI ◀─ PlayerEvent ── engine                          ◀── frames played
//! ```

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{AppError, ErrorSource};
use crate::playback::cache::AudioCache;
use crate::playback::convert::{to_stereo, ChannelFormat, RateConverter};
use crate::playback::decoder::{Decoded, DecodedStream, Seeked};
use crate::playback::loader::{self, Loader};
use crate::playback::output::AudioOutput;
use crate::playback::refresh::StreamRefresher;

/// How long the engine waits for a command before topping the buffer up.
const TICK: Duration = Duration::from_millis(20);

/// How often the UI hears about the position.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// Packets decoded per tick before yielding to commands.
const PACKETS_PER_TICK: usize = 64;

/// A request from the UI. Sending is non-blocking: loading a track never
/// stalls the frame that starts it.
#[derive(Debug)]
pub enum Command {
    /// Replace the current stream with a resolved URL. Opens paused.
    ///
    /// `track_id` travels with the URL because a refresh needs it and the
    /// engine holds no resolve chain of its own.
    Load { track_id: String, url: String },
    Play,
    Pause,
    Seek { position_ms: u64 },
    Stop,
    SetVolume { volume: f32 },
    /// Apply audio preset settings (speed/pitch/reverb/distortion).
    SetAudioPreset { settings: crate::playback::presets::AudioSettings },
}

/// What the UI learns from the engine.
#[derive(Debug, Clone)]
pub enum PlayerEvent {
    /// The stream opened: show the duration and the progress bar.
    Loaded {
        duration_ms: u64,
        sample_rate: u32,
        channels: u16,
    },
    /// Playing / paused / ended / failed.
    State(PlaybackState),
    /// Position tick, every 250 ms while a track is loaded.
    Progress {
        position_ms: u64,
        duration_ms: u64,
    },
    /// The track played to its end: advance the queue here.
    Ended,
    /// Playback stopped. Carries the classified error for the UI's banner.
    Failed(AppError),
}

/// Playback state, readable from any thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PlaybackState {
    Idle,
    Loading,
    Playing,
    Paused,
    Ended,
    Failed,
}

impl PlaybackState {
    const fn code(self) -> u8 {
        match self {
            PlaybackState::Idle => 0,
            PlaybackState::Loading => 1,
            PlaybackState::Playing => 2,
            PlaybackState::Paused => 3,
            PlaybackState::Ended => 4,
            PlaybackState::Failed => 5,
        }
    }

    const fn from_code(code: u8) -> Self {
        match code {
            1 => PlaybackState::Loading,
            2 => PlaybackState::Playing,
            3 => PlaybackState::Paused,
            4 => PlaybackState::Ended,
            5 => PlaybackState::Failed,
            _ => PlaybackState::Idle,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            PlaybackState::Idle => "idle",
            PlaybackState::Loading => "loading",
            PlaybackState::Playing => "playing",
            PlaybackState::Paused => "paused",
            PlaybackState::Ended => "ended",
            PlaybackState::Failed => "failed",
        }
    }
}

/// The UI handle for playback.
pub struct Player {
    commands: Sender<Command>,
    events: Receiver<PlayerEvent>,
    shared: Arc<Shared>,
}

impl Player {
    /// Spawn the engine thread. Nothing is playing until [`Player::load`].
    ///
    /// The refresher is mandatory (DECISION #6): a player cannot exist without
    /// a way to replace a refused URL, so a future UI cannot forget it.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn start(refresher: Arc<dyn StreamRefresher>) -> Result<Self, AppError> {
        Self::start_with_cache(refresher, None)
    }

    /// Like [`Player::start`], with an optional persistent audio cache for
    /// streamed tracks. `Player::start` keeps no cache on disk.
    pub fn start_with_cache(
        refresher: Arc<dyn StreamRefresher>,
        audio_cache: Option<AudioCache>,
    ) -> Result<Self, AppError> {
        let (command_tx, command_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let shared = Arc::new(Shared::new());

        let engine_shared = Arc::clone(&shared);

        // The `cpal` stream is deliberately `!Send`, so the engine is built
        // *inside* the thread that owns it.
        thread::Builder::new()
            .name("audio-engine".to_owned())
            .spawn(move || {
                let engine = Engine {
                    commands: command_rx,
                    events: event_tx,
                    shared: engine_shared,
                    stream: None,
                    loader: None,
                    loader_alive: Arc::new(AtomicBool::new(false)),
                    generation: 0,
                    refresher,
                    audio_cache,
                    volume: 1.0,
                    audio_settings: crate::playback::presets::AudioSettings::default(),
                    last_progress: Instant::now(),
                    play_when_ready: false,
                    seek_when_ready: None,
                };

                engine.run();
            })
            .map_err(|error| {
                AppError::permanent(
                    ErrorSource::Playback,
                    format!("cannot start the audio engine: {error}"),
                    None,
                )
            })?;

        Ok(Self {
            commands: command_tx,
            events: event_rx,
            shared,
        })
    }

    /// Resolve-to-playback boundary: hand the engine the track id and its
    /// resolved URL. The `Loaded` event follows when the stream is open.
    pub fn load(&self, track_id: impl Into<String>, url: impl Into<String>) {
        self.abort_wait();
        self.send(Command::Load {
            track_id: track_id.into(),
            url: url.into(),
        });
    }

    pub fn play(&self) {
        self.send(Command::Play);
    }

    pub fn pause(&self) {
        self.abort_wait();
        self.send(Command::Pause);
    }

    pub fn seek(&self, position_ms: u64) {
        self.abort_wait();
        self.send(Command::Seek { position_ms });
    }

    pub fn stop(&self) {
        self.abort_wait();
        self.send(Command::Stop);
    }

    /// Wake a read or seek that is blocked on the download edge, so the
    /// command behind it is answered instead of waiting for more bytes.
    fn abort_wait(&self) {
        self.shared.abort.store(true, Ordering::SeqCst);
    }

    pub fn set_volume(&self, volume: f32) {
        self.send(Command::SetVolume { volume });
    }

    /// Apply audio preset settings (Riff-style presets; see
    /// [`crate::playback::presets`]). Takes effect on the next
    /// converted block; the resampler is rebuilt and DSP state reset.
    pub fn set_audio_settings(&self, settings: crate::playback::presets::AudioSettings) {
        self.send(Command::SetAudioPreset { settings });
    }

    /// Convenience: apply a named preset's settings.
    pub fn set_preset(&self, preset: crate::playback::presets::AudioPreset) {
        self.set_audio_settings(preset.settings());
    }

    pub fn state(&self) -> PlaybackState {
        self.shared.state()
    }

    pub fn position_ms(&self) -> u64 {
        self.shared.position_ms()
    }

    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn duration_ms(&self) -> u64 {
        self.shared.duration_ms.load(Ordering::Relaxed)
    }

    /// The gain the engine last applied to the output. Exposed to the in-crate
    /// tests only; the UI sets volume without reading it back.
    #[cfg(test)]
    pub fn applied_volume(&self) -> f32 {
        f32::from_bits(self.shared.volume.load(Ordering::Relaxed))
    }

    /// Whether the loader thread of the most recent [`Player::load`] is still
    /// running. Exposed for the cancellation tests (DECISION #8); the UI does
    /// not need it.
    #[doc(hidden)]
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn loader_running(&self) -> bool {
        self.shared.loader_running.load(Ordering::Relaxed)
    }

    /// Non-blocking event poll, for the UI's frame loop.
    pub fn poll(&self) -> Option<PlayerEvent> {
        self.events.try_recv().ok()
    }

    /// Blocking receiver, for tests and background consumers.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn events(&self) -> &Receiver<PlayerEvent> {
        &self.events
    }

    fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            tracing::warn!(
                target: "playback",
                "the audio engine is gone; command dropped"
            );
        }
    }
}

/// Atomics the UI reads and the engine writes.
struct Shared {
    state: AtomicU8,
    position_frames: AtomicU64,
    duration_ms: AtomicU64,
    sample_rate: AtomicU32,
    /// The gain last applied to the output, as `f32` bits.
    volume: AtomicU32,
    /// True while the loader thread of the current load is alive.
    loader_running: AtomicBool,
    /// Set by `Player` before a command that must interrupt a read waiting on
    /// the download edge (M1.5 progressive spooling). Shared with the loader.
    abort: Arc<AtomicBool>,
}

impl Shared {
    fn new() -> Self {
        Self {
            state: AtomicU8::new(PlaybackState::Idle.code()),
            position_frames: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            sample_rate: AtomicU32::new(48_000),
            volume: AtomicU32::new(1.0f32.to_bits()),
            loader_running: AtomicBool::new(false),
            abort: Arc::new(AtomicBool::new(false)),
        }
    }

    fn state(&self) -> PlaybackState {
        PlaybackState::from_code(self.state.load(Ordering::Relaxed))
    }

    fn set_state(&self, state: PlaybackState) {
        self.state.store(state.code(), Ordering::Relaxed);
    }

    fn position_ms(&self) -> u64 {
        let rate = u64::from(self.sample_rate.load(Ordering::Relaxed));
        if rate == 0 {
            return 0;
        }
        self.position_frames
            .load(Ordering::Relaxed)
            .saturating_mul(1000)
            / rate
    }
}

/// One open track: decoder, output and the state in between.
struct OpenStream {
    decoded: DecodedStream,
    output: AudioOutput,
    converter: RateConverter,
    /// Converted samples the output queue has not accepted yet.
    pending: Vec<f32>,
    paused: bool,
    /// Frames to drop after a seek, at the source rate, so the position is
    /// exact even though the demuxer seeks to the start of a packet.
    skip_source_frames: usize,
    eof: bool,
    /// Frames before this stream's first sample (0, or the seek target).
    base_frames: u64,
    /// DSP effect chain (None when settings are neutral).
    fx: Option<crate::playback::presets::FxChain>,
    /// Source-timeline frames per output frame (preset speed fix-up).
    position_scale: f64,
    /// `AudioOutput::frames_played()` at the moment the current seek took
    /// effect. The output counter is cumulative and never reset, so the
    /// position is `base_frames + (frames_played - seek_base_played)`
    /// (DECISION #14).
    seek_base_played: u64,
}

struct Engine {
    commands: Receiver<Command>,
    events: Sender<PlayerEvent>,
    shared: Arc<Shared>,
    stream: Option<OpenStream>,
    /// The loader of the current `Load`, if one is still running.
    loader: Option<Loader>,
    /// Liveness of the most recent loader thread, so a cancelled one can be
    /// observed to exit (DECISION #8 failure mode 2).
    loader_alive: Arc<AtomicBool>,
    /// Bumped by every `Load`, `Stop` and close; a loader answers with the
    /// generation it was started for, and the engine drops anything stale.
    generation: u64,
    refresher: Arc<dyn StreamRefresher>,
    /// Optional persistent audio cache; completed downloads are stored there
    /// and later loads open the cached file without the network.
    audio_cache: Option<AudioCache>,
    volume: f32,
    audio_settings: crate::playback::presets::AudioSettings,
    last_progress: Instant,
    /// A `Play` that arrived while a load was still running (issue #11).
    /// Applied when the loader hands the stream over, so `load(); play()`
    /// starts playback instead of dropping the command.
    play_when_ready: bool,
    /// The latest `Seek` that arrived while a load was still running (issue
    /// #11 DECISION). Applied before the output starts, so the first audible
    /// sample is at the target instead of 0.
    seek_when_ready: Option<u64>,
}

impl Engine {
    fn run(mut self) {
        // Repay debt 3: a crash leaves a spool in temp because cleanup only
        // runs on drop. Sweep the leftovers once, before anything new is
        // written, and only files old enough that no live instance owns them.
        let swept = crate::playback::decoder::sweep_orphan_spools();
        if swept > 0 {
            tracing::info!(target: "playback", "swept {swept} orphaned stream spool(s)");
        }

        loop {
            // Drain everything already queued before touching the decoder, so
            // a command that arrived while a read was blocked is handled
            // without starting another blocking read first.
            while let Ok(command) = self.commands.try_recv() {
                self.shared.abort.store(false, Ordering::SeqCst);
                self.handle(command);
            }

            self.maintain();

            match self.commands.recv_timeout(TICK) {
                Ok(command) => {
                    self.shared.abort.store(false, Ordering::SeqCst);
                    self.handle(command);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }

        self.close();
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Load { track_id, url } => self.load(&track_id, &url),
            Command::Play => self.set_paused(false),
            Command::Pause => self.set_paused(true),
            Command::Seek { position_ms } => self.seek(position_ms),
            Command::Stop => self.stop(),
            Command::SetVolume { volume } => {
                self.volume = volume.clamp(0.0, 1.0);
                if let Some(stream) = &self.stream {
                    stream.output.set_volume(self.volume);
                    self.shared
                        .volume
                        .store(self.volume.to_bits(), Ordering::Relaxed);
                }
                // While Loading no stream exists: `start_stream` applies the
                // stored gain and publishes it once the output is open.
            }
            Command::SetAudioPreset { settings } => {
                self.audio_settings = settings;
                if let Some(stream) = &mut self.stream {
                    Self::rebuild_fx(stream, settings);
                }
            }
        }
    }

    /// Rebuild converter + FX for the current audio settings after a
    /// preset change (pending converted audio is dropped, like a seek).
    fn rebuild_fx(stream: &mut OpenStream, settings: crate::playback::presets::AudioSettings) {
        let tied = settings.tied_factor();
        let effective_rate = ((stream.decoded.sample_rate as f64 * tied).round() as u32).max(1);
        if let Ok(converter) = crate::playback::convert::RateConverter::new(
            effective_rate,
            stream.output.sample_rate(),
        ) {
            stream.converter = converter;
        }
        stream.pending.clear();
        stream.fx = if settings.is_neutral() {
            None
        } else {
            Some(crate::playback::presets::FxChain::new(&settings, stream.output.sample_rate()))
        };
        stream.position_scale = settings.position_scale();
    }

    fn load(&mut self, track_id: &str, url: &str) {
        // Cancels any loader in flight and invalidates its result, so a late
        // stream can never become the current one (DECISION #8).
        self.close();

        self.shared.set_state(PlaybackState::Loading);
        self.emit(PlayerEvent::State(PlaybackState::Loading));

        let generation = self.generation;

        // DECISION #8: the network does not run on the engine thread, so Stop,
        // Pause and a newer Load are answered while a spool or a refresh waits.
        match loader::spawn(
            generation,
            track_id.to_owned(),
            url.to_owned(),
            Arc::clone(&self.refresher),
            Arc::clone(&self.shared.abort),
            self.audio_cache.clone(),
        ) {
            Ok(spawned) => {
                self.loader_alive = Arc::clone(&spawned.alive);
                self.loader = Some(spawned);
            }
            Err(error) => self.fail(AppError::transient(
                ErrorSource::Playback,
                format!("cannot start the loader: {error}"),
            )),
        }
    }

    /// Fold a finished loader into playback, or drop it when a newer `Load` or
    /// a `Stop` has invalidated it.
    fn poll_loader(&mut self) {
        let Some(loader) = self.loader.as_ref() else {
            return;
        };

        let outcome = match loader.outcome.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.loader = None;
                self.fail(AppError::transient(
                    ErrorSource::Playback,
                    "the loader thread ended without an answer".to_owned(),
                ));
                return;
            }
        };

        self.loader = None;

        if outcome.generation != self.generation {
            // Dropping the stale stream deletes its spool file.
            tracing::debug!(
                target: "playback",
                "dropping a stale load (generation {})",
                outcome.generation
            );
            return;
        }

        match outcome.result {
            Ok(decoded) => self.start_stream(decoded, outcome.elapsed),
            Err(error) => self.fail(error),
        }
    }

    /// The engine half of a load: output device, converter, events.
    fn start_stream(&mut self, decoded: DecodedStream, elapsed: Duration) {
        let output = match AudioOutput::open() {
            Ok(output) => output,
            Err(error) => {
                self.fail(error);
                return;
            }
        };

        let settings = self.audio_settings;
        let tied = settings.tied_factor();
        let effective_rate = ((decoded.sample_rate as f64 * tied).round() as u32).max(1);
        let converter = match RateConverter::new(effective_rate, output.sample_rate()) {
            Ok(converter) => converter,
            Err(error) => {
                self.fail(error);
                return;
            }
        };

        output.set_volume(self.volume);
        self.shared
            .volume
            .store(self.volume.to_bits(), Ordering::Relaxed);
        output.set_active(false);

        let duration_ms = decoded.duration_ms;

        self.shared
            .sample_rate
            .store(output.sample_rate(), Ordering::Relaxed);
        self.shared
            .duration_ms
            .store(duration_ms, Ordering::Relaxed);
        self.shared
            .position_frames
            .store(0, Ordering::Relaxed);

        // Spooling is the M1 path, so the load cost is logged rather than
        // guessed: it is the debt that M1.5 repays (DECISION #3). The time is
        // the loader's, measured on its own thread.
        tracing::info!(
            target: "playback",
            "loaded in {} ms, {} bytes spooled",
            elapsed.as_millis(),
            decoded.spooled_bytes
        );

        let output_rate = output.sample_rate();
        let mut stream = OpenStream {
            decoded,
            output,
            converter,
            pending: Vec::new(),
            paused: true,
            skip_source_frames: 0,
            eof: false,
            base_frames: 0,
            seek_base_played: 0,
            fx: if settings.is_neutral() {
                None
            } else {
                Some(crate::playback::presets::FxChain::new(&settings, output_rate))
            },
            position_scale: settings.position_scale(),
        };

        // Issue #11 DECISION: position a `Seek` that arrived while the loader
        // was running before the output can start, so the first audible sample
        // is at the target. If the target is past the downloaded edge the seek
        // waits; a command that interrupts it leaves the output inactive and
        // `maintain` retries, so nothing before the target is heard.
        let mut deferred = false;
        if let Some(position) = self.seek_when_ready.take() {
            let target = if duration_ms > 0 {
                position.min(duration_ms)
            } else {
                position
            };
            let rate = u64::from(stream.output.sample_rate());
            let base = target.saturating_mul(rate) / 1000;

            match stream.decoded.seek(target) {
                Ok(Seeked::Moved) => {
                    stream.base_frames = base;
                    // The output has not been activated yet, so the counter is
                    // still at its initial value; recording it keeps the
                    // formula uniform with a live seek (DECISION #14).
                    stream.seek_base_played = stream.output.frames_played();
                    self.shared
                        .position_frames
                        .store(base, Ordering::Relaxed);
                }
                Ok(Seeked::Deferred) => {
                    self.seek_when_ready = Some(target);
                    deferred = true;
                }
                Err(error) => {
                    self.fail(error);
                    return;
                }
            }
        }

        self.emit(PlayerEvent::Loaded {
            duration_ms,
            sample_rate: stream.output.sample_rate(),
            channels: stream.output.channels(),
        });

        // Issue #11: apply a `Play` that arrived while the loader was running.
        let paused = !self.play_when_ready || deferred;
        self.play_when_ready = false;
        stream.paused = paused;

        if !paused {
            stream.output.set_active(true);
        }

        self.stream = Some(stream);

        let state = if paused {
            PlaybackState::Paused
        } else {
            PlaybackState::Playing
        };
        self.shared.set_state(state);
        self.emit(PlayerEvent::State(state));
    }

    fn set_paused(&mut self, paused: bool) {
        let Some(stream) = self.stream.as_mut() else {
            // Issue #11: `load(); play()` is the natural caller sequence, and
            // the loader now answers after the load returns. Remember the
            // intent instead of dropping the command. `Pause` cancels it, and
            // `Stop`/`Load` cancel it through `close()`.
            if paused {
                self.play_when_ready = false;
            } else if self.shared.state() == PlaybackState::Loading {
                self.play_when_ready = true;
            }
            return;
        };

        if stream.paused == paused {
            return;
        }

        stream.paused = paused;
        stream.output.set_active(!paused);

        let state = if paused {
            PlaybackState::Paused
        } else {
            PlaybackState::Playing
        };

        self.shared.set_state(state);
        self.emit(PlayerEvent::State(state));
        self.emit(PlayerEvent::Progress {
            position_ms: self.shared.position_ms(),
            duration_ms: self.shared.duration_ms.load(Ordering::Relaxed),
        });
    }

    fn seek(&mut self, position_ms: u64) {
        let duration = self.shared.duration_ms.load(Ordering::Relaxed);

        if self.stream.is_none() {
            // Issue #11 DECISION: a `Seek` during Loading is remembered (latest
            // wins) and applied before the output starts. It is not clamped
            // yet: `duration_ms` still belongs to the previous track.
            if self.shared.state() == PlaybackState::Loading {
                self.seek_when_ready = Some(position_ms);
            }
            return;
        }

        let target = if duration > 0 {
            position_ms.min(duration)
        } else {
            position_ms
        };

        // An explicit seek supersedes a remembered one, whether this stream
        // was positioned already or a retry is still pending.
        self.seek_when_ready = None;

        let Some(stream) = self.stream.as_mut() else {
            return;
        };

        let rate = u64::from(stream.output.sample_rate());
        let base = target.saturating_mul(rate) / 1000;
        let previous_base = stream.base_frames;
        let previous_played = stream.seek_base_played;

        // Silence the output before touching the ring buffer, so the position
        // counter cannot advance past the new target.
        stream.output.set_active(false);
        stream.output.clear();
        stream.pending.clear();
        stream.converter.reset();
        if let Some(fx) = &mut stream.fx {
            fx.reset();
        }
        stream.skip_source_frames = 0;
        stream.eof = false;
        stream.base_frames = base;

        match stream.decoded.seek(target) {
            Ok(Seeked::Moved) => {
                // DECISION #14: the callback counts frames only while the
                // output is active, and the queue is now empty, so this is the
                // last moment the counter can be read without new frames. It
                // is taken immediately before reactivation.
                stream.seek_base_played = stream.output.frames_played();
                self.shared
                    .position_frames
                    .store(base, Ordering::Relaxed);

                let resume = !stream.paused;
                stream.output.set_active(resume);

                self.emit(PlayerEvent::Progress {
                    position_ms: target,
                    duration_ms: duration,
                });
            }
            Ok(Seeked::Deferred) => {
                // Past the downloaded edge and interrupted by a command: keep
                // the old position instead of failing the track.
                stream.base_frames = previous_base;
                stream.seek_base_played = previous_played;
                self.shared
                    .position_frames
                    .store(previous_base, Ordering::Relaxed);

                let resume = !stream.paused;
                stream.output.set_active(resume);
            }
            Err(error) => {
                stream.output.set_active(false);
                self.fail(error);
            }
        }
    }

    /// Finish a remembered seek whose first attempt hit the download edge and
    /// was interrupted by a command (M1.5 progressive spooling).
    ///
    /// The output stays inactive while it waits, so no audio before the target
    /// is heard; a second interruption just leaves the intent pending.
    fn retry_pending_seek(&mut self) {
        let Some(position) = self.seek_when_ready else {
            return;
        };
        if self.stream.is_none() {
            return;
        }

        let duration = self.shared.duration_ms.load(Ordering::Relaxed);
        let target = if duration > 0 {
            position.min(duration)
        } else {
            position
        };

        enum Outcome {
            Moved(u64),
            Deferred,
            Failed(AppError),
        }

        let outcome = {
            let stream = self.stream.as_mut().expect("checked above");
            let rate = u64::from(stream.output.sample_rate());
            let base = target.saturating_mul(rate) / 1000;

            match stream.decoded.seek(target) {
                Ok(Seeked::Moved) => {
                    // Applying a deferred seek is a seek like any other: drop
                    // queued audio and snapshot the cumulative counter before
                    // the output is reactivated (DECISION #14).
                    stream.output.set_active(false);
                    stream.output.clear();
                    stream.pending.clear();
                    stream.converter.reset();
                    if let Some(fx) = &mut stream.fx {
                        fx.reset();
                    }
                    stream.skip_source_frames = 0;
                    stream.eof = false;
                    stream.base_frames = base;
                    stream.seek_base_played = stream.output.frames_played();
                    Outcome::Moved(base)
                }
                Ok(Seeked::Deferred) => Outcome::Deferred,
                Err(error) => Outcome::Failed(error),
            }
        };

        match outcome {
            Outcome::Moved(base) => {
                self.seek_when_ready = None;
                self.shared
                    .position_frames
                    .store(base, Ordering::Relaxed);
                if let Some(stream) = self.stream.as_mut() {
                    let resume = !stream.paused;
                    stream.output.set_active(resume);
                }
                self.emit(PlayerEvent::Progress {
                    position_ms: target,
                    duration_ms: duration,
                });
            }
            Outcome::Deferred => {}
            Outcome::Failed(error) => {
                self.seek_when_ready = None;
                self.fail(error);
            }
        }
    }

    fn stop(&mut self) {
        self.close();
        self.shared.position_frames.store(0, Ordering::Relaxed);
        self.shared.duration_ms.store(0, Ordering::Relaxed);
        self.shared.set_state(PlaybackState::Idle);
        self.emit(PlayerEvent::State(PlaybackState::Idle));
    }

    fn maintain(&mut self) {
        self.poll_loader();
        self.retry_pending_seek();

        self.shared
            .loader_running
            .store(self.loader_alive.load(Ordering::Relaxed), Ordering::Relaxed);

        // While a remembered seek is still waiting for the download, decoding
        // from 0 would only fill the queue with audio that is about to be
        // discarded.
        if self.seek_when_ready.is_none() {
            self.fill();
        }

        if self.stream.is_some() {
            let frames = self.position_frames();
            self.shared
                .position_frames
                .store(frames, Ordering::Relaxed);
        }

        if self.last_progress.elapsed() >= PROGRESS_EVERY {
            self.last_progress = Instant::now();

            let state = self.shared.state();
            if matches!(state, PlaybackState::Playing | PlaybackState::Paused) {
                self.emit(PlayerEvent::Progress {
                    position_ms: self.shared.position_ms(),
                    duration_ms: self.shared.duration_ms.load(Ordering::Relaxed),
                });
            }
        }

        if self.finished() {
            let duration = self.shared.duration_ms.load(Ordering::Relaxed);

            if let Some(stream) = self.stream.as_mut() {
                stream.output.set_active(false);
            }

            self.shared.set_state(PlaybackState::Ended);
            self.emit(PlayerEvent::Progress {
                position_ms: duration,
                duration_ms: duration,
            });
            self.emit(PlayerEvent::State(PlaybackState::Ended));
            self.emit(PlayerEvent::Ended);
        }
    }

    /// Top the output queue up from the decoder.
    fn fill(&mut self) {
        let Some(mut stream) = self.stream.take() else {
            return;
        };

        let mut failure = None;

        if !stream.paused {
            let capacity = stream.output.capacity_samples();
            let mut packets = 0;

            while stream.output.queued_samples() < capacity && packets < PACKETS_PER_TICK {
                if !stream.pending.is_empty() {
                    let accepted = stream.output.push(&stream.pending);
                    stream.pending.drain(..accepted);

                    if !stream.pending.is_empty() {
                        break;
                    }

                    continue;
                }

                if stream.eof {
                    break;
                }

                match stream.decoded.next_packet() {
                    Ok(Decoded::Samples(samples)) => {
                        let format = ChannelFormat::from_count(stream.decoded.channels);
                        let stereo = to_stereo(&samples, format);
                        let stereo = skip_frames(stereo, &mut stream.skip_source_frames);
                        let mut converted = stream.converter.process(&stereo);
                        if let Some(fx) = &mut stream.fx {
                            converted = fx.process(&converted);
                        }
                        stream.pending = converted;
                        packets += 1;
                    }
                    Ok(Decoded::End) => {
                        stream.eof = true;
                        if let Some(fx) = &mut stream.fx {
                            let tail = fx.flush();
                            stream.pending.extend(tail);
                        }
                    }
                    Ok(Decoded::Wait) => break,
                    Err(error) => {
                        failure = Some(error);
                        break;
                    }
                }
            }
        }

        if let Some(error) = failure {
            stream.output.set_active(false);
            self.stream = Some(stream);
            self.fail(error);
            return;
        }

        self.stream = Some(stream);
    }

    fn position_frames(&self) -> u64 {
        match &self.stream {
            // DECISION #14: `frames_played()` is cumulative since the output
            // opened, so subtract the snapshot taken when the current seek
            // took effect. It is never reset or rebased.
            Some(stream) => {
                let delta = stream
                    .output
                    .frames_played()
                    .saturating_sub(stream.seek_base_played);
                stream.base_frames + (delta as f64 * stream.position_scale) as u64
            }
            None => 0,
        }
    }

    /// True once the decoder finished and the output queue drained.
    fn finished(&self) -> bool {
        if self.shared.state() == PlaybackState::Ended {
            return false;
        }

        match &self.stream {
            Some(stream) => {
                !stream.paused
                    && stream.eof
                    && stream.pending.is_empty()
                    && stream.output.queued_samples() == 0
            }
            None => false,
        }
    }

    fn close(&mut self) {
        // A new generation invalidates whatever a loader is still doing; the
        // flag then tells it to stop early and delete its own spool.
        self.generation = self.generation.wrapping_add(1);

        if let Some(loader) = self.loader.take() {
            loader.cancel.cancel();
        }

        if let Some(stream) = self.stream.take() {
            stream.output.set_active(false);
            stream.output.clear();
        }

        // A pending `Play` or `Seek` belongs to the track that was just
        // dropped (issue #11 DECISION: Stop and a newer Load clear intent).
        self.play_when_ready = false;
        self.seek_when_ready = None;
    }

    fn fail(&mut self, error: AppError) {
        tracing::warn!(target: "playback", "playback failed: {error}");

        self.close();
        self.shared.set_state(PlaybackState::Failed);
        self.emit(PlayerEvent::State(PlaybackState::Failed));
        self.emit(PlayerEvent::Failed(error));
    }

    fn emit(&self, event: PlayerEvent) {
        if self.events.send(event).is_err() {
            tracing::debug!(target: "playback", "no listener is left for playback events");
        }
    }
}

/// Drop leading stereo frames after a seek.
fn skip_frames(samples: Vec<f32>, remaining: &mut usize) -> Vec<f32> {
    if *remaining == 0 {
        return samples;
    }

    let frames = samples.len() / 2;

    if frames <= *remaining {
        *remaining -= frames;
        return Vec::new();
    }

    let drop = *remaining * 2;
    *remaining = 0;

    samples[drop..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_frames_drops_whole_frames() {
        let mut remaining = 3;
        assert_eq!(skip_frames(vec![0.0, 0.0, 1.0, 1.0], &mut remaining), Vec::<f32>::new());
        assert_eq!(remaining, 1);

        let mut remaining = 1;
        assert_eq!(
            skip_frames(vec![0.0, 0.0, 1.0, 1.0], &mut remaining),
            vec![1.0, 1.0]
        );
        assert_eq!(remaining, 0);
    }

    #[test]
    fn skip_frames_is_a_pass_through_without_pending_skips() {
        let mut remaining = 0;
        assert_eq!(
            skip_frames(vec![0.5, 0.5], &mut remaining),
            vec![0.5, 0.5]
        );
    }

    #[test]
    fn states_round_trip_through_the_shared_byte() {
        for state in [
            PlaybackState::Idle,
            PlaybackState::Loading,
            PlaybackState::Playing,
            PlaybackState::Paused,
            PlaybackState::Ended,
            PlaybackState::Failed,
        ] {
            assert_eq!(PlaybackState::from_code(state.code()), state);
        }
    }

    struct NoRefresh;

    impl StreamRefresher for NoRefresh {
        fn refresh(&self, _track_id: &str) -> Result<String, AppError> {
            Err(AppError::transient(
                ErrorSource::Playback,
                "no refresher in this test",
            ))
        }
    }

    struct PointAt(String);

    impl StreamRefresher for PointAt {
        fn refresh(&self, _track_id: &str) -> Result<String, AppError> {
            Ok(self.0.clone())
        }
    }

    /// Stands in for a refresher that runs into its deadline: it blocks for a
    /// while, then answers transiently, exactly like `ChainRefresher`.
    struct SlowRefusal(Duration);

    impl StreamRefresher for SlowRefusal {
        fn refresh(&self, track_id: &str) -> Result<String, AppError> {
            thread::sleep(self.0);
            Err(AppError::transient(
                ErrorSource::Streaming,
                format!("refresh timed out after 20 ms for {track_id}"),
            ))
        }
    }

    #[test]
    fn loading_is_emitted_before_the_download_starts() {
        // Port 9 on loopback refuses immediately, so this exercises the load
        // path (state, event, spool failure) without a network or a device.
        let player = Player::start(Arc::new(NoRefresh)).expect("engine starts");
        player.load("yt:test", "http://127.0.0.1:9/audio");

        let mut seen = Vec::new();
        while let Ok(event) = player.events().recv_timeout(Duration::from_secs(15)) {
            let done = matches!(event, PlayerEvent::Failed(_));
            seen.push(event);
            if done {
                break;
            }
        }

        assert!(
            matches!(
                seen.first(),
                Some(PlayerEvent::State(PlaybackState::Loading))
            ),
            "the first event must be Loading, got {seen:?}"
        );
        assert!(
            matches!(seen.last(), Some(PlayerEvent::Failed(_))),
            "an unreachable stream must fail after Loading, got {seen:?}"
        );
    }

    #[test]
    fn a_refused_stream_is_refreshed_and_loads() {
        // Needs an audio device, like the live probes: `Loaded` is emitted only
        // once the output stream is open.
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        let audio = wav_bytes(0.5, 8_000);
        let dead = serve(audio.clone(), vec![Step::Refuse(403)]);
        let fresh = serve(audio, vec![Step::Send { limit: None }]);

        let player = Player::start(Arc::new(PointAt(fresh.url.clone()))).expect("engine");
        player.load("yt:test", dead.url.clone());

        let mut events = Vec::new();
        let mut loaded = false;
        while let Ok(event) = player.events().recv_timeout(Duration::from_secs(10)) {
            let failed = matches!(event, PlayerEvent::Failed(_));
            if matches!(event, PlayerEvent::Loaded { .. }) {
                loaded = true;
                events.push(event);
                break;
            }
            events.push(event);
            if failed {
                break;
            }
        }

        assert!(loaded, "Loaded must arrive after a refresh: {events:?}");
        assert!(
            !events.iter().any(|event| matches!(event, PlayerEvent::Failed(_))),
            "a refreshed stream must not surface a failure: {events:?}"
        );
    }

    #[test]
    fn the_engine_still_answers_stop_after_a_refresh_timeout() {
        // A 403 makes the decoder refresh; the refresher then burns its whole
        // (shortened) deadline and fails. The engine must be back at its
        // command loop afterwards, ready to answer Stop.
        //
        // This proves Stop **after** the deadline only. While the refresh is in
        // flight the engine thread is blocked and Stop is queued, not answered
        // — that window is ruled on in DECISION #8 and closed by the loader
        // thread in M1.5.
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        let dead = serve(wav_bytes(0.2, 8_000), vec![Step::Refuse(403)]);

        let player = Player::start(Arc::new(SlowRefusal(Duration::from_millis(300))))
            .expect("engine starts");
        player.load("yt:test", dead.url.clone());

        let mut failed = false;
        while let Ok(event) = player.events().recv_timeout(Duration::from_secs(10)) {
            if matches!(event, PlayerEvent::Failed(_)) {
                failed = true;
                break;
            }
        }

        assert!(failed, "a refresh that errors must surface as Failed");
        assert_eq!(player.state(), PlaybackState::Failed);

        player.stop();

        let mut idle = false;
        while let Ok(event) = player.events().recv_timeout(Duration::from_secs(2)) {
            if matches!(event, PlayerEvent::State(PlaybackState::Idle)) {
                idle = true;
                break;
            }
        }

        assert!(
            idle,
            "Stop must be answered once the refresh deadline has passed"
        );
        assert_eq!(player.state(), PlaybackState::Idle);
    }

    /// Corrupt the first byte of a run of Opus frames in a WebM file, so the
    /// decoder answers `invalid packet` instead of decoding. The fixture comes
    /// from `ffmpeg`, so every audio frame sits in a SimpleBlock inside a
    /// Cluster and the container itself stays valid.
    fn corrupt_opus_frames(bytes: &mut [u8]) {
        fn varint(bytes: &[u8], at: usize, keep_marker: bool) -> Option<(usize, usize)> {
            let first = *bytes.get(at)?;
            let mut length = 1usize;
            let mut marker = 0x80u8;
            while length <= 8 && first & marker == 0 {
                marker >>= 1;
                length += 1;
            }
            if length > 8 {
                return None;
            }
            let mut value = if keep_marker {
                usize::from(first)
            } else {
                usize::from(first & (marker - 1))
            };
            for offset in 1..length {
                value = (value << 8) | usize::from(*bytes.get(at + offset)?);
            }
            Some((value, length))
        }

        fn walk(bytes: &[u8], start: usize, end: usize, blocks: &mut Vec<usize>) {
            let mut at = start;
            while at < end {
                let Some((id, id_len)) = varint(bytes, at, true) else {
                    return;
                };
                let Some((size, size_len)) = varint(bytes, at + id_len, false) else {
                    return;
                };
                let payload = at + id_len + size_len;
                if payload + size > end {
                    return;
                }
                if id == 0xA3 {
                    blocks.push(payload);
                } else if id == 0x1F43_B675 {
                    walk(bytes, payload, payload + size, blocks);
                }
                at = payload + size;
            }
        }

        let mut blocks = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let Some((id, id_len)) = varint(bytes, at, true) else {
                break;
            };
            let Some((size, size_len)) = varint(bytes, at + id_len, false) else {
                break;
            };
            let payload = at + id_len + size_len;
            if id == 0x1853_8067 {
                let end = (payload + size).min(bytes.len());
                walk(bytes, payload, end, &mut blocks);
                break;
            }
            at = payload + size;
        }

        for payload in blocks.iter().skip(100).take(10).copied() {
            let Some((_, track_len)) = varint(bytes, payload, false) else {
                continue;
            };
            // Track number, two timecode bytes, one flags byte, then the frame.
            let frame = payload + track_len + 3;
            if let Some(byte) = bytes.get_mut(frame) {
                *byte = 0xFF;
            }
        }
    }

    #[test]
    fn a_decoder_error_fails_the_track_instead_of_crashing() {
        // DECISION #10: the panic guard turns a fault into an `AppError`; this
        // proves the engine surface for the same path, with a packet the
        // decoder rejects (`invalid packet`) instead of a panic.
        use crate::test_support::http::{serve, Step};

        let mut bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/opus_transient.webm"
        ))
        .expect("transient fixture");
        corrupt_opus_frames(&mut bytes);

        let server = serve(bytes, vec![Step::Send { limit: None }]);
        let player = Player::start(Arc::new(NoRefresh)).expect("engine");
        player.load("yt:test", server.url.clone());
        player.play();

        let mut failure = None;
        while let Ok(event) = player.events().recv_timeout(Duration::from_secs(15)) {
            if let PlayerEvent::Failed(error) = event {
                failure = Some(error);
                break;
            }
        }

        let error = failure.expect("a corrupt Opus packet must surface as Failed");
        assert!(
            format!("{error}").contains("Opus packet"),
            "the failure must name the decoder error, got {error}"
        );
        assert_eq!(player.state(), PlaybackState::Failed);
    }

    /// A refresher that never answers, for the DECISION #8 tests.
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

    /// Answers after a delay, so a load can be superseded while it waits.
    struct DelayedPoint {
        url: String,
        delay: Duration,
    }

    impl StreamRefresher for DelayedPoint {
        fn refresh(&self, _track_id: &str) -> Result<String, AppError> {
            std::thread::sleep(self.delay);
            Ok(self.url.clone())
        }
    }

    /// DECISION #8, failure mode 4: while a refresh waits, the engine thread
    /// must still answer Stop.
    #[test]
    fn stop_is_answered_within_250_ms_during_a_refresh_wait() {
        use crate::test_support::http::{serve, Step};

        // Refused forever, so the spool has to ask the refresher, which hangs.
        let source = serve(
            vec![0u8; 1024],
            vec![Step::Refuse(403), Step::Refuse(403)],
        );

        let player = Player::start(Arc::new(NeverReturns)).expect("engine starts");
        player.load("yt:test", source.url.clone());

        // Let the loader reach the refresh.
        std::thread::sleep(Duration::from_millis(200));

        let started = std::time::Instant::now();
        player.stop();

        let mut idle_after = None;
        while let Ok(event) = player
            .events()
            .recv_timeout(Duration::from_secs(5))
        {
            if matches!(event, PlayerEvent::State(PlaybackState::Idle)) {
                idle_after = Some(started.elapsed());
                break;
            }
        }

        let idle_after = idle_after.expect("Stop must be answered while a refresh waits");
        println!("Stop answered in {idle_after:?} during a refresh wait");
        assert!(
            idle_after < Duration::from_millis(250),
            "Stop took {idle_after:?} during a refresh wait"
        );
    }

    /// DECISION #8, failure mode 1: a load superseded by a newer one must never
    /// deliver its stream afterwards.
    #[test]
    fn a_stale_load_never_becomes_the_loaded_track() {
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        // Slow: refused once, then a refresh that takes 400 ms before the file
        // is served. Fast: loads immediately and lasts 2 s instead of 20 s.
        let slow = serve(
            wav_bytes(20.0, 8_000),
            // Refuse the ranged request and its query-range fallback, so the
            // loader has to wait for the delayed refresher before streaming.
            vec![
                Step::Refuse(403),
                Step::Refuse(403),
                Step::Send { limit: None },
            ],
        );
        let fast = serve(wav_bytes(2.0, 8_000), vec![Step::Send { limit: None }]);

        let player = Player::start(Arc::new(DelayedPoint {
            url: slow.url.clone(),
            delay: Duration::from_millis(400),
        }))
        .expect("engine starts");

        player.load("yt:slow", slow.url.clone());
        std::thread::sleep(Duration::from_millis(100));
        player.load("yt:fast", fast.url.clone());

        let mut durations = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while std::time::Instant::now() < deadline && durations.is_empty() {
            if let Ok(PlayerEvent::Loaded { duration_ms, .. }) =
                player.events().recv_timeout(Duration::from_millis(100))
            {
                durations.push(duration_ms);
            }
        }

        assert_eq!(durations.len(), 1, "the fast load must report Loaded");
        assert!(
            durations[0].abs_diff(2_000) <= 50,
            "the loaded track is {} ms, not the fast one",
            durations[0]
        );

        // The slow load finishes during this window; its stream must be dropped
        // instead of replacing the current track.
        std::thread::sleep(Duration::from_secs(1));
        while let Ok(event) = player.events().recv_timeout(Duration::from_millis(100)) {
            if let PlayerEvent::Loaded { duration_ms, .. } = event {
                durations.push(duration_ms);
            }
        }

        assert_eq!(
            durations.len(),
            1,
            "a stale load produced Loaded: {durations:?}"
        );
        assert!(player.duration_ms().abs_diff(2_000) <= 50);

        player.stop();
    }

    /// DECISION #9: the position the engine reports after a seek is the
    /// requested target itself, not the container's quantised landing point.
    /// Paused first, so the counter cannot advance between seek and assertion.
    #[test]
    fn seek_reports_the_requested_position_exactly() {
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        let source = serve(
            wav_bytes(110.0, 8_000),
            vec![Step::Send { limit: None }],
        );

        let player = Player::start(Arc::new(NoRefresh)).expect("engine starts");
        player.load("yt:test", source.url.clone());

        let mut loaded = false;
        let mut failure = None;
        while let Ok(event) = player.events().recv_timeout(Duration::from_secs(20)) {
            match event {
                PlayerEvent::Loaded { .. } => {
                    loaded = true;
                    break;
                }
                PlayerEvent::Failed(error) => {
                    failure = Some(error.to_string());
                    break;
                }
                _ => {}
            }
        }
        assert!(loaded, "the fixture must load: {failure:?}");

        player.pause();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline
            && player.state() != PlaybackState::Paused
        {
            std::thread::sleep(Duration::from_millis(5));
        }

        for target in [10_000u64, 45_500, 90_000, 99_000] {
            player.seek(target);

            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline && player.position_ms() != target {
                std::thread::sleep(Duration::from_millis(5));
            }

            assert_eq!(
                player.position_ms(),
                target,
                "seeking to {target} ms reported a different position"
            );
        }

        player.stop();
    }

    /// DECISION #32 preset condition: a seek under every audio preset
    /// reports the requested position exactly (the engine rescales by
    /// `position_scale` internally; the host-visible position stays on
    /// the requested timeline).
    #[test]
    fn seek_is_exact_under_every_preset() {
        let _gate = seek_position_gate();
        use crate::playback::presets::AudioPreset;
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        let source = serve(
            wav_bytes(110.0, 8_000),
            vec![Step::Send { limit: None }],
        );

        let player = Player::start(Arc::new(NoRefresh)).expect("engine starts");
        player.load("yt:test", source.url.clone());

        let mut loaded = false;
        let mut failure = None;
        while let Ok(event) = player.events().recv_timeout(Duration::from_secs(20)) {
            match event {
                PlayerEvent::Loaded { .. } => {
                    loaded = true;
                    break;
                }
                PlayerEvent::Failed(error) => {
                    failure = Some(error.to_string());
                    break;
                }
                _ => {}
            }
        }
        assert!(loaded, "the fixture must load: {failure:?}");

        player.pause();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline
            && player.state() != PlaybackState::Paused
        {
            std::thread::sleep(Duration::from_millis(5));
        }

        for preset in AudioPreset::ALL {
            player.set_preset(preset);
            for target in [10_000u64, 45_500, 90_000] {
                player.seek(target);
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                while std::time::Instant::now() < deadline && player.position_ms() != target {
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert_eq!(
                    player.position_ms(),
                    target,
                    "{preset:?} seek to {target} ms reported a different position"
                );
            }
        }

        player.stop();
    }

    /// Serialises the #14 seek-position tests. They hold an audio stream open
    /// for several seconds; letting all of them plus the rest of the suite open
    /// devices at once starves the engine thread on this host (the #8 flake,
    /// wider). The device-open gate in `AudioOutput::open` cannot be held for a
    /// whole test, because the test would deadlock waiting for its own stream.
    fn seek_position_gate() -> std::sync::MutexGuard<'static, ()> {
        static GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        GATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Issue #14, failure mode 1: a seek issued while audio plays must report
    /// the target plus only the time played since, never the pre-seek position.
    #[test]
    fn seek_from_a_playing_stream_reports_target_plus_elapsed_only() {
        let _gate = seek_position_gate();
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        let source = serve(wav_bytes(110.0, 8_000), vec![Step::Send { limit: None }]);
        let player = Player::start(Arc::new(NoRefresh)).expect("engine starts");
        player.load("yt:test", source.url.clone());

        assert!(
            wait_for_state(&player, PlaybackState::Paused),
            "the fixture must load; state is {:?}",
            player.state()
        );

        for start in [0u64, 3_000, 10_000] {
            player.seek(start);
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline && player.position_ms() != start {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(player.position_ms(), start, "the starting seek must land");

            player.play();
            assert!(
                wait_for_state(&player, PlaybackState::Playing),
                "the stream must start from {start} ms"
            );

            let started = std::time::Instant::now();
            player.seek(60_000);

            // The engine thread can be starved while the rest of the suite
            // runs; wait for the seek to take effect, then measure the 500 ms
            // window from that point. The formula is what this asserts, and the
            // delay itself is bounded and printed.
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while std::time::Instant::now() < deadline && player.position_ms() < 60_000 {
                std::thread::sleep(Duration::from_millis(5));
            }
            let applied = started.elapsed().as_millis() as u64;
            assert!(
                player.position_ms() >= 60_000,
                "a seek from {start} ms was not applied within 10 s (position {} ms)",
                player.position_ms()
            );

            std::thread::sleep(Duration::from_millis(500));
            let elapsed = started.elapsed().as_millis() as u64;
            let position = player.position_ms();

            assert!(
                position >= 60_000,
                "a seek from {start} ms reported {position} ms, before its target"
            );
            assert!(
                position <= 60_000 + elapsed + 250,
                "a seek from {start} ms reported {position} ms, more than {elapsed} ms plus slack after the target"
            );
            println!(
                "seek from {start} ms applied after {applied} ms; +500 ms position {position} ms"
            );

            // Once the seek has taken effect the reported position must never
            // step backwards, even though the pre-seek counter keeps growing.
            let mut previous = position;
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(15));
                let now = player.position_ms();
                assert!(
                    now >= previous,
                    "the position went backwards after a seek: {previous} then {now}"
                );
                previous = now;
            }

            player.pause();
            assert!(wait_for_state(&player, PlaybackState::Paused));
        }

        player.stop();
    }

    /// Issue #14: two seeks in a row each report their own target, and a seek
    /// while paused stays exactly at the target.
    #[test]
    fn consecutive_and_paused_seeks_report_their_own_target() {
        let _gate = seek_position_gate();
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        let source = serve(wav_bytes(110.0, 8_000), vec![Step::Send { limit: None }]);
        let player = Player::start(Arc::new(NoRefresh)).expect("engine starts");
        player.load("yt:test", source.url.clone());
        assert!(wait_for_state(&player, PlaybackState::Paused));

        for target in [10_000u64, 45_500] {
            player.seek(target);
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline && player.position_ms() != target {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(
                player.position_ms(),
                target,
                "the seek to {target} ms reported a different position"
            );
        }

        // Paused means no frames are consumed, so the target must hold.
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(
            player.position_ms(),
            45_500,
            "a paused seek moved away from its target"
        );

        player.stop();
    }

    /// Issue #14: a seek to within one second of the end still reaches `Ended`.
    #[test]
    fn a_seek_near_the_end_still_ends() {
        let _gate = seek_position_gate();
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        let source = serve(wav_bytes(110.0, 8_000), vec![Step::Send { limit: None }]);
        let player = Player::start(Arc::new(NoRefresh)).expect("engine starts");
        player.load("yt:test", source.url.clone());
        assert!(wait_for_state(&player, PlaybackState::Paused));

        player.seek(109_000);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline && player.position_ms() != 109_000 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(player.position_ms(), 109_000);

        player.play();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while std::time::Instant::now() < deadline
            && player.state() != PlaybackState::Ended
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            player.state(),
            PlaybackState::Ended,
            "a seek to 109 s of 110 s must still end; position is {} ms",
            player.position_ms()
        );

        player.stop();
    }

    /// Issue #14 and #11: the deferred seek applied after loading reports
    /// exactly its target, and stays there while paused.
    #[test]
    fn a_deferred_seek_applied_after_loading_reports_exactly_its_target() {
        let _gate = seek_position_gate();
        let (player, _dead, _fresh) = slow_load();
        player.seek(1_000);

        assert!(
            wait_for_state(&player, PlaybackState::Paused),
            "the deferred seek must be applied before the output starts"
        );
        assert_eq!(player.position_ms(), 1_000);

        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            player.position_ms(),
            1_000,
            "the deferred seek drifted while paused"
        );

        player.stop();
    }

    #[test]
    fn shared_position_converts_frames_to_milliseconds() {
        let shared = Shared::new();
        shared.sample_rate.store(48_000, Ordering::Relaxed);
        shared.position_frames.store(24_000, Ordering::Relaxed);
        assert_eq!(shared.position_ms(), 500);
    }

    /// Issue #11: `load(); play()` is the sequence the `play` example and any
    /// UI use. The loader answers after `load()` returns, so the `Play` must be
    /// remembered instead of dropped when no stream exists yet.
    #[test]
    fn play_before_the_load_finishes_starts_playback() {
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        let source = serve(wav_bytes(2.0, 8_000), vec![Step::Send { limit: None }]);
        let player = Player::start(Arc::new(NoRefresh)).expect("engine starts");

        player.load("yt:test", source.url.clone());
        player.play();

        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut playing = false;
        let mut advanced = false;

        while std::time::Instant::now() < deadline {
            while let Ok(event) = player.events().try_recv() {
                match event {
                    PlayerEvent::State(PlaybackState::Playing) => playing = true,
                    PlayerEvent::Progress { position_ms, .. } if position_ms > 0 => {
                        advanced = true;
                    }
                    _ => {}
                }
            }
            if playing && advanced {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(
            playing,
            "a Play sent during Loading must not be dropped; state is {:?}",
            player.state()
        );
        assert!(
            advanced,
            "playback must advance after load(); play(); position is {} ms",
            player.position_ms()
        );

        player.stop();
    }

    /// A load that stays in `Loading` long enough to send commands into it: the
    /// first request is refused, and the refresher sleeps before answering.
    /// The extra server handles are returned so the URLs stay alive for the
    /// whole test.
    fn slow_load() -> (
        Player,
        crate::test_support::http::Server,
        crate::test_support::http::Server,
    ) {
        use crate::test_support::http::{serve, Step};
        use crate::test_support::wav_bytes;

        let audio = wav_bytes(2.0, 8_000);
        let dead = serve(audio.clone(), vec![Step::Refuse(403)]);
        let fresh = serve(audio, vec![Step::Send { limit: None }]);

        let player = Player::start(Arc::new(DelayedPoint {
            url: fresh.url.clone(),
            delay: Duration::from_millis(300),
        }))
        .expect("engine starts");

        player.load("yt:test", dead.url.clone());
        (player, dead, fresh)
    }

    fn wait_for_state(player: &Player, want: PlaybackState) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while std::time::Instant::now() < deadline {
            if player.state() == want {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        player.state() == want
    }

    /// Positions reported after `Loaded`, until one reaches `min` (or timeout).
    fn positions_after_loaded(player: &Player, min: u64) -> Vec<u64> {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let mut loaded = false;
        let mut seen = Vec::new();

        while std::time::Instant::now() < deadline {
            while let Ok(event) = player.events().try_recv() {
                match event {
                    PlayerEvent::Loaded { .. } => loaded = true,
                    PlayerEvent::Progress { position_ms, .. } if loaded => {
                        seen.push(position_ms);
                        if position_ms >= min {
                            return seen;
                        }
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        seen
    }

    /// Issue #11 DECISION, Seek row: a seek sent while the loader runs is
    /// applied before the output starts, so the first reported position is at
    /// the target, never at 0.
    #[test]
    fn seek_during_loading_positions_the_stream_before_audio() {
        let (player, _dead, _fresh) = slow_load();
        player.seek(1_000);
        player.play();

        let seen = positions_after_loaded(&player, 1_000);
        assert!(
            seen.last().is_some_and(|position| *position >= 1_000),
            "the remembered seek must be applied: {seen:?}"
        );
        assert!(
            seen.iter().all(|position| *position >= 1_000),
            "no position before the target may be reported after Loaded: {seen:?}"
        );

        player.stop();
    }

    /// Issue #11 DECISION: remembered intent is "latest wins".
    #[test]
    fn the_latest_seek_during_loading_wins() {
        let (player, _dead, _fresh) = slow_load();
        player.seek(500);
        player.seek(1_500);
        player.play();

        let seen = positions_after_loaded(&player, 1_500);
        assert!(
            seen.last().is_some_and(|position| *position >= 1_500),
            "only the last seek may be applied: {seen:?}"
        );

        player.stop();
    }

    /// `load(); play(); pause()` ends Paused: the last intent wins.
    #[test]
    fn play_then_pause_during_loading_ends_paused() {
        let (player, _dead, _fresh) = slow_load();
        player.play();
        player.pause();

        assert!(
            wait_for_state(&player, PlaybackState::Paused),
            "the last intent is Pause; state is {:?}",
            player.state()
        );
        assert_eq!(player.position_ms(), 0);

        player.stop();
    }

    /// `load(); pause(); play()` ends Playing: the last intent wins.
    #[test]
    fn pause_then_play_during_loading_ends_playing() {
        let (player, _dead, _fresh) = slow_load();
        player.pause();
        player.play();

        assert!(
            wait_for_state(&player, PlaybackState::Playing),
            "the last intent is Play; state is {:?}",
            player.state()
        );

        player.stop();
    }

    /// `load(); play(); stop()` ends Idle, and the remembered Play cannot
    /// resurrect the cancelled load.
    #[test]
    fn stop_during_loading_cancels_the_intent() {
        let (player, _dead, _fresh) = slow_load();
        player.play();
        player.stop();

        assert!(wait_for_state(&player, PlaybackState::Idle));

        // The cancelled loader's delayed refresh answers after this point; it
        // must be dropped by generation and must not start playback.
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(player.state(), PlaybackState::Idle);
    }

    /// A newer `Load` clears the remembered Play and Seek of the previous one.
    #[test]
    fn a_new_load_clears_the_intent_of_the_previous_one() {
        let (player, _dead, fresh) = slow_load();
        player.play();
        player.seek(1_500);

        player.load("yt:two", fresh.url.clone());

        assert!(
            wait_for_state(&player, PlaybackState::Paused),
            "the new load must open paused; state is {:?}",
            player.state()
        );
        assert_eq!(
            player.position_ms(),
            0,
            "the previous seek must not survive the new load"
        );

        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(player.state(), PlaybackState::Paused);
        assert_eq!(player.position_ms(), 0);

        player.stop();
    }

    /// Issue #11 DECISION, SetVolume row: gain set during Loading is in effect
    /// when the stream starts.
    #[test]
    fn volume_set_during_loading_is_applied_when_the_stream_starts() {
        let (player, _dead, _fresh) = slow_load();
        player.set_volume(0.25);

        assert!(wait_for_state(&player, PlaybackState::Paused));
        assert!(
            (player.applied_volume() - 0.25).abs() < 1e-6,
            "the stream started at {} instead of 0.25",
            player.applied_volume()
        );

        player.stop();
    }
}
