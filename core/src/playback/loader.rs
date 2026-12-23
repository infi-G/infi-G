//! The loader thread: stream acquisition off the engine thread (DECISION #8).
//!
//! The engine used to spool, refresh and open a stream inline, so a download or
//! a 20 s refresh wait held the engine thread and `Stop` sat in the queue. Now
//! every `Load` spawns one loader that owns the spool, the refresh, the probe
//! and the decoder construction, and hands back exactly one message:
//! [`LoadOutcome`] carrying its generation. The engine drops any outcome whose
//! generation is not current, and dropping it deletes that spool file.
//!
//! Cancellation is one atomic flag, set by `Stop`, by a newer `Load` and by
//! engine shutdown. The engine never joins the loader.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{AppError, ErrorSource};
use crate::playback::cache::AudioCache;
use crate::playback::decoder::{
    DecodedStream, DownloadStep, Progress, SpoolDownload, FIRST_AUDIO_BYTES,
};
use crate::playback::refresh::StreamRefresher;

/// How long one wait for a refresh may run before the flag is read again.
/// Short enough to leave room in the 250 ms Stop budget (DECISION #8).
const CANCEL_SLICE: Duration = Duration::from_millis(50);

/// One shared cancellation flag.
///
/// Cheap to clone, `Send + Sync`, and never reused: a new `Load` gets a new
/// flag, so a late observation cannot cancel the wrong loader.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// The error a cancelled load reports to the engine. Transient: the URL is
    /// fine, the user changed their mind.
    pub fn cancellation(track_id: &str) -> AppError {
        AppError::transient(
            ErrorSource::Playback,
            format!("the load of {track_id} was cancelled"),
        )
    }
}

/// A refresher that can be abandoned.
///
/// `StreamRefresher::refresh` is synchronous and may block for the whole 20 s
/// deadline, so it cannot be interrupted in place. The call runs on its own
/// thread and this adapter waits for it in slices, returning as soon as the
/// flag is set. The refresh thread itself finishes on its own; nothing joins it.
pub struct CancellableRefresher {
    inner: Arc<dyn StreamRefresher>,
    cancel: Cancel,
}

impl CancellableRefresher {
    pub fn new(inner: Arc<dyn StreamRefresher>, cancel: Cancel) -> Self {
        Self { inner, cancel }
    }
}

impl StreamRefresher for CancellableRefresher {
    fn refresh(&self, track_id: &str) -> Result<String, AppError> {
        let (tx, rx) = mpsc::channel();
        let inner = Arc::clone(&self.inner);
        let id = track_id.to_owned();

        thread::Builder::new()
            .name("refresh".to_owned())
            .spawn(move || {
                let _ = tx.send(inner.refresh(&id));
            })
            .map_err(|error| {
                AppError::transient(
                    ErrorSource::Playback,
                    format!("cannot start the refresh: {error}"),
                )
            })?;

        loop {
            if self.cancel.is_cancelled() {
                return Err(Cancel::cancellation(track_id));
            }

            match rx.recv_timeout(CANCEL_SLICE) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(AppError::transient(
                        ErrorSource::Playback,
                        format!("the refresh for {track_id} ended without an answer"),
                    ))
                }
            }
        }
    }
}

/// `DecodedStream` crosses the thread boundary without `unsafe` (DECISION #8
/// failure mode 3). If it ever stops being `Send`, this stops compiling.
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<DecodedStream>();
};

/// What a loader sends back, exactly once.
pub struct LoadOutcome {
    pub generation: u64,
    pub elapsed: Duration,
    pub result: Result<DecodedStream, AppError>,
}

/// The engine's handle on one loader.
pub struct Loader {
    pub cancel: Cancel,
    pub outcome: Receiver<LoadOutcome>,
    /// False once the loader thread has finished, whether it succeeded, failed
    /// or was cancelled. Read by tests that check cancellation does not leak.
    pub alive: Arc<AtomicBool>,
}

