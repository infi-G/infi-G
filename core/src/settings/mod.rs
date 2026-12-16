//! Settings model, log export, crash-report data (DECISION #31, B6.3).
//!
//! Typed keys over the existing `settings` table: unknown keys are
//! preserved untouched. Log export is a minimal in-tree stored-ZIP
//! writer (no zip crate). The crash report is plain data plus a JSON
//! file — the dialog itself is UI (M7) and does not exist yet.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::db::Database;
use crate::error::{AppError, ErrorSource};

/// Audio quality preference (mirrors the quality tiers' max sizes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioQuality {
    Low,
    Medium,
    #[default]
    High,
    Ultra,
}

impl AudioQuality {
    pub fn as_str(self) -> &'static str {
        match self {
            AudioQuality::Low => "low",
            AudioQuality::Medium => "medium",
            AudioQuality::High => "high",
            AudioQuality::Ultra => "ultra",
        }
    }

    pub fn from_str_name(name: &str) -> Self {
        match name {
            "low" => AudioQuality::Low,
            "medium" => AudioQuality::Medium,
            "ultra" => AudioQuality::Ultra,
            _ => AudioQuality::High,
        }
    }
}

/// The settings tree (B6.3): quality, online lookups, downloads,
/// scrobbling and crash reports. Secrets are not settings: no token
/// or password is ever stored here (see `library::imports`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub audio_quality: AudioQuality,
    /// Lyrics fan-out enabled (the #29 privacy switch).
    pub online_lyrics: bool,
    /// Metadata chain enabled (the #29 privacy switch).
    pub online_metadata: bool,
    pub download_format: String,
    pub download_dir: Option<String>,
    pub scrobble_enabled: bool,
    pub crash_reports_enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            audio_quality: AudioQuality::High,
            online_lyrics: true,
            online_metadata: true,
            download_format: "m4a".to_owned(),
            download_dir: None,
            scrobble_enabled: true,
            crash_reports_enabled: true,
        }
    }
}

fn storage_error(context: &str, error: sqlx::Error) -> AppError {
    AppError::permanent(ErrorSource::Storage, format!("{context}: {error}"), None)
}

fn parse_bool(value: Option<String>, default: bool) -> bool {
    match value.as_deref() {
        Some("true") | Some("1") => true,
        Some("false") | Some("0") => false,
        _ => default,
    }
}

/// Load settings with defaults for anything unset or unparseable.
/// Never writes (a read must not create rows).
pub async fn load_settings(db: &Database) -> Result<Settings, AppError> {
    let rows = sqlx::query("SELECT key, value FROM settings")
        .fetch_all(db.reader())
        .await
        .map_err(|error| storage_error("settings read failed", error))?;
    let get = |key: &str| -> Option<String> {
        rows.iter()
            .find(|row| row.get::<String, _>("key") == key)
            .map(|row| row.get::<String, _>("value"))
    };
    let defaults = Settings::default();
    Ok(Settings {
        audio_quality: get("audio_quality")
            .map(|value| AudioQuality::from_str_name(&value))
            .unwrap_or(defaults.audio_quality),
        online_lyrics: parse_bool(get("online_lyrics"), defaults.online_lyrics),
        online_metadata: parse_bool(get("online_metadata"), defaults.online_metadata),
        download_format: get("download_format")
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(defaults.download_format),
        download_dir: get("download_dir").filter(|value| !value.trim().is_empty()),
        scrobble_enabled: parse_bool(get("scrobble_enabled"), defaults.scrobble_enabled),
        crash_reports_enabled: parse_bool(
            get("crash_reports_enabled"),
            defaults.crash_reports_enabled,
        ),
    })
}

/// Persist the typed settings (unknown keys in the table are kept).
pub async fn save_settings(db: &Database, settings: &Settings) -> Result<(), AppError> {
    let entries: Vec<(&str, String)> = vec![
        ("audio_quality", settings.audio_quality.as_str().to_owned()),
        ("online_lyrics", settings.online_lyrics.to_string()),
        ("online_metadata", settings.online_metadata.to_string()),
        ("download_format", settings.download_format.clone()),
        ("scrobble_enabled", settings.scrobble_enabled.to_string()),
        ("crash_reports_enabled", settings.crash_reports_enabled.to_string()),
    ];
    let mut tx = db
        .writer()
        .begin()
        .await
        .map_err(|error| storage_error("settings write begin failed", error))?;
    for (key, value) in &entries {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&mut *tx)
        .await
        .map_err(|error| storage_error("settings write failed", error))?;
    }
    match &settings.download_dir {
        Some(dir) => {
            sqlx::query(
                "INSERT INTO settings (key, value) VALUES ('download_dir', ?1) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )
            .bind(dir)
            .execute(&mut *tx)
            .await
            .map_err(|error| storage_error("settings write failed", error))?;
        }
        None => {
            sqlx::query("DELETE FROM settings WHERE key = 'download_dir'")
                .execute(&mut *tx)
                .await
                .map_err(|error| storage_error("settings write failed", error))?;
        }
    }
    tx.commit()
        .await
        .map_err(|error| storage_error("settings write commit failed", error))?;
    Ok(())
}

