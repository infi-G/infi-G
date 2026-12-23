//! Stream spooling and decoding.
//!
//! Spec: `1 Streaming Playback` → "Resolved URL → audio engine".
//!
//! A resolved `googlevideo` URL is a ranged HTTP resource. Two facts about the
//! real thing shape this module (`docs/ERRORS.md` E-009):
//!
//! 1. The CDN ends a response body early, after roughly a second of audio. A
//!    range request therefore has to be reopened instead of reading the close
//!    as end of stream.
//! 2. The MP4 demuxer seeks constantly and needs the whole index before it
//!    can name a track. Serving those seeks from the network costs a round
//!    trip each and made opening a track take tens of seconds.
//!
//! So the track is spooled to a temp file by sequential ranged requests and
//! decoded from disk: opening is one pass over the network, and every seek
//! after that is local. Progressive play-while-downloading is a follow-up.
//!
//! Symphonia demuxes what YouTube Music serves (MP4 and WebM) plus the common
//! local files. AAC is decoded by symphonia itself; Opus has no symphonia
//! codec, so its packets go to the in-house wrapper in [`super::opus`]
//! (DECISION #4). No FFmpeg and no libclang are involved.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use reqwest::blocking::{Client, Response};
use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, RANGE, USER_AGENT};
use reqwest::StatusCode;

use crate::playback::opus::{
    OpusAudio, OpusHead, MAX_TIMESTAMP_TRIM_FRAMES, OPUS_PREROLL_MS, OPUS_SAMPLE_RATE,
};
use crate::playback::loader::Cancel;
use crate::playback::refresh::StreamRefresher;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_OPUS};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

use crate::error::{AppError, ErrorSource};
use crate::playback::cache::AudioCache;
use crate::streaming::{stream_user_agent, with_range_query};

/// Refuse to spool more than this. A three-hour set is ~170 MB; anything past
/// half a gigabyte is a mis-resolved URL, not a track.
const MAX_SPOOL_BYTES: u64 = 512 << 20;

/// How many times one `Load` may replace a refused URL (DECISION #6).
///
/// Two is enough for a URL that died between resolve and the first request, and
/// for one that dies again during the download. More would hammer the resolvers
/// during an outage.
const MAX_REFRESHES: u32 = 2;

/// A spooled download that deletes itself when playback lets go of it.
#[derive(Debug)]
pub struct Spool {
    path: PathBuf,
    /// False for user-owned local files: playback must never delete them.
    owned: bool,
}

impl Spool {
    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Spool {
    fn drop(&mut self) {
        if !self.owned {
            return;
        }
        if let Err(error) = fs::remove_file(&self.path) {
            if error.kind() != io::ErrorKind::NotFound {
                tracing::warn!(
                    target: "playback",
                    "could not delete spooled stream {}: {error}",
                    self.path.display()
                );
            }
        }
    }
}

/// Bytes the decoder must see before the loader hands the stream over.
///
/// About one second of AAC plus the MP4 index, so the first fill has audio to
/// decode immediately. On the measured 3.4 MB / ~6 s link this is reached in
/// well under a second (M1.5: first audio within 2 s of `Load`).
pub const FIRST_AUDIO_BYTES: u64 = 128 * 1024;

/// How long a blocked read waits before it re-checks cancellation.
const READ_SLICE: Duration = Duration::from_millis(50);

/// Most bytes one ranged response contributes before the connection is
/// reopened. The CDN may ignore the range end and send the whole track in one
/// response, which would defeat progressive playback; capping the copy forces
/// the handover to happen after the first fragment.
const STEP_BYTES: u64 = 256 * 1024;

/// Download progress shared by the loader that writes a spool and the decoder
/// that reads it (M1.5 progressive spooling).
///
/// The loader publishes how many bytes are on disk, whether the download is
/// complete, and a terminal error. A reader that runs past `written` waits on
/// the condition variable instead of treating the edge as end of stream.
pub struct Progress {
    state: Mutex<ProgressState>,
    changed: Condvar,
    cancel: Cancel,
    /// Set by `Player` before a command that must interrupt a blocked read.
    wake: Arc<AtomicBool>,
    /// True while the format probe runs, so the source reports itself
    /// unseekable and the probe stops at the first media fragment.
    probing: AtomicBool,
}

struct ProgressState {
    written: u64,
    total: Option<u64>,
    complete: bool,
    failed: Option<AppError>,
}

impl Progress {
    pub fn new(cancel: Cancel, wake: Arc<AtomicBool>) -> Self {
        Self {
            state: Mutex::new(ProgressState {
                written: 0,
                total: None,
                complete: false,
                failed: None,
            }),
            changed: Condvar::new(),
            cancel,
            wake,
            probing: AtomicBool::new(false),
        }
    }

    pub fn publish(&self, written: u64, total: Option<u64>) {
        let mut state = self.lock();
        state.written = state.written.max(written);
        if total.is_some() {
            state.total = total;
        }
        drop(state);
        self.changed.notify_all();
    }

    pub fn finish(&self) {
        let mut state = self.lock();
        state.complete = true;
        drop(state);
        self.changed.notify_all();
    }

    pub fn fail(&self, error: AppError) {
        let mut state = self.lock();
        state.failed = Some(error);
        drop(state);
        self.changed.notify_all();
    }

    pub fn written(&self) -> u64 {
        self.lock().written
    }

    fn total(&self) -> Option<u64> {
        self.lock().total
    }

    fn snapshot(&self) -> (u64, bool, Option<AppError>) {
        let state = self.lock();
        (state.written, state.complete, state.failed.clone())
    }

    fn aborted(&self) -> bool {
        self.cancel.is_cancelled() || self.wake.load(Ordering::SeqCst)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ProgressState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The spool file as a `MediaSource` while the loader is still appending.
///
/// Reads stop at the written edge and wait for more data; a buffer that runs
/// ahead of the download is never mistaken for end of stream. Seeking beyond
/// the edge waits for the download to reach the target. Both waits are
/// interruptible by `Stop`/`Load` (through [`Progress::aborted`]).
struct GrowingFile {
    file: File,
    pos: u64,
    progress: Arc<Progress>,
}

impl GrowingFile {
    fn wait_for(&self, target: u64) -> io::Result<()> {
        loop {
            let (written, complete, failed) = self.progress.snapshot();

            if target <= written || complete {
                return Ok(());
            }

            if let Some(error) = failed {
                return Err(io::Error::other(error.to_string()));
            }

            if self.progress.aborted() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "the read was interrupted",
                ));
            }

            let state = self.progress.lock();
            let _ = self
                .progress
                .changed
                .wait_timeout(state, READ_SLICE)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

impl Read for GrowingFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }

