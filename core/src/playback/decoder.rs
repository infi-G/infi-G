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
use std::io::{self, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use reqwest::blocking::{Client, Response};
use reqwest::header::RANGE;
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
    cancel: Option<&Cancel>,
) -> Result<(Spool, u64), AppError> {
    let cancelled = |cancel: Option<&Cancel>| cancel.is_some_and(Cancel::is_cancelled);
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
        if cancelled(cancel) {
            return Err(Cancel::cancellation(track_id));
        }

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

        // `io::copy` can run for seconds on a slow link, so the flag is read
        // again between chunks rather than only between requests (DECISION #8).
        if cancelled(cancel) {
            return Err(Cancel::cancellation(track_id));
        }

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

        let file = File::open(spool.path()).map_err(|error| {
            AppError::permanent(
                ErrorSource::Playback,
                format!("cannot reopen the stream spool: {error}"),
                None,
            )
        })?;

        let stream = MediaSourceStream::new(Box::new(file), Default::default());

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

                    return Ok(Some(samples));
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

                    return Ok(Some(samples[..needed].to_vec()));
                }
            }
        }
    }

    /// Seek to `position_ms`. Flushes the decoder, so the next packet starts
    /// at the requested position.
    pub fn seek(&mut self, position_ms: u64) -> Result<(), AppError> {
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

        self.reader
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(decode_error)?;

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

        let (spool, written) = spool(&dead.url, "yt:test", refresher.as_ref(), None).expect("spool");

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
            let spool = Spool { path: path.clone() };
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