// ---------------------------------------------------------------------
// Log export: minimal stored-ZIP writer (no new crate).

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (index, entry) in table.iter_mut().enumerate() {
        let mut crc = index as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xedb88320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
        *entry = crc;
    }
    let mut crc: u32 = 0xffff_ffff;
    for byte in data {
        crc = table[((crc ^ u32::from(*byte)) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffff_ffff
}

fn dos_datetime(unix_secs: i64) -> (u16, u16) {
    let Some(moment) = chrono::DateTime::from_timestamp(unix_secs, 0) else {
        return (0, 0x21); // 1980-01-01
    };
    use chrono::{Datelike, Timelike};
    let date = ((moment.year() as u16).saturating_sub(1980) & 0x7f) << 9
        | ((moment.month() as u16) & 0x0f) << 5
        | (moment.day() as u16 & 0x1f);
    let time = ((moment.hour() as u16) & 0x1f) << 11
        | ((moment.minute() as u16) & 0x3f) << 5
        | (((moment.second() as u16) / 2) & 0x1f);
    (time, date)
}

/// Export every `*.log` file in `log_dir` into a stored ZIP at
/// `dest_zip`. Returns the number of files included.
pub fn export_logs(log_dir: &Path, dest_zip: &Path, now_unix_secs: i64) -> Result<usize, AppError> {
    let mut files: Vec<PathBuf> = Vec::new();
    if log_dir.is_dir() {
        for entry in std::fs::read_dir(log_dir).map_err(|error| {
            AppError::transient(ErrorSource::Storage, format!("log dir read failed: {error}"))
        })? {
            let entry = entry.map_err(|error| {
                AppError::transient(ErrorSource::Storage, format!("log dir entry failed: {error}"))
            })?;
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "log") {
                files.push(path);
            }
        }
    }
    files.sort();

    if let Some(parent) = dest_zip.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            AppError::transient(ErrorSource::Storage, format!("export dir failed: {error}"))
        })?;
    }
    let mut out: Vec<u8> = Vec::new();
    let (dos_time, dos_date) = dos_datetime(now_unix_secs);
    struct Central {
        name: Vec<u8>,
        crc: u32,
        size: u32,
        offset: u32,
    }
    let mut central: Vec<Central> = Vec::new();
    for path in &files {
        let data = std::fs::read(path).map_err(|error| {
            AppError::transient(ErrorSource::Storage, format!("log read failed: {error}"))
        })?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "log".to_owned());
        let name_bytes = name.as_bytes().to_vec();
        let crc = crc32(&data);
        let offset = out.len() as u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&dos_time.to_le_bytes());
        out.extend_from_slice(&dos_date.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(&name_bytes);
        out.extend_from_slice(&data);
        central.push(Central {
            name: name_bytes,
            crc,
            size: data.len() as u32,
            offset,
        });
    }
    let central_start = out.len() as u32;
    for entry in &central {
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version made by
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&dos_time.to_le_bytes());
        out.extend_from_slice(&dos_date.to_le_bytes());
        out.extend_from_slice(&entry.crc.to_le_bytes());
        out.extend_from_slice(&entry.size.to_le_bytes());
        out.extend_from_slice(&entry.size.to_le_bytes());
        out.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(&0u16.to_le_bytes()); // comment
        out.extend_from_slice(&0u16.to_le_bytes()); // disk
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&entry.offset.to_le_bytes());
        out.extend_from_slice(&entry.name);
    }
    let central_size = (out.len() as u32) - central_start;
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(central.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    let mut file = std::fs::File::create(dest_zip).map_err(|error| {
        AppError::transient(ErrorSource::Storage, format!("export write failed: {error}"))
    })?;
    file.write_all(&out).map_err(|error| {
        AppError::transient(ErrorSource::Storage, format!("export write failed: {error}"))
    })?;
    Ok(central.len())
}

// ---------------------------------------------------------------------
// Crash-report data model (the dialog itself is M7 UI).

/// Plain-data crash report: what the future dialog shows/sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrashReport {
    pub app_version: String,
    pub occurred_at: i64,
    pub os: String,
    pub message: String,
    pub backtrace: Option<String>,
    /// Tail lines of the recent logs, oldest first.
    pub recent_log_lines: Vec<String>,
}