        loop {
            let (written, complete, failed) = self.progress.snapshot();

            if self.pos < written {
                let len = buf.len().min((written - self.pos) as usize);
                let read = self.file.read(&mut buf[..len])?;

                if read == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "the spool ended before the announced length",
                    ));
                }

                self.pos += read as u64;
                return Ok(read);
            }

            if let Some(error) = failed {
                return Err(io::Error::other(error.to_string()));
            }

            if complete {
                return Ok(0);
            }

            if self.progress.aborted() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "the read was interrupted",
                ));
            }

            let state = self.progress.lock();
            let _ = self
                .progress
                .changed
                .wait_timeout(state, READ_SLICE)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

impl Seek for GrowingFile {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target = match from {
            SeekFrom::Start(target) => target,
            SeekFrom::Current(delta) => self.pos.saturating_add_signed(delta),
            SeekFrom::End(delta) => {
                let total = loop {
                    if let Some(total) = self.progress.total() {
                        break total;
                    }
                    let (_, complete, _) = self.progress.snapshot();
                    if complete {
                        break self.progress.written();
                    }
                    if self.progress.aborted() {
                        return Err(io::Error::new(
                            io::ErrorKind::Interrupted,
                            "the seek was interrupted",
                        ));
                    }
                    let state = self.progress.lock();
                    let _ = self
                        .progress
                        .changed
                        .wait_timeout(state, READ_SLICE)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                };
                total.saturating_add_signed(delta)
            }
        };

        self.wait_for(target)?;
        self.file.seek(SeekFrom::Start(target))?;
        self.pos = target;
        Ok(target)
    }
}

impl symphonia::core::io::MediaSource for GrowingFile {
    fn is_seekable(&self) -> bool {
        // During the probe the stream must look unseekable: symphonia's MP4
        // reader then stops at the first fragment instead of walking every
        // atom to the end of a file that is still arriving.
        !self.progress.probing.load(Ordering::SeqCst)
    }

    fn byte_len(&self) -> Option<u64> {
        self.progress.total()
    }
}

/// Download `url` into a temp file, one ranged request at a time.
///
/// A 403 or 410 means the URL died: the refresher supplies a new one and the
/// download continues at the next unwritten byte. If the fresh stream reports a
/// different total length the bytes cannot be spliced, so the spool restarts
/// from zero. Every other status is unchanged from before (DECISION #6).
///
/// Returns the spool and the number of bytes written.
/// What one download step produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadStep {
    /// The response ended before the announced length; ask again from the
    /// next unwritten byte.
    More,
    /// `total` bytes are on disk (or the server stopped sending).
    Done,
}

/// A spool being written, one ranged request at a time.
///
/// The loader drives it and can hand a [`DecodedStream`] over after the first
/// fragment (M1.5 progressive spooling) while this keeps downloading; the
/// stream reads the same file through a shared [`Progress`].
pub struct SpoolDownload {
    client: Client,
    current: String,
    track_id: String,
    spool: Arc<Spool>,
    file: File,
    written: u64,
    total: Option<u64>,
    refreshes: u32,
    progress: Option<Arc<Progress>>,
}

