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
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reqwest::blocking::{Client, Response};
use reqwest::header::RANGE;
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

/// A spooled download that deletes itself when playback lets go of it.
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
/// Returns the spool and the number of bytes written.
fn spool(url: &str) -> Result<(Spool, u64), AppError> {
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

    loop {
        let response = client
            .get(url)
            .header(RANGE, format!("bytes={written}-"))
            .send()
            .map_err(stream_error)?;

        if !response.status().is_success() {
            return Err(AppError::transient(
                ErrorSource::Playback,
                format!("the audio stream answered {}", response.status()),
            ));
        }

        if total.is_none() {
            total = total_len(&response, written);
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
    pub fn open(url: &str) -> Result<Self, AppError> {
        let (spool, spooled_bytes) = spool(url)?;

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
