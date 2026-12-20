//! Download pipeline (DECISION #31, B6.1): transcode or copy with the
//! FFmpeg CLI (never linked), embed metadata, and verify the result
//! before the job is marked done. FFmpeg discovery mirrors yt-dlp:
//! `INFI_G_FFMPEG` env, then `ffmpeg` on PATH (`INFI_G_FFPROBE`
//! likewise for the prober).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::db::Database;
use crate::error::{AppError, ErrorSource};
use crate::library::model::LibraryTrack;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Job lifecycle stored in `downloads.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            DownloadStatus::Queued => "queued",
            DownloadStatus::Running => "running",
            DownloadStatus::Done => "done",
            DownloadStatus::Failed => "failed",
            DownloadStatus::Cancelled => "cancelled",
        }
    }

    pub fn from_str_name(name: &str) -> Self {
        match name {
            "running" => DownloadStatus::Running,
            "done" => DownloadStatus::Done,
            "failed" => DownloadStatus::Failed,
            "cancelled" => DownloadStatus::Cancelled,
            _ => DownloadStatus::Queued,
        }
    }
}

/// One `downloads` row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DownloadJob {
    pub track_id: String,
    pub file_path: String,
    pub file_size: i64,
    pub format: String,
    pub bitrate: Option<i64>,
    pub status: DownloadStatus,
    pub error_message: Option<String>,
    pub downloaded_at: i64,
    pub updated_at: i64,
}

/// Output container/codec choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadFormat {
    M4a,
    Mp3,
    Flac,
    Opus,
    Ogg,
}

impl DownloadFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            DownloadFormat::M4a => "m4a",
            DownloadFormat::Mp3 => "mp3",
            DownloadFormat::Flac => "flac",
            DownloadFormat::Opus => "opus",
            DownloadFormat::Ogg => "ogg",
        }
    }

    pub fn from_str_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "mp3" => DownloadFormat::Mp3,
            "flac" => DownloadFormat::Flac,
            "opus" => DownloadFormat::Opus,
            "ogg" | "oga" => DownloadFormat::Ogg,
            _ => DownloadFormat::M4a,
        }
    }

    /// FFmpeg audio codec arguments (256 kbit/s target where lossy).
    fn codec_args(self) -> Vec<&'static str> {
        match self {
            DownloadFormat::M4a => vec!["-c:a", "aac", "-b:a", "256k"],
            DownloadFormat::Mp3 => vec!["-c:a", "libmp3lame", "-b:a", "256k"],
            DownloadFormat::Flac => vec!["-c:a", "flac"],
            DownloadFormat::Opus => vec!["-c:a", "libopus", "-b:a", "256k"],
            // libvorbis at 192k (256k mono exceeds vorbis encoder limits).
            DownloadFormat::Ogg => vec!["-c:a", "libvorbis", "-b:a", "192k"],
        }
    }

    pub fn bitrate_kbps(self) -> Option<i64> {
        match self {
            DownloadFormat::Flac => None,
            DownloadFormat::Ogg => Some(192),
            _ => Some(256),
        }
    }

    /// Whether this container can carry an attached cover picture
    /// (the Ogg muxer rejects mjpeg picture streams, so Opus/Ogg
    /// downloads ship without embedded art).
    pub fn can_carry_cover(self) -> bool {
        matches!(self, DownloadFormat::Mp3 | DownloadFormat::M4a | DownloadFormat::Flac)
    }
}

/// Where the source bytes come from: a local file (spool/import) or a
/// URL (a resolved stream URL; the caller owns resolving/refresh).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DownloadSource {
    File(PathBuf),
    Url(String),
}

/// One download request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub track: LibraryTrack,
    pub source: DownloadSource,
    pub dest_dir: PathBuf,
    pub format: DownloadFormat,
}

fn storage_error(context: &str, error: sqlx::Error) -> AppError {
    AppError::permanent(ErrorSource::Storage, format!("{context}: {error}"), None)
}

/// Filesystem-safe file stem characters.
pub fn sanitize_filename(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                ' '
            } else {
                ch
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        "track".to_owned()
    } else {
        trimmed.chars().take(120).collect()
    }
}

fn no_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

/// The download pipeline over the `downloads` table.
pub struct DownloadService {
    db: Database,
    ffmpeg: String,
    ffprobe: String,
}

impl DownloadService {
    pub fn new(db: Database) -> Self {
        Self::with_tools(
            db,
            std::env::var("INFI_G_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_owned()),
            std::env::var("INFI_G_FFPROBE").unwrap_or_else(|_| "ffprobe".to_owned()),
        )
    }

    /// Configured ffmpeg binary (env/default discovery or explicit path).
    pub fn ffmpeg_path(&self) -> &str {
        &self.ffmpeg
    }

    pub fn with_tools(db: Database, ffmpeg: String, ffprobe: String) -> Self {
        Self { db, ffmpeg, ffprobe }
    }

    async fn upsert_job(&self, job: &DownloadJob) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO downloads \
             (track_id, file_path, file_size, format, bitrate, downloaded_at, status, error_message, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT(track_id) DO UPDATE SET \
                 file_path = excluded.file_path, file_size = excluded.file_size, \
                 format = excluded.format, bitrate = excluded.bitrate, \
                 downloaded_at = excluded.downloaded_at, status = excluded.status, \
                 error_message = excluded.error_message, updated_at = excluded.updated_at",
        )
        .bind(&job.track_id)
        .bind(&job.file_path)
        .bind(job.file_size)
        .bind(&job.format)
        .bind(job.bitrate)
        .bind(job.downloaded_at)
        .bind(job.status.as_str())
        .bind(&job.error_message)
        .bind(job.updated_at)
        .execute(self.db.writer())
        .await
        .map_err(|error| storage_error("download write failed", error))?;
        Ok(())
    }

    /// Put an earlier job row back after a failed stale-URL retry.
    pub async fn restore_job(&self, job: &DownloadJob) -> Result<(), AppError> {
        self.upsert_job(job).await
    }

    /// All recorded jobs, newest first.
    pub async fn list_jobs(&self) -> Result<Vec<DownloadJob>, AppError> {
        let rows = sqlx::query(
            "SELECT track_id, file_path, file_size, format, bitrate, downloaded_at, \
             status, error_message, updated_at FROM downloads ORDER BY updated_at DESC, track_id",
        )
        .fetch_all(self.db.reader())
        .await
        .map_err(|error| storage_error("download list failed", error))?;
        Ok(rows
            .iter()
            .map(|row| DownloadJob {
                track_id: row.get("track_id"),
                file_path: row.get("file_path"),
                file_size: row.get("file_size"),
                format: row.get("format"),
                bitrate: row.get("bitrate"),
                status: DownloadStatus::from_str_name(&row.get::<String, _>("status")),
                error_message: row.get("error_message"),
                downloaded_at: row.get("downloaded_at"),
                updated_at: row.get("updated_at"),
            })
            .collect())
    }

    /// Delete one download: remove its file from disk and drop its
    /// `downloads` row. A file that is already missing is ignored; any other
    /// remove error leaves the row so the caller can show the error and retry.
    pub async fn delete_job(&self, track_id: &str) -> Result<bool, AppError> {
        let row = sqlx::query("SELECT file_path FROM downloads WHERE track_id = ?1")
            .bind(track_id)
            .fetch_optional(self.db.reader())
            .await
            .map_err(|error| storage_error("download lookup failed", error))?;
        let Some(row) = row else {
            return Ok(false);
        };
        let file_path: String = row.get("file_path");
        if !file_path.is_empty() {
            match std::fs::remove_file(&file_path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(AppError::permanent(
                        ErrorSource::Storage,
                        format!("cannot delete {}: {error}", file_path),
                        None,
                    ));
                }
            }
        }
        sqlx::query("DELETE FROM downloads WHERE track_id = ?1")
            .bind(track_id)
            .execute(self.db.writer())
            .await
            .map_err(|error| storage_error("download delete failed", error))?;
        Ok(true)
    }

    /// Run one download end to end: stage the source, transcode with
    /// metadata embedded, verify, then record Done (or Failed with the
    /// reason). The returned job always carries the outcome; DB errors
    /// are the only `Err`.
    pub async fn download(&self, request: &DownloadRequest, now: i64) -> Result<DownloadJob, AppError> {
        let format = request.format;
        let filename = format!(
            "{} - {}.{}",
            sanitize_filename(&request.track.artist),
            sanitize_filename(&request.track.title),
            format.as_str()
        );
        let dest = request.dest_dir.join(&filename);
        let mut job = DownloadJob {
            track_id: request.track.id.clone(),
            file_path: dest.to_string_lossy().into_owned(),
            file_size: 0,
            format: format.as_str().to_owned(),
            bitrate: format.bitrate_kbps(),
            status: DownloadStatus::Queued,
            error_message: None,
            downloaded_at: 0,
            updated_at: now,
        };
        self.upsert_job(&job).await?;
        job.status = DownloadStatus::Running;
        job.updated_at = now;
        self.upsert_job(&job).await?;

        match self.run_pipeline(request, &dest).await {
            Ok(size) => {
                job.status = DownloadStatus::Done;
                job.file_size = size as i64;
                job.downloaded_at = now;
                job.error_message = None;
                job.updated_at = now;
                self.upsert_job(&job).await?;
                Ok(job)
            }
            Err(message) => {
                job.status = DownloadStatus::Failed;
                job.error_message = Some(message);
                job.updated_at = now;
                self.upsert_job(&job).await?;
                Ok(job)
            }
        }
    }

    async fn run_pipeline(&self, request: &DownloadRequest, dest: &Path) -> Result<u64, String> {
        std::fs::create_dir_all(&request.dest_dir)
            .map_err(|error| format!("destination directory failed: {error}"))?;
        let unique = format!(
            "infi-g-dl-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        );
        let temp_dir = std::env::temp_dir();
        let staged = temp_dir.join(format!("{unique}.src"));
        // The output temp needs the real extension: ffmpeg picks the
        // muxer from it (".out" is rejected).
        let transcoded = temp_dir.join(format!("{unique}.{}", request.format.as_str()));

        let staging = match &request.source {
            DownloadSource::File(path) => std::fs::copy(path, &staged)
                .map(|_| ())
                .map_err(|error| format!("source copy failed: {error}")),
            DownloadSource::Url(url) => self.download_url(url, &staged).await,
        };
        if let Err(message) = staging {
            let _ = std::fs::remove_file(&staged);
            return Err(message);
        }

        let result = self.transcode_and_verify(request, &staged, &transcoded, dest).await;
        let _ = std::fs::remove_file(&staged);
        let _ = std::fs::remove_file(&transcoded);
        result
    }

    async fn download_url(&self, url: &str, dest: &Path) -> Result<(), String> {
        use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, RANGE, USER_AGENT};
        use reqwest::StatusCode;
        use tokio::io::{AsyncSeekExt, AsyncWriteExt};

        /// Per-request bound, the same 256 KiB step the playback decoder
        /// uses so googlevideo does not refuse a large/unbounded range.
        const STEP_BYTES: u64 = 256 * 1024;

        async fn source_get(
            client: &reqwest::Client,
            url: &str,
            range: Option<&str>,
        ) -> Result<reqwest::Response, String> {
            let mut request = client
                .get(url)
                .header(USER_AGENT, crate::streaming::stream_user_agent(url))
                .header(ACCEPT, "*/*")
                .header(ACCEPT_LANGUAGE, "en-US,en;q=0.9");
            if let Some(range) = range {
                request = request.header(RANGE, range);
            }
            request
                .send()
                .await
                .map_err(|_| "source request failed".to_owned())
        }

        fn response_total(response: &reqwest::Response) -> Option<u64> {
            response
                .headers()
                .get("content-range")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.rsplit('/').next())
                .and_then(|total| total.trim().parse().ok())
        }

        let client = reqwest::Client::builder()
            .build()
            .map_err(|_| "http client failed".to_owned())?;
        let mut file = tokio::fs::File::create(dest)
            .await
            .map_err(|error| format!("temp file failed: {error}"))?;
        let mut written: u64 = 0;
        let mut total: Option<u64> = None;
        let mut restarted = false;

        loop {
            let end = total
                .map(|known| written.saturating_add(STEP_BYTES).min(known).saturating_sub(1))
                .unwrap_or_else(|| written.saturating_add(STEP_BYTES - 1))
                .max(written);
            let range_value = format!("{written}-{end}");
            let range_header = format!("bytes={range_value}");
            let mut response = source_get(&client, url, Some(&range_header)).await?;
            let mut status = response.status();

            // Riff's chunked googlevideo fallback: a 403 on the Range
            // header is retried once with the query-range form and no
            // Range header before treating the URL as refused. A still
            // refusing URL surfaces as `source http 403` so the facade
            // can refresh the cached stream URL and retry once.
            if status == StatusCode::FORBIDDEN {
                if let Some(fallback_url) = crate::streaming::with_range_query(url, &range_value) {
                    if let Ok(fallback) = source_get(&client, &fallback_url, None).await {
                        if fallback.status().is_success() {
                            response = fallback;
                            status = response.status();
                        }
                    }
                }
            }

            if status == StatusCode::RANGE_NOT_SATISFIABLE && written > 0 {
                break;
            }
            if !status.is_success() {
                return Err(format!("source http {}", status.as_u16()));
            }

            // A plain 200 ignores Range and starts at byte 0: drain the
            // whole body, restarting the staged file if we already wrote.
            if status == StatusCode::OK {
                if written > 0 {
                    file.set_len(0)
                        .await
                        .map_err(|error| format!("temp write failed: {error}"))?;
                    file.seek(std::io::SeekFrom::Start(0))
                        .await
                        .map_err(|error| format!("temp write failed: {error}"))?;
                    written = 0;
                }
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|_| "source body failed".to_owned())?
                {
                    file.write_all(&chunk)
                        .await
                        .map_err(|error| format!("temp write failed: {error}"))?;
                    written += chunk.len() as u64;
                }
                break;
            }

            let fresh_total = response_total(&response);
            if let Some(known) = total {
                if fresh_total.is_some_and(|fresh| fresh != known) {
                    if restarted {
                        return Err("source length changed".to_owned());
                    }
                    restarted = true;
                    total = fresh_total;
                    file.set_len(0)
                        .await
                        .map_err(|error| format!("temp write failed: {error}"))?;
                    file.seek(std::io::SeekFrom::Start(0))
                        .await
                        .map_err(|error| format!("temp write failed: {error}"))?;
                    written = 0;
                    continue;
                }
            }
            if total.is_none() {
                total = fresh_total;
            }

            let cap = total
                .map(|known| known.saturating_sub(written))
                .unwrap_or(STEP_BYTES)
                .min(STEP_BYTES);
            let mut copied = 0u64;
            while copied < cap {
                let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|_| "source body failed".to_owned())?
                else {
                    break;
                };
                let take = (cap - copied).min(chunk.len() as u64) as usize;
                file.write_all(&chunk[..take])
                    .await
                    .map_err(|error| format!("temp write failed: {error}"))?;
                written += take as u64;
                copied += take as u64;
                if take < chunk.len() {
                    break;
                }
            }
            if total.is_some_and(|known| written >= known) {
                break;
            }
            if copied == 0 {
                break;
            }
        }

        file.flush()
            .await
            .map_err(|error| format!("temp write failed: {error}"))?;
        if written == 0 {
            return Err("source returned no bytes".to_owned());
        }
        Ok(())
    }

    async fn transcode_and_verify(
        &self,
        request: &DownloadRequest,
        staged: &Path,
        transcoded: &Path,
        dest: &Path,
    ) -> Result<u64, String> {
        let track = &request.track;
        // Best-effort cover download (failure just ships without art).
        let cover_path = match &track.artwork_250 {
            Some(url) if request.format.can_carry_cover() => {
                let cover = transcoded.with_extension("cover.jpg");
                match self.download_url(url, &cover).await {
                    Ok(()) => Some(cover),
                    Err(_) => None,
                }
            }
            _ => None,
        };
        let mut command = Command::new(&self.ffmpeg);
        command
            .arg("-y")
            .arg("-hide_banner")
            .arg("-loglevel")
            .arg("error")
            .arg("-i")
            .arg(staged);
        if let Some(cover) = &cover_path {
            command
                .arg("-i")
                .arg(cover)
                .args(["-map", "0:a:0", "-map", "1:v:0", "-c:v", "mjpeg"]);
            if request.format == DownloadFormat::Mp3 {
                command.args([
                    "-id3v2_version", "3",
                    "-metadata:s:v", "title=Album cover",
                    "-metadata:s:v", "comment=Cover (front)",
                ]);
            } else {
                command.args(["-disposition:v:0", "attached_pic"]);
            }
        } else {
            command.arg("-vn");
        }
        command
            .arg("-metadata")
            .arg(format!("title={}", track.title))
            .arg("-metadata")
            .arg(format!("artist={}", track.artist));
        if let Some(album) = &track.album {
            command.arg("-metadata").arg(format!("album={album}"));
        }
        if let Some(year) = track.release_year {
            command.arg("-metadata").arg(format!("date={year}"));
        }
        command
            .args(request.format.codec_args())
            .arg(transcoded);
        no_window(&mut command);
        let output = command
            .output()
            .map_err(|error| format!("ffmpeg start failed: {error}"))?;
        if let Some(cover) = &cover_path {
            let _ = std::fs::remove_file(cover);
        }
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let tail: String = stderr.chars().rev().take(400).collect::<String>()
                .chars().rev().collect();
            return Err(format!("ffmpeg failed: {}", tail.trim()));
        }

        self.verify(transcoded, track.duration_ms).await?;

        std::fs::rename(transcoded, dest)
            .or_else(|_| std::fs::copy(transcoded, dest).map(|_| ()))
            .map_err(|error| format!("destination write failed: {error}"))?;
        std::fs::metadata(dest).map(|meta| meta.len()).map_err(|error| format!("result stat failed: {error}"))
    }

    /// The output must decode, and (when probed and expected) its
    /// duration must agree within the tolerance.
    async fn verify(&self, path: &Path, expected_ms: i64) -> Result<(), String> {
        if let Some(probed_ms) = self.probe_duration(path) {
            if expected_ms > 0 {
                let tolerance = (expected_ms / 10).max(3_000);
                if (probed_ms - expected_ms).abs() > tolerance {
                    return Err(format!(
                        "verification failed: duration {probed_ms}ms vs expected {expected_ms}ms"
                    ));
                }
            }
            return Ok(());
        }
        // ffprobe unavailable or unreadable: a full null decode is the check.
        let mut command = Command::new(&self.ffmpeg);
        command
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-f", "null", "-"]);
        no_window(&mut command);
        let output = command
            .output()
            .map_err(|error| format!("verification start failed: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err("verification failed: output does not decode".to_owned())
        }
    }

    /// Duration of a media file in ms via ffprobe, if it answers.
    pub fn probe_duration(&self, path: &Path) -> Option<i64> {
        let mut command = Command::new(&self.ffprobe);
        command
            .args(["-v", "error", "-show_entries", "format=duration", "-of", "default=noprint_wrappers=1:nokey=1"])
            .arg(path);
        no_window(&mut command);
        let output = command.output().ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let seconds: f64 = text.trim().parse().ok()?;
        Some((seconds * 1_000.0).round() as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::model::LibraryTrack;
    use crate::test_support::{temp_database, wav_bytes};

    fn track() -> LibraryTrack {
        let mut track = LibraryTrack::new("yt:test", "Song: Title?", "The Artist", 2_000, "test");
        track.album = Some("Album".to_owned());
        track
    }

    #[test]
    fn filenames_are_sanitized() {
        assert_eq!(sanitize_filename("AC/DC: Live?"), "AC DC Live");
        assert_eq!(sanitize_filename("..."), "track");
        assert_eq!(sanitize_filename("  spaced   out "), "spaced out");
    }

    #[tokio::test]
    async fn downloads_transcode_embed_and_verify() {
        let dir = std::env::temp_dir().join(format!("infi-g-dl-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let source = dir.join("source.wav");
        std::fs::write(&source, wav_bytes(2.0, 48_000)).expect("wav");

        let db = temp_database().await;
        let service = DownloadService::new(db);
        let job = service
            .download(
                &DownloadRequest {
                    track: track(),
                    source: DownloadSource::File(source.clone()),
                    dest_dir: dir.clone(),
                    format: DownloadFormat::M4a,
                },
                1_700_000_000,
            )
            .await
            .expect("download");
        assert_eq!(job.status, DownloadStatus::Done, "error: {:?}", job.error_message);
        assert!(job.file_size > 0);
        let output = Path::new(&job.file_path);
        assert!(output.exists(), "output exists");
        let probed = service.probe_duration(output).expect("probe");
        assert!((probed - 2_000).abs() < 500, "probed {probed}ms");

        // Embedded title is readable back.
        let mut probe = Command::new("ffprobe");
        probe
            .args(["-v", "error", "-show_entries", "format_tags=title", "-of", "default=noprint_wrappers=1:nokey=1"])
            .arg(output);
        no_window(&mut probe);
        let shown = probe.output().expect("ffprobe");
        let text = String::from_utf8_lossy(&shown.stdout);
        assert!(text.contains("Song: Title?"), "tags: {text}");

        let jobs = service.list_jobs().await.expect("jobs");
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].status, DownloadStatus::Done);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn downloads_cover_flac_opus_and_ogg_formats() {
        let dir = std::env::temp_dir().join(format!("infi-g-dl-fmt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let source = dir.join("source.wav");
        std::fs::write(&source, wav_bytes(1.0, 48_000)).expect("wav");

        // 1x1 PNG cover via ffmpeg lavfi, served by the scripted server.
        let cover_png = dir.join("cover.png");
        let made = Command::new("ffmpeg")
            .args(["-y", "-f", "lavfi", "-i", "color=c=red:s=16x16", "-frames:v", "1"])
            .arg(&cover_png)
            .output()
            .expect("ffmpeg cover");
        assert!(made.status.success(), "cover generation");
        let cover_bytes = std::fs::read(&cover_png).expect("cover bytes");
        let server = crate::test_support::http::serve(cover_bytes, vec![crate::test_support::http::Step::Send { limit: None }]);
        let cover_url = server.url.trim_end_matches("/audio").to_owned();

        for format in [DownloadFormat::Flac, DownloadFormat::Opus, DownloadFormat::Ogg, DownloadFormat::Mp3] {
            let db = temp_database().await;
            let service = DownloadService::new(db);
            let mut track = track();
            track.artwork_250 = Some(cover_url.clone());
            let job = service
                .download(
                    &DownloadRequest {
                        track,
                        source: DownloadSource::File(source.clone()),
                        dest_dir: dir.clone(),
                        format,
                    },
                    1_700_000_000,
                )
                .await
                .expect("download");
            assert_eq!(job.status, DownloadStatus::Done, "{format:?}: {:?}", job.error_message);
            if !format.can_carry_cover() {
                continue;
            }
            // Cover picture embedded (mjpeg stream present).
            let mut probe = Command::new("ffprobe");
            probe
                .args(["-v", "error", "-show_entries", "stream=codec_name", "-of", "csv=p=0"])
                .arg(&job.file_path);
            no_window(&mut probe);
            let shown = probe.output().expect("ffprobe");
            let text = String::from_utf8_lossy(&shown.stdout);
            assert!(text.contains("mjpeg"), "{format:?} streams: {text}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_missing_source_fails_the_job_not_the_caller() {
        let dir = std::env::temp_dir().join(format!("infi-g-dl-test-{}-missing", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let db = temp_database().await;
        let service = DownloadService::new(db);
        let job = service
            .download(
                &DownloadRequest {
                    track: track(),
                    source: DownloadSource::File(dir.join("does-not-exist.wav")),
                    dest_dir: dir.clone(),
                    format: DownloadFormat::M4a,
                },
                1_700_000_000,
            )
            .await
            .expect("download call");
        assert_eq!(job.status, DownloadStatus::Failed);
        assert!(job.error_message.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn url_download_uses_riff_headers_and_bounded_ranges() {
        use crate::test_support::http::{serve, Step};

        let body: Vec<u8> = (0..600_000).map(|i| (i % 251) as u8).collect();
        let server = serve(body.clone(), vec![Step::Send { limit: None }]);
        let dir = std::env::temp_dir().join(format!("infi-g-dl-url-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let dest = dir.join("raw.bin");
        let service = DownloadService::new(temp_database().await);

        service
            .download_url(&server.url, &dest)
            .await
            .expect("ranged url download");

        assert_eq!(std::fs::read(&dest).expect("read"), body);
        let ranges = server.ranges.lock().expect("ranges").clone();
        assert_eq!(
            ranges,
            vec![
                server.served_range(0, 256 * 1024 - 1),
                server.served_range(256 * 1024, 512 * 1024 - 1),
                server.served_range(512 * 1024, 599_999),
            ]
        );
        let requests = server.requests.lock().expect("requests").clone();
        assert_eq!(requests.len(), 3);
        let lower = requests[0].to_ascii_lowercase();
        assert!(lower.contains(&format!(
            "user-agent: {}",
            crate::streaming::stream_user_agent(&server.url).to_ascii_lowercase()
        )), "{}", requests[0]);
        assert!(lower.contains("accept: */*"), "{}", requests[0]);
        assert!(lower.contains("accept-language: en-us,en;q=0.9"), "{}", requests[0]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn url_download_retries_403_with_query_range_and_no_range_header() {
        use crate::test_support::http::{serve, Step};

        let body: Vec<u8> = (0..4_096).map(|i| (i % 241) as u8).collect();
        let server = serve(
            body.clone(),
            vec![Step::Refuse(403), Step::Send { limit: None }],
        );
        let dir = std::env::temp_dir().join(format!("infi-g-dl-url-fallback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let dest = dir.join("raw.bin");
        let service = DownloadService::new(temp_database().await);

        service
            .download_url(&server.url, &dest)
            .await
            .expect("403 query-range fallback");

        assert_eq!(std::fs::read(&dest).expect("read"), body);
        let ranges = server.ranges.lock().expect("ranges").clone();
        assert_eq!(ranges, vec![server.served_range(0, 256 * 1024 - 1), String::new()]);
        let requests = server.requests.lock().expect("requests").clone();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].contains("range=0-262143"), "{}", requests[1]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn delete_job_removes_the_file_and_the_row() {
        let service = DownloadService::new(temp_database().await);
        let dir = std::env::temp_dir().join(format!("infi-g-dl-delete-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("Artist - Song.m4a");
        std::fs::write(&path, b"audio-bytes").expect("write");
        let job = DownloadJob {
            track_id: "yt:delete-me".to_owned(),
            file_path: path.to_string_lossy().into_owned(),
            file_size: 11,
            format: "m4a".to_owned(),
            bitrate: Some(256),
            status: DownloadStatus::Done,
            error_message: None,
            downloaded_at: 1,
            updated_at: 1,
        };
        service.upsert_job(&job).await.expect("upsert");
        assert!(service.delete_job("yt:delete-me").await.expect("delete"));
        assert!(!path.exists(), "the downloaded file must be removed");
        assert!(service.list_jobs().await.expect("list").is_empty());
        assert!(!service.delete_job("yt:delete-me").await.expect("second delete"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn url_download_surfaces_403_after_failed_fallback() {
        use crate::test_support::http::{serve, Step};

        let server = serve(vec![1u8; 256], vec![Step::Refuse(403), Step::Refuse(403)]);
        let dir = std::env::temp_dir().join(format!("infi-g-dl-url-403-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let dest = dir.join("raw.bin");
        let service = DownloadService::new(temp_database().await);

        let error = service
            .download_url(&server.url, &dest)
            .await
            .expect_err("still refused");
        assert_eq!(error, "source http 403");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