impl SpoolDownload {
    pub fn start(
        url: &str,
        track_id: &str,
        progress: Option<Arc<Progress>>,
    ) -> Result<Self, AppError> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|error| {
                AppError::permanent(ErrorSource::Playback, error.to_string(), None)
            })?;

        let spool = Arc::new(Spool { path: temp_path(), owned: true });

        let file = File::create(spool.path()).map_err(|error| {
            AppError::permanent(
                ErrorSource::Playback,
                format!("cannot create the stream spool: {error}"),
                None,
            )
        })?;

        Ok(Self {
            client,
            current: url.to_owned(),
            track_id: track_id.to_owned(),
            spool,
            file,
            written: 0,
            total: None,
            refreshes: 0,
            progress,
        })
    }

    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn spool(&self) -> Arc<Spool> {
        Arc::clone(&self.spool)
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    fn publish(&self) {
        if let Some(progress) = &self.progress {
            progress.publish(self.written, self.total);
        }
    }

    /// Send one stream GET with the Riff headers: the User-Agent for the
    /// URL's `c` client, `Accept: */*`, and `Accept-Language`. The caller
    /// supplies either a bounded `Range` header or `None` for the query-range
    /// fallback.
    fn audio_get(&self, url: &str, range: Option<&str>) -> Result<Response, reqwest::Error> {
        let mut request = self
            .client
            .get(url)
            .header(USER_AGENT, stream_user_agent(url))
            .header(ACCEPT, "*/*")
            .header(ACCEPT_LANGUAGE, "en-US,en;q=0.9");
        if let Some(range) = range {
            request = request.header(RANGE, range);
        }
        request.send()
    }

    /// Inclusive end of the next bounded spool chunk. googlevideo refuses
    /// some long/unbounded ranges, so every step asks for at most
    /// `STEP_BYTES` and clamps to the known total once it is known.
    fn chunk_end(&self) -> u64 {
        let mut end = self.written.saturating_add(STEP_BYTES - 1);
        if let Some(total) = self.total {
            if total > 0 {
                end = end.min(total - 1);
            }
        }
        end.max(self.written)
    }

    /// Fetch one response and append it. A 403/410 refreshes first; a changed
    /// total before the handover restarts the spool. Once playback is reading
    /// the file a restart would desynchronise it, so the change is an error.
    pub fn step(
        &mut self,
        refresher: &dyn StreamRefresher,
        cancel: Option<&Cancel>,
        allow_restart: bool,
    ) -> Result<DownloadStep, AppError> {
        let cancelled = |cancel: Option<&Cancel>| cancel.is_some_and(Cancel::is_cancelled);

        loop {
            if cancelled(cancel) {
                return Err(Cancel::cancellation(&self.track_id));
            }

            let range_value = format!("{}-{}", self.written, self.chunk_end());
            let range_header = format!("bytes={range_value}");
            let mut response = self
                .audio_get(&self.current, Some(&range_header))
                .map_err(stream_error)?;
            let mut status = response.status();

            // Riff's chunked googlevideo fallback: a 403 on the Range header
            // is retried once with googlevideo's `range=pos-end` query form
            // and no Range header before treating the URL as refused.
            if status == StatusCode::FORBIDDEN {
                if let Some(fallback_url) = with_range_query(&self.current, &range_value) {
                    tracing::warn!(
                        target: "playback",
                        "stream refused (403) for {} at byte {}; retrying with query range",
                        self.track_id,
                        self.written
                    );
                    match self.audio_get(&fallback_url, None) {
                        Ok(fallback) if fallback.status().is_success() => {
                            response = fallback;
                            status = response.status();
                        }
                        Ok(fallback) => {
                            tracing::warn!(
                                target: "playback",
                                "query-range fallback for {} answered {}",
                                self.track_id,
                                fallback.status()
                            );
                        }
                        Err(error) => {
                            tracing::warn!(
                                target: "playback",
                                "query-range fallback for {} failed: {}",
                                self.track_id,
                                error
                            );
                        }
                    }
                }
            }

            if !status.is_success() {
                if status == StatusCode::FORBIDDEN || status == StatusCode::GONE {
                    if self.refreshes >= MAX_REFRESHES {
                        return Err(AppError::transient(
                            ErrorSource::Playback,
                            format!(
                                "stream refused after {MAX_REFRESHES} refreshes for {}",
                                self.track_id
                            ),
                        ));
                    }

                    self.refreshes += 1;
                    tracing::warn!(
                        target: "playback",
                        "stream refused ({}) for {} at byte {}; refresh {}/{MAX_REFRESHES}",
                        status.as_u16(),
                        self.track_id,
                        self.written,
                        self.refreshes
                    );

                    // A failure here is passed up unchanged: the engine does not
                    // reclassify, wrap or retry what the resolver said.
                    self.current = refresher.refresh(&self.track_id)?;

                    tracing::info!(
                        target: "playback",
                        "refreshed {} after {} bytes",
                        self.track_id,
                        self.written
                    );
                    continue;
                }

                return Err(AppError::transient(
                    ErrorSource::Playback,
                    format!("the audio stream answered {status}"),
                ));
            }

            let fresh_total = total_len(&response, self.written);

            if lengths_disagree(self.total, fresh_total) {
                if !allow_restart {
                    return Err(AppError::transient(
                        ErrorSource::Playback,
                        format!(
                            "the refreshed stream for {} changed length after playback started",
                            self.track_id
                        ),
                    ));
                }

                // Different bytes behind the URL: appending would splice two
                // encodings together, so start over. This uses no extra refresh.
                tracing::info!(
                    target: "playback",
                    "refreshed stream for {} reports a different length ({:?} -> {:?}); restarting at byte 0",
                    self.track_id,
                    self.total,
                    fresh_total
                );
                truncate(&mut self.file)?;
                self.written = 0;
                self.total = fresh_total;
                self.publish();
                continue;
            }

            if self.total.is_none() {
                self.total = fresh_total;
            }

            let copied = io::copy(&mut response.take(STEP_BYTES), &mut self.file)
                .map_err(stream_io_error)?;
            self.written += copied;
            self.publish();

            // `io::copy` can run for seconds on a slow link, so the flag is read
            // again between chunks rather than only between requests (DECISION #8).
            if cancelled(cancel) {
                return Err(Cancel::cancellation(&self.track_id));
            }

            if copied == 0 {
                return Ok(DownloadStep::Done);
            }

            if let Some(total) = self.total {
                if self.written >= total {
                    return Ok(DownloadStep::Done);
                }
            }

            if self.written > MAX_SPOOL_BYTES {
                return Err(AppError::permanent(
                    ErrorSource::Playback,
                    format!("the stream is larger than {MAX_SPOOL_BYTES} bytes"),
                    None,
                ));
            }

            return Ok(DownloadStep::More);
        }
    }

    /// Flush the spool and copy the completed download into the persistent
    /// audio cache. A cache write never fails playback.
    pub fn store_in_cache(&mut self, cache: &AudioCache) -> io::Result<()> {
        if self.written == 0 {
            return Ok(());
        }
        self.file.sync_data()?;
        cache
            .store_copy(&self.track_id, self.spool.path())
            .map(|_| ())
    }

    /// Flush and return the spool. Fails if the download produced no audio.
    pub fn finish(self) -> Result<(Arc<Spool>, u64), AppError> {
        if self.written == 0 {
            return Err(AppError::permanent(
                ErrorSource::Playback,
                "the stream returned no audio",
                None,
            ));
        }

        self.file.sync_all().map_err(|error| {
            AppError::permanent(
                ErrorSource::Playback,
                format!("cannot flush the stream spool: {error}"),
                None,
            )
        })?;

        Ok((self.spool, self.written))
    }
}

/// Download the whole stream before opening it (the non-progressive path used
/// by tests and by containers the partial probe cannot open).
fn spool(
    url: &str,
    track_id: &str,
    refresher: &dyn StreamRefresher,
    cancel: Option<&Cancel>,
) -> Result<(Arc<Spool>, u64), AppError> {
    let mut download = SpoolDownload::start(url, track_id, None)?;

    loop {
        if download.step(refresher, cancel, true)? == DownloadStep::Done {
            break;
        }
    }

    download.finish()
}

/// A known length that the fresh stream does not repeat, or repeats with a
/// different value, means the bytes are not spliceable.
fn lengths_disagree(known: Option<u64>, fresh: Option<u64>) -> bool {
    match (known, fresh) {
        (Some(old), Some(new)) => old != new,
        (Some(_), None) => true,
        (None, _) => false,
    }
}

/// Empty the spool and rewind, ready to write from byte 0.
fn truncate(file: &mut File) -> Result<(), AppError> {
    file.set_len(0).map_err(spool_write_error)?;
    file.seek(SeekFrom::Start(0)).map_err(spool_write_error)?;
    Ok(())
}

fn spool_write_error(error: io::Error) -> AppError {
    AppError::permanent(
        ErrorSource::Playback,
        format!("cannot write the stream spool: {error}"),
        None,
    )
}

/// `Content-Range: bytes 0-1023/4096` gives the resource length outright;
/// otherwise the body length plus the offset is all the server told us.
fn total_len(response: &Response, start: u64) -> Option<u64> {
    if let Some(total) = response
        .headers()
        .get("content-range")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.rsplit('/').next())
        .and_then(|total| total.parse::<u64>().ok())
    {
        return Some(total);
    }

    response.content_length().map(|length| length + start)
}

/// Prefix every spool file carries, so a leftover can be recognised.
const SPOOL_PREFIX: &str = "infi-g-stream-";
/// Suffix of a spool file; matches the extension the container needs.
const SPOOL_SUFFIX: &str = ".m4a";

/// How old a leftover spool must be before it is swept. The M1.5 exit
/// criterion names 24 h: far longer than any live spool, short enough that a
/// crash does not leave the file behind indefinitely.
const ORPHAN_SPOOL_AGE: Duration = Duration::from_secs(24 * 60 * 60);