/// Build a report from a panic message and the tail of the log files.
#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
pub fn build_crash_report(
    message: &str,
    backtrace: Option<String>,
    log_dir: &Path,
    occurred_at: i64,
) -> CrashReport {
    let mut lines: Vec<String> = Vec::new();
    for name in ["infi-g.log", "errors.log"] {
        let path = log_dir.join(name);
        if let Ok(text) = std::fs::read_to_string(&path) {
            lines.extend(text.lines().map(str::to_owned));
        }
    }
    let tail: Vec<String> = lines.iter().skip(lines.len().saturating_sub(50)).cloned().collect();
    CrashReport {
        app_version: crate::APP_VERSION.to_owned(),
        occurred_at,
        os: std::env::consts::OS.to_owned(),
        message: message.to_owned(),
        backtrace,
        recent_log_lines: tail,
    }
}

/// Write the report as JSON under `dir`; returns the file path.
#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
pub fn write_crash_report(dir: &Path, report: &CrashReport) -> Result<PathBuf, AppError> {
    std::fs::create_dir_all(dir).map_err(|error| {
        AppError::transient(ErrorSource::Storage, format!("crash dir failed: {error}"))
    })?;
    let path = dir.join(format!("crash-{}.json", report.occurred_at));
    let json = serde_json::to_string_pretty(report).map_err(|error| {
        AppError::permanent(ErrorSource::Storage, format!("crash serialise failed: {error}"), None)
    })?;
    std::fs::write(&path, json).map_err(|error| {
        AppError::transient(ErrorSource::Storage, format!("crash write failed: {error}"))
    })?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_database;

    #[tokio::test]
    async fn settings_round_trip_with_defaults_and_unknown_keys_kept() {
        let db = temp_database().await;
        // Fresh DB: all defaults, and loading creates no rows.
        let loaded = load_settings(&db).await.expect("load");
        assert_eq!(loaded, Settings::default());
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settings")
            .fetch_one(db.reader()).await.expect("count");
        assert_eq!(count, 0);

        // An unknown key survives a save.
        sqlx::query("INSERT INTO settings (key, value) VALUES ('future_key', 'keep me')")
            .execute(db.writer()).await.expect("seed");

        let custom = Settings {
            audio_quality: AudioQuality::Ultra,
            online_lyrics: false,
            online_metadata: true,
            download_format: "mp3".to_owned(),
            download_dir: Some("C:\\Music".to_owned()),
            scrobble_enabled: false,
            crash_reports_enabled: true,
        };
        save_settings(&db, &custom).await.expect("save");
        let loaded = load_settings(&db).await.expect("load");
        assert_eq!(loaded, custom);
        let kept: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'future_key'")
            .fetch_optional(db.reader()).await.expect("read");
        assert_eq!(kept.as_deref(), Some("keep me"));

        // Clearing the download dir removes only its key.
        let mut cleared = custom.clone();
        cleared.download_dir = None;
        save_settings(&db, &cleared).await.expect("save");
        assert_eq!(load_settings(&db).await.expect("load"), cleared);
    }

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn log_export_writes_a_readable_zip() {
        let dir = std::env::temp_dir().join(format!("infi-g-export-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("infi-g.log"), b"one line\n").expect("log1");
        std::fs::write(dir.join("errors.log"), b"bad thing\n").expect("log2");
        std::fs::write(dir.join("ignored.txt"), b"not a log").expect("txt");

        let dest = dir.join("logs.zip");
        let count = export_logs(&dir, &dest, 1_700_000_000).expect("export");
        assert_eq!(count, 2);

        let bytes = std::fs::read(&dest).expect("zip bytes");
        // Local header for the first entry, stored payload present.
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        let window: &[u8] = &bytes;
        assert!(window.windows(10).any(|w| w == b"infi-g.log"), "central/local name present");
        assert!(window.windows(10).any(|w| w == b"errors.log"), "second log present");
        assert!(window.windows(9).any(|w| w == b"one line\n"), "payload stored");
        assert!(!window.windows(9).any(|w| w == b"not a log"), "non-log excluded");
        // End-of-central-directory record terminates the file.
        assert_eq!(&bytes[bytes.len() - 22..bytes.len() - 18], b"PK\x05\x06");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_report_model_captures_the_log_tail() {
        let dir = std::env::temp_dir().join(format!("infi-g-crash-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("infi-g.log"), "a\nb\nc\n").expect("log");
        let report = build_crash_report("boom", Some("bt".to_owned()), &dir, 1_700_000_000);
        assert_eq!(report.recent_log_lines, vec!["a".to_owned(), "b".to_owned(), "c".to_owned()]);
        let path = write_crash_report(&dir, &report).expect("write");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("\"boom\""), "{text}");
        assert!(text.contains("crash-1700000000.json") || path.ends_with("crash-1700000000.json"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
