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
//! Symphonia covers what YouTube Music serves (AAC in MP4) plus the common
//! local files. An `audio/webm` (Opus) stream needs the FFmpeg backend, which
//! is a follow-up too (`docs/API_DECISIONS.md` AD-12).

use std::fs::{self, File};
use std::io::{self, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reqwest::blocking::{Client, Response};
use reqwest::header::RANGE;
use reqwest::StatusCode;

use crate::playback::refresh::StreamRefresher;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

use crate::error::{AppError, ErrorSource};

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
struct Spool {
    path: PathBuf,
}

impl Spool {
    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Spool {
    fn drop(&mut self) {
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

/// Download `url` into a temp file, one ranged request at a time.
///
/// A 403 or 410 means the URL died: the refresher supplies a new one and the
/// download continues at the next unwritten byte. If the fresh stream reports a
/// different total length the bytes cannot be spliced, so the spool restarts
/// from zero. Every other status is unchanged from before (DECISION #6).
///
/// Returns the spool and the number of bytes written.
fn spool(
    url: &str,
    track_id: &str,
    refresher: &dyn StreamRefresher,
) -> Result<(Spool, u64), AppError> {
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|error| {
            AppError::permanent(ErrorSource::Playback, error.to_string(), None)
        })?;

    let path = temp_path();
    let spool = Spool { path };

    let mut file = File::create(spool.path()).map_err(|error| {
        AppError::permanent(
            ErrorSource::Playback,
            format!("cannot create the stream spool: {error}"),
            None,
        )
    })?;

    let mut written = 0u64;
    let mut total: Option<u64> = None;
    let mut current = url.to_owned();
    let mut refreshes = 0u32;

    loop {
        let response = client
            .get(&current)
            .header(RANGE, format!("bytes={written}-"))
            .send()
            .map_err(stream_error)?;

        let status = response.status();

        if !status.is_success() {
            if status == StatusCode::FORBIDDEN || status == StatusCode::GONE {
                if refreshes >= MAX_REFRESHES {
                    return Err(AppError::transient(
                        ErrorSource::Playback,
                        format!(
                            "stream refused after {MAX_REFRESHES} refreshes for {track_id}"
                        ),
                    ));
                }

                refreshes += 1;
                tracing::warn!(
                    target: "playback",
                    "stream refused ({}) for {track_id} at byte {written}; refresh {refreshes}/{MAX_REFRESHES}",
                    status.as_u16()
                );

                // A failure here is passed up unchanged: the engine does not
                // reclassify, wrap or retry what the resolver said.
                current = refresher.refresh(track_id)?;

                tracing::info!(
                    target: "playback",
                    "refreshed {track_id} after {written} bytes"
                );
                continue;
            }

            return Err(AppError::transient(
                ErrorSource::Playback,
                format!("the audio stream answered {status}"),
            ));
        }

        let fresh_total = total_len(&response, written);

        if lengths_disagree(total, fresh_total) {
            // Different bytes behind the URL: appending would splice two
            // encodings together, so start over. This uses no extra refresh.
            tracing::info!(
                target: "playback",
                "refreshed stream for {track_id} reports a different length ({total:?} -> {fresh_total:?}); restarting at byte 0"
            );
            truncate(&mut file)?;
            written = 0;
            total = fresh_total;
            continue;
        }

        if total.is_none() {
            total = fresh_total;
        }

        let mut response = response;
        let copied = io::copy(&mut response, &mut file).map_err(stream_io_error)?;
        written += copied;

        if copied == 0 {
            break;
        }

        if let Some(total) = total {
            if written >= total {
                break;
            }
        }

        if written > MAX_SPOOL_BYTES {
            return Err(AppError::permanent(
                ErrorSource::Playback,
                format!("the stream is larger than {MAX_SPOOL_BYTES} bytes"),
                None,
            ));
        }
    }

    if written == 0 {
        return Err(AppError::permanent(
            ErrorSource::Playback,
            "the stream returned no audio",
            None,
        ));
    }

    file.sync_all().map_err(|error| {
        AppError::permanent(
            ErrorSource::Playback,
            format!("cannot flush the stream spool: {error}"),
            None,
        )
    })?;

    Ok((spool, written))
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

fn temp_path() -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let tick = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);

    std::env::temp_dir().join(format!(
        "infi-g-stream-{}-{nanos}-{tick}.m4a",
        std::process::id()
    ))
}

/// One decoded stream: spool file, demuxer, decoder and their track.
pub struct DecodedStream {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    /// Sample rate of the decoded audio, as announced by the container.
    pub sample_rate: u32,
    /// Channels per decoded frame before folding to stereo.
    pub channels: u16,
    /// Track length in milliseconds; `0` when the container does not say.
    pub duration_ms: u64,
    /// Bytes spooled for this track.
    pub spooled_bytes: u64,
    eof: bool,
    /// Dropped last: removes the temp file.
    _spool: Spool,
}

impl DecodedStream {
    /// Spool the resolved URL and open it. Fails when the URL is dead, when
    /// the container is unknown, or when no decoder exists for the codec.
    pub fn open(
        url: &str,
        track_id: &str,
        refresher: &dyn StreamRefresher,
    ) -> Result<Self, AppError> {
        let (spool, spooled_bytes) = spool(url, track_id, refresher)?;

        let file = File::open(spool.path()).map_err(|error| {
            AppError::permanent(
                ErrorSource::Playback,
                format!("cannot reopen the stream spool: {error}"),
                None,
            )
        })?;

        let stream = MediaSourceStream::new(Box::new(file), Default::default());

        let mut hint = Hint::new();
        hint.with_extension("m4a");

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

        let sample_rate = codec_params.sample_rate.ok_or_else(|| {
            AppError::permanent(
                ErrorSource::Playback,
                "the audio track does not announce a sample rate",
                None,
            )
        })?;

        let channels = codec_params
            .channels
            .map(|channels| channels.count() as u16)
            .unwrap_or(2)
            .max(1);

        let decoder = symphonia::default::get_codecs()
            .make(&codec_params, &DecoderOptions::default())
            .map_err(|error| {
                AppError::permanent(
                    ErrorSource::Playback,
                    format!("no decoder for this audio format: {error}"),
                    None,
                )
            })?;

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
            eof: false,
            _spool: spool,
        })
    }

    /// True once the stream ended and no more packets will come.
    pub fn is_eof(&self) -> bool {
        self.eof
    }

    /// Decode the next packet into interleaved `f32` at the source rate and
    /// channel count. `None` means end of stream.
    ///
    /// Recoverable decode errors skip the packet: one corrupt frame is not a
    /// reason to stop the track.
    pub fn next_packet(&mut self) -> Result<Option<Vec<f32>>, AppError> {
        if self.eof {
            return Ok(None);
        }

        loop {
            let packet = match self.reader.next_packet() {
                Ok(packet) => packet,
                Err(SymphoniaError::IoError(error))
                    if error.kind() == io::ErrorKind::UnexpectedEof =>
                {
                    self.eof = true;
                    return Ok(None);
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

            let decoded = match self.decoder.decode(&packet) {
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

            return Ok(Some(samples[..needed].to_vec()));
        }
    }

    /// Seek to `position_ms`. Flushes the decoder, so the next packet starts
    /// at the requested position.
    pub fn seek(&mut self, position_ms: u64) -> Result<(), AppError> {
        let time = Time {
            seconds: position_ms / 1000,
            frac: (position_ms % 1000) as f64 / 1000.0,
        };

        self.reader
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(decode_error)?;

        self.decoder.reset();
        self.eof = false;

        Ok(())
    }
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

        let (spool, written) = spool(&dead.url, "yt:test", refresher.as_ref()).expect("spool");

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

        let (spool, written) = spool(&dead.url, "yt:test", refresher.as_ref()).expect("spool");

        assert_eq!(written, audio.len() as u64);
        assert_eq!(read_spool(&spool), audio, "the spool must be byte-identical");
        assert_eq!(refresher.calls(), 1);
        assert_eq!(
            fresh.ranges.lock().expect("ranges").as_slice(),
            [fresh.served(100)],
            "the resume request must ask for the next unwritten byte"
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

        let (spool, written) = spool(&dead.url, "yt:test", refresher.as_ref()).expect("spool");

        assert_eq!(written, second.len() as u64);
        assert_eq!(read_spool(&spool), second);
        assert_eq!(refresher.calls(), 1, "a length change must not refresh again");
        let ranges = fresh.ranges.lock().expect("ranges");
        assert_eq!(ranges.len(), 2, "one rejected request, then a restart: {ranges:?}");
        assert_eq!(ranges[1], fresh.served(0));
    }

    #[test]
    fn an_always_refusing_stream_gives_up_after_two_refreshes() {
        let audio = body(512);
        let dead = serve(audio, vec![Step::Refuse(403); 6]);
        let refresher = ScriptedRefresher::new(&dead.url);

        let error = spool(&dead.url, "yt:test", refresher.as_ref()).expect_err("refused");

        assert!(error.is_transient(), "{error:?}");
        assert!(error.to_string().contains("refused after 2 refreshes"), "{error}");
        assert_eq!(refresher.calls(), 2);
    }

    #[test]
    fn other_statuses_never_refresh() {
        for code in [404u16, 429, 500, 503] {
            let dead = serve(body(64), vec![Step::Refuse(code)]);
            let refresher = ScriptedRefresher::new("http://127.0.0.1:9/never");

            let error = spool(&dead.url, "yt:test", refresher.as_ref()).expect_err("status");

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

        let error = spool(&dead.url, "yt:test", refresher.as_ref()).expect_err("permanent");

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
            let spool = Spool { path: path.clone() };
            assert!(spool.path().exists());
        }

        assert!(!path.exists(), "the spool file must be removed on drop");
    }

}