fn temp_path() -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let tick = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);

    std::env::temp_dir().join(format!(
        "{SPOOL_PREFIX}{}-{nanos}-{tick}{SPOOL_SUFFIX}",
        std::process::id()
    ))
}

/// Delete spools left behind by a run that crashed before [`Spool::drop`].
///
/// Repays debt 3 (`STATE.md`): cleanup runs only on drop, so a crash leaves the
/// temp file behind. Only files with this process's naming scheme **and** older
/// than [`ORPHAN_SPOOL_AGE`] are removed, so a second live instance is never
/// touched. A failed delete is logged and ignored: on Windows a file another
/// process still holds open cannot be removed, and that is expected.
///
/// Returns how many files were removed, for the caller's log and the tests.
pub fn sweep_orphan_spools() -> usize {
    sweep_spools_in(&std::env::temp_dir(), ORPHAN_SPOOL_AGE)
}

/// Sweep `dir` for spool files at least `min_age` old, returning the count.
///
/// Split out so the tests can use a throwaway directory and an arbitrary
/// threshold instead of touching the real temp dir.
fn sweep_spools_in(dir: &Path, min_age: Duration) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };

    let now = SystemTime::now();
    let mut removed = 0;

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };

        if !name.starts_with(SPOOL_PREFIX) || !name.ends_with(SPOOL_SUFFIX) {
            continue;
        }

        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        let old_enough = now
            .duration_since(modified)
            .map(|age| age >= min_age)
            .unwrap_or(false);
        if !old_enough {
            continue;
        }

        match fs::remove_file(&path) {
            Ok(()) => {
                removed += 1;
                tracing::info!(
                    target: "playback",
                    "swept an orphaned stream spool: {}",
                    path.display()
                );
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(
                target: "playback",
                "could not delete an orphaned stream spool {}: {error}",
                path.display()
            ),
        }
    }

    removed
}

/// Which codec path a stream takes. Symphonia covers everything it has a
/// codec for; Opus in WebM is demuxed by symphonia and decoded by [`OpusAudio`]
/// (DECISION #4).
enum AudioDecoder {
    Symphonia(Box<dyn Decoder>),
    Opus(Box<OpusAudio>),
}

/// One decoded stream: spool file, demuxer, decoder and their track.
pub struct DecodedStream {
    reader: Box<dyn FormatReader>,
    decoder: AudioDecoder,
    track_id: u32,
    /// Sample rate of the decoded audio, as announced by the container.
    pub sample_rate: u32,
    /// Channels per decoded frame before folding to stereo.
    pub channels: u16,
    /// Track length in milliseconds; `0` when the container does not say.
    pub duration_ms: u64,
    /// Bytes spooled for this track.
    pub spooled_bytes: u64,
    /// Opus only: the seek target in 48 kHz frames and the track's time base,
    /// so the first packet after a seek can be trimmed to the sample.
    opus_seek: Option<(u64, TimeBase)>,
    /// Opus only: the track's time base, for reading packet timestamps.
    opus_time_base: Option<TimeBase>,
    /// Opus only: the encoder preroll, in frames. Matroska timestamps include
    /// the codec delay, so a seek trim has to subtract it.
    opus_preskip_frames: u64,
    /// Opus only: the timestamp of the stream's first block. Matroska block
    /// timestamps are offset from content by this much (the file starts at
    /// 1 ms, not 0), so every later timestamp is made relative to it.
    opus_origin_ts: Option<u64>,
    /// Opus only: frames already emitted, and the track's announced length in
    /// frames. WebM pads the last packet, so anything past the length is
    /// dropped instead of being played as a few milliseconds of garbage.
    opus_position_frames: u64,
    opus_total_frames: Option<u64>,
    eof: bool,
    /// Dropped last: removes the temp file once the loader also lets go.
    _spool: Arc<Spool>,
}