/// Spawn the loader for one `Load`. Exactly one loader is in flight at a time;
/// the engine cancels the previous one first.
pub fn spawn(
    generation: u64,
    track_id: String,
    url: String,
    refresher: Arc<dyn StreamRefresher>,
    wake: Arc<AtomicBool>,
    audio_cache: Option<AudioCache>,
) -> std::io::Result<Loader> {
    let cancel = Cancel::new();
    let alive = Arc::new(AtomicBool::new(true));
    let (tx, rx) = mpsc::channel();

    let cancellable = Arc::new(CancellableRefresher::new(refresher, cancel.clone()));
    let loader_cancel = cancel.clone();
    let loader_alive = Arc::clone(&alive);
    let name = track_id.clone();

    thread::Builder::new()
        .name(format!("loader-{generation}"))
        .spawn(move || {
            let started = Instant::now();
            let progress = Arc::new(Progress::new(loader_cancel.clone(), Arc::clone(&wake)));

            let mut handed_over = false;
            let mut hand_over = |stream: DecodedStream| {
                handed_over = true;
                let _ = tx.send(LoadOutcome {
                    generation,
                    elapsed: started.elapsed(),
                    result: Ok(stream),
                });
            };

            let result = acquire(
                &url,
                &name,
                cancellable.as_ref(),
                &loader_cancel,
                &progress,
                audio_cache.as_ref(),
                &mut hand_over,
            );

            match result {
                Ok(()) => {}
                Err(error) if handed_over => {
                    // The reader is already playing from the spool; surfacing
                    // the error through `Progress` fails the stream with the
                    // classified error instead of a generic end of file.
                    progress.fail(error);
                }
                Err(error) => {
                    let _ = tx.send(LoadOutcome {
                        generation,
                        elapsed: started.elapsed(),
                        result: Err(error),
                    });
                }
            }

            loader_alive.store(false, Ordering::SeqCst);
        })?;

    Ok(Loader {
        cancel,
        outcome: rx,
        alive,
    })
}

/// Download until the first fragment can be opened (M1.5 progressive
/// spooling), hand the stream over, then keep downloading.
///
/// `Ok(())` means the stream was handed over while downloading, or opened
/// whole and handed over at the end. An error before the handover is returned
/// to the engine; an error after it is published on `progress`.
fn acquire(
    url: &str,
    track_id: &str,
    refresher: &dyn StreamRefresher,
    cancel: &Cancel,
    progress: &Arc<Progress>,
    audio_cache: Option<&AudioCache>,
    hand_over: &mut dyn FnMut(DecodedStream),
) -> Result<(), AppError> {
    if let Some(path) = url.strip_prefix("local-file://") {
        let stream = DecodedStream::open_local(Path::new(path))?;
        progress.finish();
        hand_over(stream);
        return Ok(());
    }

    // A completed download from an earlier play is opened straight from disk:
    // no resolve and no network. A corrupt cached file is removed and fetched again.
    if let Some(cache) = audio_cache {
        if let Some(cached) = cache.get(track_id) {
            match DecodedStream::open_local(&cached) {
                Ok(stream) => {
                    tracing::info!(
                        target: "playback",
                        "playing {track_id} from the audio cache"
                    );
                    progress.finish();
                    hand_over(stream);
                    return Ok(());
                }
                Err(error) => {
                    tracing::warn!(
                        target: "playback",
                        "cached audio for {track_id} could not be opened ({error}); fetching again"
                    );
                    cache.remove(track_id);
                }
            }
        }
    }

    let mut download = SpoolDownload::start(url, track_id, Some(Arc::clone(progress)))?;
    let mut handed_over = false;

    loop {
        let step = download.step(refresher, Some(cancel), !handed_over)?;

        if !handed_over && download.written() >= FIRST_AUDIO_BYTES {
            // The probe can still fail while the index is incomplete; that is
            // expected, so keep downloading and try at the next response.
            if let Ok(stream) = DecodedStream::open_partial(download.spool(), Arc::clone(progress))
            {
                hand_over(stream);
                handed_over = true;
            }
        }

        if step == DownloadStep::Done {
            break;
        }
    }

    progress.finish();

    if let Some(cache) = audio_cache {
        if let Err(error) = download.store_in_cache(cache) {
            tracing::warn!(
                target: "playback",
                "could not cache audio for {track_id}: {error}"
            );
        }
    }

    if handed_over {
        return Ok(());
    }

    let (spool, spooled_bytes) = download.finish()?;
    let stream = DecodedStream::open_spooled(spool, spooled_bytes)?;
    hand_over(stream);
    Ok(())
}