impl DecodedStream {
    /// Spool the resolved URL and open it. Fails when the URL is dead, when
    /// the container is unknown, or when no decoder exists for the codec.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn open(
        url: &str,
        track_id: &str,
        refresher: &dyn StreamRefresher,
    ) -> Result<Self, AppError> {
        Self::open_cancellable(url, track_id, refresher, None)
    }

    /// [`Self::open`], with a flag that abandons the download between range
    /// requests. The spool file is deleted when the cancelled stream is dropped
    /// (DECISION #8: Stop must not wait for a download).
    pub fn open_cancellable(
        url: &str,
        track_id: &str,
        refresher: &dyn StreamRefresher,
        cancel: Option<&Cancel>,
    ) -> Result<Self, AppError> {
        let (spool, spooled_bytes) = spool(url, track_id, refresher, cancel)?;

        Self::open_spooled(spool, spooled_bytes)
    }

    /// Open a user-owned local audio file (download or My files entry)
    /// directly from disk. Playback must not delete the file.
    pub fn open_local(path: &Path) -> Result<Self, AppError> {
        let file = File::open(path).map_err(|error| {
            AppError::permanent(
                ErrorSource::Playback,
                format!("cannot open local file {}: {error}", path.display()),
                None,
            )
        })?;
        let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let spool = Arc::new(Spool { path: path.to_path_buf(), owned: false });
        Self::from_source(stream, spool, len)
    }

    /// Open a spool that is complete on disk.
    pub fn open_spooled(spool: Arc<Spool>, spooled_bytes: u64) -> Result<Self, AppError> {
        let file = File::open(spool.path()).map_err(|error| {
            AppError::permanent(
                ErrorSource::Playback,
                format!("cannot reopen the stream spool: {error}"),
                None,
            )
        })?;

        let stream = MediaSourceStream::new(Box::new(file), Default::default());

        Self::from_source(stream, spool, spooled_bytes)
    }

    /// Open a spool the loader is still writing (M1.5 progressive spooling).
    ///
    /// The probe sees an unseekable source, so the MP4 reader stops at the
    /// first fragment instead of walking atoms that are not on disk yet. Once
    /// the probe returns, reads block at the written edge instead of ending
    /// the stream, and the source becomes seekable. `Stop` interrupts both
    /// through the shared [`Progress`].
    pub fn open_partial(
        spool: Arc<Spool>,
        progress: Arc<Progress>,
    ) -> Result<Self, AppError> {
        let file = File::open(spool.path()).map_err(|error| {
            AppError::permanent(
                ErrorSource::Playback,
                format!("cannot reopen the stream spool: {error}"),
                None,
            )
        })?;

        let spooled_bytes = progress.written();
        progress.probing.store(true, Ordering::SeqCst);

        let source = GrowingFile {
            file,
            pos: 0,
            progress: Arc::clone(&progress),
        };
        let stream = MediaSourceStream::new(Box::new(source), Default::default());

        let result = Self::from_source(stream, spool, spooled_bytes);
        progress.probing.store(false, Ordering::SeqCst);
        result
    }

    fn from_source(
        stream: MediaSourceStream,
        spool: Arc<Spool>,
        spooled_bytes: u64,
    ) -> Result<Self, AppError> {
        // No extension hint: the spool is named `.m4a` whatever the container
        // is, so the probe must identify the format from its magic bytes.
        let hint = Hint::new();

        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|error| {
                AppError::permanent(
                    ErrorSource::Playback,
                    format!("cannot open the stream: {error}"),
                    None,
                )
            })?;

        let reader = probed.format;

        let (track_id, codec_params) = {
            let track = reader.default_track().ok_or_else(|| {
                AppError::permanent(ErrorSource::Playback, "the stream has no audio track", None)
            })?;
            (track.id, track.codec_params.clone())
        };

        let mut sample_rate = codec_params.sample_rate.ok_or_else(|| {
            AppError::permanent(
                ErrorSource::Playback,
                "the audio track does not announce a sample rate",
                None,
            )
        })?;

        let mut channels = codec_params
            .channels
            .map(|channels| channels.count() as u16)
            .unwrap_or(2)
            .max(1);

        // Opus in WebM: symphonia demuxes it and hands `OpusHead` over as codec
        // extra data, but it has no Opus codec. Opus always decodes at 48 kHz
        // (RFC 7845 §5.1), and the header's channel count is the one the
        // bitstream carries.
        let opus_time_base = if codec_params.codec == CODEC_TYPE_OPUS {
            codec_params.time_base
        } else {
            None
        };

        let mut opus_preskip = 0;

        let decoder = if codec_params.codec == CODEC_TYPE_OPUS {
            let head = OpusHead::parse(codec_params.extra_data.as_deref()).unwrap_or_default();
            sample_rate = OPUS_SAMPLE_RATE;
            channels = head.channels;
            opus_preskip = head.pre_skip;

            AudioDecoder::Opus(Box::new(OpusAudio::new(head)?))
        } else {
            let decoder = symphonia::default::get_codecs()
                .make(&codec_params, &DecoderOptions::default())
                .map_err(|error| {
                    AppError::permanent(
                        ErrorSource::Playback,
                        format!("no decoder for this audio format: {error}"),
                        None,
                    )
                })?;

            AudioDecoder::Symphonia(decoder)
        };

        // `FormatReader` has no duration accessor. The track's frame count
        // and time base give it, and every container YouTube Music serves
        // sets both. A missing duration is not fatal: the UI then shows a
        // live position without a track length.
        let duration_ms = codec_params
            .time_base
            .zip(codec_params.n_frames)
            .map(|(time_base, frames)| {
                let time = time_base.calc_time(frames);
                time.seconds
                    .saturating_mul(1000)
                    .saturating_add((time.frac * 1000.0) as u64)
            })
            .unwrap_or(0);

        Ok(Self {
            reader,
            decoder,
            track_id,
            sample_rate,
            channels,
            duration_ms,
            spooled_bytes,
            opus_seek: None,
            opus_time_base,
            opus_preskip_frames: opus_preskip,
            opus_origin_ts: None,
            // The preroll is part of the stream's timeline, so the length check
            // counts it even though it is never played.
            opus_position_frames: opus_preskip,
            opus_total_frames: (duration_ms > 0).then(|| duration_ms.saturating_mul(48)),
            eof: false,
            _spool: spool,
        })
    }

    /// True once the stream ended and no more packets will come.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn is_eof(&self) -> bool {
        self.eof
    }

    /// Decode the next packet into interleaved `f32` at the source rate and
    /// channel count.
    ///
    /// Recoverable decode errors skip the packet: one corrupt frame is not a
    /// reason to stop the track. [`Decoded::Wait`] means the download has not
    /// reached this point yet; the caller retries, it is not end of stream.
    pub fn next_packet(&mut self) -> Result<Decoded, AppError> {
        if self.eof {
            return Ok(Decoded::End);
        }

        loop {
            let packet = match self.reader.next_packet() {
                Ok(packet) => packet,
                Err(SymphoniaError::IoError(error))
                    if error.kind() == io::ErrorKind::UnexpectedEof =>
                {
                    self.eof = true;
                    return Ok(Decoded::End);
                }
                Err(SymphoniaError::IoError(error))
                    if error.kind() == io::ErrorKind::Interrupted =>
                {
                    // A command interrupted a read that was waiting for the
                    // download. Nothing is lost: retry on the next tick.
                    return Ok(Decoded::Wait);
                }
                Err(SymphoniaError::IoError(error))
                    if error.kind() == io::ErrorKind::Other =>
                {
                    // The loader failed after the handover and published the
                    // classified error through `Progress`.
                    self.eof = true;
                    return Err(AppError::transient(
                        ErrorSource::Playback,
                        error.to_string(),
                    ));
                }
                Err(SymphoniaError::ResetRequired) => continue,
                Err(error) => {
                    self.eof = true;
                    return Err(decode_error(error));
                }
            };

            if packet.track_id() != self.track_id {
                continue;
            }

            match &mut self.decoder {
                AudioDecoder::Opus(opus) => {
                    // The first block's timestamp is the stream's zero, and it
                    // is not 0 in a Matroska file: everything is offset by it.
                    let origin = *self.opus_origin_ts.get_or_insert(packet.ts);

                    // Land on the seek target exactly: the container starts the
                    // packet at or before it, and the timestamp says by how
                    // much.
                    if let Some((target, time_base)) = self.opus_seek.take() {
                        // Block timestamps include the codec delay, so the
                        // packet's first audible sample is one pre-skip after
                        // its timestamp.
                        let start = frames_at(packet.ts.saturating_sub(origin), time_base)
                            .saturating_sub(self.opus_preskip_frames);
                        let skip = target.saturating_sub(start);

                        if start <= target && skip <= MAX_TIMESTAMP_TRIM_FRAMES {
                            opus.discard(skip);
                        }
                    }

                    let mut samples = opus.decode(&packet.data)?;

                    // The whole packet can be preroll still owed.
                    if samples.is_empty() {
                        continue;
                    }

                    // Drop the container's end padding, so the stream ends at
                    // the announced length rather than at the last packet.
                    if let Some(total) = self.opus_total_frames {
                        let remaining = total.saturating_sub(self.opus_position_frames);
                        let allowed = remaining as usize * opus.channels() as usize;

                        if samples.len() > allowed {
                            samples.truncate(allowed);
                        }
                    }

                    self.opus_position_frames = self
                        .opus_position_frames
                        .saturating_add((samples.len() / opus.channels() as usize) as u64);

                    if samples.is_empty() {
                        continue;
                    }

                    return Ok(Decoded::Samples(samples));
                }
                AudioDecoder::Symphonia(decoder) => {
                    let decoded = match decoder.decode(&packet) {
                        Ok(decoded) => decoded,
                        Err(SymphoniaError::DecodeError(_)) => continue,
                        Err(error) => {
                            self.eof = true;
                            return Err(decode_error(error));
                        }
                    };

                    let spec = *decoded.spec();
                    let frames = decoded.frames();
                    let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
                    buffer.copy_interleaved_ref(decoded);

                    let samples = buffer.samples();
                    let needed = frames * spec.channels.count();

                    return Ok(Decoded::Samples(samples[..needed].to_vec()));
                }
            }
        }
    }

    /// Seek to `position_ms`. Flushes the decoder, so the next packet starts
    /// at the requested position.
    pub fn seek(&mut self, position_ms: u64) -> Result<Seeked, AppError> {
        // Opus wants decoder preroll before the first audible sample, so the
        // demuxer is asked for a point slightly early and the extra samples are
        // trimmed by timestamp. Every other codec seeks straight to the target.
        let seek_ms = match &self.decoder {
            AudioDecoder::Opus(_) => position_ms.saturating_sub(OPUS_PREROLL_MS),
            AudioDecoder::Symphonia(_) => position_ms,
        };

        let time = Time {
            seconds: seek_ms / 1000,
            frac: (seek_ms % 1000) as f64 / 1000.0,
        };

        match self.reader.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time,
                track_id: Some(self.track_id),
            },
        ) {
            Ok(_) => {}
            Err(SymphoniaError::IoError(error))
                if error.kind() == io::ErrorKind::Interrupted =>
            {
                // The seek target is past the downloaded edge and a command
                // woke the wait. Playback continues; the caller can seek again.
                return Ok(Seeked::Deferred);
            }
            Err(error) => return Err(decode_error(error)),
        }

        // Opus needs preroll before the target and an exact trim after it;
        // symphonia's decoder only has to forget its state.
        self.opus_seek = None;

        match &mut self.decoder {
            AudioDecoder::Symphonia(decoder) => decoder.reset(),
            AudioDecoder::Opus(opus) => {
                opus.reset_after_seek();
                self.opus_seek = self
                    .opus_time_base
                    .map(|time_base| (position_ms.saturating_mul(48), time_base));
                self.opus_position_frames = position_ms.saturating_mul(48);
            }
        }

        self.eof = false;

        Ok(Seeked::Moved)
    }
}

/// What [`DecodedStream::next_packet`] produced.
pub enum Decoded {
    /// One decoded packet, interleaved at the source rate.
    Samples(Vec<f32>),
    /// The stream ended.
    End,
    /// The download has not reached this point yet; retry next tick.
    Wait,
}

/// What [`DecodedStream::seek`] did.
pub enum Seeked {
    /// The decoder is positioned at the target.
    Moved,
    /// The target is past the downloaded edge and the wait was interrupted;
    /// the position is unchanged.
    Deferred,
}

fn stream_error(error: reqwest::Error) -> AppError {
    AppError::transient(
        ErrorSource::Playback,
        format!("the audio stream dropped: {error}"),
    )
}

fn stream_io_error(error: io::Error) -> AppError {
    AppError::transient(
        ErrorSource::Playback,
        format!("the audio stream dropped: {error}"),
    )
}

/// Convert a packet timestamp, in the track's time base, to 48 kHz frames.
fn frames_at(ts: u64, time_base: TimeBase) -> u64 {
    let seconds = ts as f64 * f64::from(time_base.numer) / f64::from(time_base.denom);
    (seconds * f64::from(OPUS_SAMPLE_RATE)) as u64
}

/// Failures while decoding a complete spool are not network problems: the
/// bytes are local, so the file is broken.
fn decode_error(error: SymphoniaError) -> AppError {
    AppError::permanent(
        ErrorSource::Playback,
        format!("cannot decode the spooled stream: {error}"),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::http::{serve, Step};
    use crate::test_support::wav_bytes;
    use std::sync::atomic::AtomicU32;
    use std::sync::Arc;

    struct ScriptedRefresher {
        url: String,
        failure: Option<AppError>,
        calls: AtomicU32,
    }

    impl ScriptedRefresher {
        fn new(url: &str) -> Arc<Self> {
            Arc::new(Self {
                url: url.to_owned(),
                failure: None,
                calls: AtomicU32::new(0),
            })
        }

        fn failing(url: &str, failure: AppError) -> Arc<Self> {
            Arc::new(Self {
                url: url.to_owned(),
                failure: Some(failure),
                calls: AtomicU32::new(0),
            })
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl StreamRefresher for ScriptedRefresher {
        fn refresh(&self, _track_id: &str) -> Result<String, AppError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match &self.failure {
                Some(error) => Err(error.clone()),
                None => Ok(self.url.clone()),
            }
        }
    }

    fn body(len: usize) -> Vec<u8> {
        (0..len).map(|index| (index % 251) as u8).collect()
    }

    fn read_spool(spool: &Spool) -> Vec<u8> {
        fs::read(spool.path()).expect("read spool")
    }

    #[test]
    fn a_403_on_the_first_request_refreshes_and_completes() {
        let audio = body(4_096);
        let dead = serve(audio.clone(), vec![Step::Refuse(403)]);
        let fresh = serve(audio.clone(), vec![Step::Send { limit: None }]);
        let refresher = ScriptedRefresher::new(&fresh.url);

        let (spool, written) = spool(&dead.url, "yt:test", refresher.as_ref(), None).expect("spool");

        assert_eq!(written, audio.len() as u64);
        assert_eq!(read_spool(&spool), audio);
        assert_eq!(refresher.calls(), 1);
    }

    #[test]
    fn a_410_after_some_bytes_resumes_at_the_next_unwritten_byte() {
        let audio = body(4_096);
        let dead = serve(
            audio.clone(),
            vec![Step::Send { limit: Some(100) }, Step::Refuse(410)],
        );
        let fresh = serve(audio.clone(), vec![Step::Send { limit: None }]);
        let refresher = ScriptedRefresher::new(&fresh.url);

        let (spool, written) = spool(&dead.url, "yt:test", refresher.as_ref(), None).expect("spool");

        assert_eq!(written, audio.len() as u64);
        assert_eq!(read_spool(&spool), audio, "the spool must be byte-identical");
        assert_eq!(refresher.calls(), 1);
        assert_eq!(
            fresh.ranges.lock().expect("ranges").as_slice(),
            [fresh.served_range(100, 4_095)],
            "the resume request must ask for the next unwritten byte, clamped to the known total"
        );
    }

    #[test]
    fn a_different_total_length_restarts_the_spool_without_another_refresh() {
        let first = body(4_096);
        let second = body(1_000);

        let dead = serve(
            first,
            vec![Step::Send { limit: Some(100) }, Step::Refuse(403)],
        );
        let fresh = serve(
            second.clone(),
            vec![Step::Send { limit: None }, Step::Send { limit: None }],
        );
        let refresher = ScriptedRefresher::new(&fresh.url);

        let (spool, written) = spool(&dead.url, "yt:test", refresher.as_ref(), None).expect("spool");

        assert_eq!(written, second.len() as u64);
        assert_eq!(read_spool(&spool), second);
        assert_eq!(refresher.calls(), 1, "a length change must not refresh again");
        let ranges = fresh.ranges.lock().expect("ranges");
        assert_eq!(ranges.len(), 2, "one rejected request, then a restart: {ranges:?}");
        assert_eq!(ranges[1], fresh.served_range(0, 999));
    }

    #[test]
    fn a_403_retries_with_query_range_before_refreshing() {
        let audio = body(4_096);
        let flaky = serve(
            audio.clone(),
            vec![Step::Refuse(403), Step::Send { limit: None }],
        );
        let refresher = ScriptedRefresher::new("http://127.0.0.1:9/never");

        let (spool, written) = spool(&flaky.url, "yt:test", refresher.as_ref(), None)
            .expect("query range fallback");

        assert_eq!(written, audio.len() as u64);
        assert_eq!(read_spool(&spool), audio);
        assert_eq!(refresher.calls(), 0, "the query-range retry handled the 403");
        let ranges = flaky.ranges.lock().expect("ranges");
        assert_eq!(ranges.len(), 2, "range request plus query fallback: {ranges:?}");
        assert_eq!(ranges[0], flaky.served_range(0, STEP_BYTES as usize - 1));
        assert_eq!(ranges[1], "", "the fallback omits the Range header");
    }

    #[test]
    fn query_range_url_sets_range_and_preserves_params() {
        let url = with_range_query(
            "https://rr1---sn.googlevideo.com/videoplayback?c=VISIONOS&range=old&itag=140",
            "262144-524287",
        )
        .expect("query url");
        assert!(url.contains("c=VISIONOS"), "{url}");
        assert!(url.contains("itag=140"), "{url}");
        assert!(url.contains("range=262144-524287"), "{url}");
        assert!(!url.contains("range=old"), "{url}");
    }

    #[test]
    fn stream_requests_send_riff_user_agent_and_bounded_range() {
        let audio = body(4_096);
        let source = serve(audio.clone(), vec![Step::Send { limit: None }]);
        let refresher = ScriptedRefresher::new(&source.url);

        let (spool, written) = spool(&source.url, "yt:test", refresher.as_ref(), None)
            .expect("download");

        assert_eq!(written, audio.len() as u64);
        assert_eq!(read_spool(&spool), audio);
        let agents = source.agents.lock().expect("agents");
        assert_eq!(agents.len(), 1);
        let agent_value = agents[0]
            .split_once(':')
            .map(|(_, value)| value.trim())
            .unwrap_or("");
        assert_eq!(agent_value, stream_user_agent(&source.url));
        let ranges = source.ranges.lock().expect("ranges");
        assert_eq!(ranges[0], source.served_range(0, STEP_BYTES as usize - 1));
    }

    #[test]
    fn an_always_refusing_stream_gives_up_after_two_refreshes() {
        let audio = body(512);
        let dead = serve(audio, vec![Step::Refuse(403); 6]);
        let refresher = ScriptedRefresher::new(&dead.url);

        let error = spool(&dead.url, "yt:test", refresher.as_ref(), None).expect_err("refused");

        assert!(error.is_transient(), "{error:?}");
        assert!(error.to_string().contains("refused after 2 refreshes"), "{error}");
        assert_eq!(refresher.calls(), 2);
    }

    #[test]
    fn other_statuses_never_refresh() {
        for code in [404u16, 429, 500, 503] {
            let dead = serve(body(64), vec![Step::Refuse(code)]);
            let refresher = ScriptedRefresher::new("http://127.0.0.1:9/never");

            let error = spool(&dead.url, "yt:test", refresher.as_ref(), None).expect_err("status");

            assert!(error.is_transient(), "{code}: {error:?}");
            assert!(error.to_string().contains(&code.to_string()), "{code}: {error}");
            assert_eq!(refresher.calls(), 0, "{code} must not refresh");
        }
    }

    #[test]
    fn a_permanent_refresh_failure_is_passed_up_unchanged() {
        let dead = serve(body(64), vec![Step::Refuse(403)]);
        let failure = AppError::permanent(
            ErrorSource::Streaming,
            "yt:test is not available in your region",
            Some(403),
        );
        let refresher = ScriptedRefresher::failing(&dead.url, failure.clone());

        let error = spool(&dead.url, "yt:test", refresher.as_ref(), None).expect_err("permanent");

        assert!(matches!(
            error,
            AppError::Permanent { code: Some(403), .. }
        ));
        assert_eq!(error.to_string(), failure.to_string());
        assert_eq!(refresher.calls(), 1, "a permanent error stops the loop");
    }

    #[test]
    fn temp_paths_are_unique_and_hidden_in_the_temp_dir() {
        let first = temp_path();
        let second = temp_path();

        assert_ne!(first, second);
        assert!(first.starts_with(std::env::temp_dir()));
        assert!(first
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("infi-g-stream-")));
    }

    #[test]
    fn spool_deletes_its_file_on_drop() {
        let path = temp_path();
        fs::write(&path, b"audio").expect("write");

        {
            let spool = Spool { path: path.clone(), owned: true };
            assert!(spool.path().exists());
        }

        assert!(!path.exists(), "the spool file must be removed on drop");
    }

    /// A directory of its own, so a sweep test never looks at the real temp dir.
    fn sweep_test_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "infi-g-sweep-test-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create the sweep test dir");
        dir
    }

    #[test]
    fn sweep_removes_only_spool_shaped_files() {
        // A live spool is protected by age; the throwaway directory lets the
        // test sweep with no age threshold at all.
        let dir = sweep_test_dir();
        let spool = dir.join("infi-g-stream-123-456-7.m4a");
        let other_ext = dir.join("infi-g-stream-123-456-7.txt");
        let other_name = dir.join("track.m4a");
        let subdir = dir.join("infi-g-stream-dir.m4a");

        for path in [&spool, &other_ext, &other_name] {
            fs::write(path, b"audio").expect("write");
        }
        fs::create_dir(&subdir).expect("create subdir");

        let removed = sweep_spools_in(&dir, Duration::ZERO);

        assert_eq!(removed, 1, "only the spool-shaped file goes");
        assert!(!spool.exists(), "the orphaned spool must be removed");
        assert!(other_ext.exists(), "a different extension is not a spool");
        assert!(other_name.exists(), "a different name is not a spool");
        assert!(subdir.exists(), "a directory is never removed");

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_partial_spool_decodes_before_the_download_finishes() {
        use crate::playback::decoder::Progress;
        use std::sync::atomic::AtomicBool;

        let audio = wav_bytes(5.0, 44_100);
        assert!(
            audio.len() as u64 > FIRST_AUDIO_BYTES * 2,
            "the fixture must be large enough for a partial handover"
        );

        let source = serve(
            audio.clone(),
            vec![
                Step::Send {
                    limit: Some(FIRST_AUDIO_BYTES as usize),
                },
                Step::Send { limit: None },
            ],
        );

        let cancel = Cancel::new();
        let progress = Arc::new(Progress::new(cancel, Arc::new(AtomicBool::new(false))));
        let refresher = ScriptedRefresher::new(&source.url);
        let mut download = SpoolDownload::start(
            &source.url,
            "yt:progressive",
            Some(Arc::clone(&progress)),
        )
        .expect("start the download");

        assert_eq!(
            download.step(refresher.as_ref(), None, true).expect("first step"),
            DownloadStep::More
        );
        assert!(
            download.written() < audio.len() as u64,
            "the point of the test is an incomplete spool"
        );

        let mut stream = DecodedStream::open_partial(download.spool(), Arc::clone(&progress))
            .expect("a partial spool must open");
        assert_eq!(stream.sample_rate, 44_100);

        match stream.next_packet().expect("decode from the partial spool") {
            Decoded::Samples(samples) => assert!(!samples.is_empty()),
            Decoded::End => panic!("the written edge must not read as end of stream"),
            Decoded::Wait => panic!("the first fragment is on disk, so there is audio to decode"),
        }
    }

    #[test]
    fn a_seek_past_the_downloaded_edge_is_deferred_not_fatal() {
        use crate::playback::decoder::Progress;
        use std::sync::atomic::AtomicBool;

        let audio = wav_bytes(5.0, 44_100);
        let limit = FIRST_AUDIO_BYTES as usize;
        let source = serve(
            audio.clone(),
            vec![
                Step::Send { limit: Some(limit) },
                Step::Send { limit: None },
            ],
        );

        let cancel = Cancel::new();
        let wake = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Progress::new(cancel, Arc::clone(&wake)));
        let refresher = ScriptedRefresher::new(&source.url);
        let mut download = SpoolDownload::start(
            &source.url,
            "yt:progressive",
            Some(Arc::clone(&progress)),
        )
        .expect("start the download");
        download.step(refresher.as_ref(), None, true).expect("first step");

        let mut stream = DecodedStream::open_partial(download.spool(), Arc::clone(&progress))
            .expect("a partial spool must open");

        // 4.5 s of a 5 s track is far past the first 128 KiB on disk. The seek
        // waits for the download, and `Stop` interrupt the wait: it must come
        // back as deferred, not as a failed track.
        let waker = Arc::clone(&wake);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            waker.store(true, Ordering::SeqCst);
        });

        match stream.seek(4_500).expect("a deferred seek is not an error") {
            Seeked::Deferred => {}
            Seeked::Moved => panic!("the target is past the downloaded edge"),
        }

        wake.store(false, Ordering::SeqCst);
        while download
            .step(refresher.as_ref(), None, false)
            .expect("finish the download")
            != DownloadStep::Done
        {}
        progress.finish();

        assert!(
            matches!(stream.seek(4_500).expect("seek a complete spool"), Seeked::Moved),
            "once the spool is complete the same seek must move"
        );
    }

    #[test]
    fn a_read_at_the_written_edge_waits_and_resumes() {
        use crate::playback::decoder::Progress;
        use std::sync::atomic::AtomicBool;

        let audio = wav_bytes(5.0, 44_100);
        let limit = FIRST_AUDIO_BYTES as usize;
        let source = serve(
            audio.clone(),
            vec![
                Step::Send { limit: Some(limit) },
                Step::Send { limit: None },
            ],
        );

        let cancel = Cancel::new();
        let wake = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Progress::new(cancel, Arc::clone(&wake)));
        let refresher = ScriptedRefresher::new(&source.url);
        let mut download = SpoolDownload::start(
            &source.url,
            "yt:progressive",
            Some(Arc::clone(&progress)),
        )
        .expect("start the download");
        download.step(refresher.as_ref(), None, true).expect("first step");

        let mut stream = DecodedStream::open_partial(download.spool(), Arc::clone(&progress))
            .expect("a partial spool must open");

        // Interrupt the read once it reaches the written edge, exactly as
        // `Player::stop` does from another thread.
        let waker = Arc::clone(&wake);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            waker.store(true, Ordering::SeqCst);
        });

        let mut waited = false;
        for _ in 0..10_000 {
            match stream.next_packet().expect("decode before the download resumes") {
                Decoded::Samples(_) => {}
                Decoded::Wait => {
                    waited = true;
                    break;
                }
                Decoded::End => panic!("the written edge must not read as end of stream"),
            }
        }
        assert!(waited, "a read at the written edge must wait for more data");

        wake.store(false, Ordering::SeqCst);
        while download
            .step(refresher.as_ref(), None, false)
            .expect("finish the download")
            != DownloadStep::Done
        {}
        progress.finish();

        let mut samples = 0usize;
        let mut ended = false;
        for _ in 0..100_000 {
            match stream.next_packet().expect("decode after the download finished") {
                Decoded::Samples(packet) => samples += packet.len(),
                Decoded::Wait => continue,
                Decoded::End => {
                    ended = true;
                    break;
                }
            }
        }

        assert!(ended, "the stream must end once the spool is complete");
        assert!(samples > 0, "audio after the edge must be decoded");
    }

    #[test]
    fn sweep_keeps_spools_younger_than_the_threshold() {
        // The production threshold is an hour; a file just written is far
        // younger, so a live instance's spool must survive the sweep.
        let dir = sweep_test_dir();
        let spool = dir.join("infi-g-stream-123-456-7.m4a");
        fs::write(&spool, b"audio").expect("write");

        assert_eq!(sweep_spools_in(&dir, ORPHAN_SPOOL_AGE), 0);
        assert!(spool.exists(), "a fresh spool belongs to a live instance");

        fs::remove_dir_all(&dir).ok();
    }
}
