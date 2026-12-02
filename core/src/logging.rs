//! Logging and crash capture.
//!
//! Spec: `10 Final Summary → Error Handling + Auto Log Saving`.
//!
//! Rules this module enforces:
//! - Every user-visible error is written automatically (no "Report bug" step).
//! - `errors.log` holds ERROR entries only, so it is short and shareable.
//! - `infi-g.log` rotates (1 MB × 5 on Android, 5 MB × 5 on Windows).
//! - A panic writes a dedicated `crash-<ts>.log` with a backtrace.
//!
//! Deliberately hand-rolled instead of `tracing-appender` so rotation size,
//! error mirroring and crash naming live in one place.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::panic;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

/// Log severity, lower is more important.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Error = 0,
    Warn = 1,
    Info = 2,
    Debug = 3,
    Trace = 4,
}

impl LogLevel {
    pub fn label(self) -> &'static str {
        match self {
            LogLevel::Error => "ERROR",
            LogLevel::Warn => "WARN",
            LogLevel::Info => "INFO",
            LogLevel::Debug => "DEBUG",
            LogLevel::Trace => "TRACE",
        }
    }

    /// Release default is `Warn`; debug builds default to `Trace`.
    pub fn default_level() -> Self {
        if cfg!(debug_assertions) {
            LogLevel::Trace
        } else {
            LogLevel::Warn
        }
    }

    fn as_u8(self) -> u8 {
        self as u8
    }

    fn from_u8(value: u8) -> Self {
        match value {
            0 => LogLevel::Error,
            1 => LogLevel::Warn,
            2 => LogLevel::Info,
            3 => LogLevel::Debug,
            _ => LogLevel::Trace,
        }
    }
}

/// File names are stable so the Export Logs screen can list them verbatim.
pub const MAIN_LOG: &str = "infi-g.log";
pub const ERROR_LOG: &str = "errors.log";

/// Rotating log writer. Cheap to clone behind an `Arc`; all methods take
/// `&self`.
pub struct LogWriter {
    log_dir: PathBuf,
    main_log: PathBuf,
    current_size: AtomicU64,
    max_size: u64,
    max_files: u32,
    level: AtomicU8,
}

impl LogWriter {
    /// Create the log directory and a writer with platform defaults.
    pub fn new(log_dir: impl Into<PathBuf>, is_android: bool) -> std::io::Result<Self> {
        Self::with_limits(
            log_dir,
            if is_android {
                1024 * 1024
            } else {
                5 * 1024 * 1024
            },
            5,
            LogLevel::default_level(),
        )
    }

    /// Explicit limits, used by tests.
    pub fn with_limits(
        log_dir: impl Into<PathBuf>,
        max_size: u64,
        max_files: u32,
        level: LogLevel,
    ) -> std::io::Result<Self> {
        let log_dir = log_dir.into();
        fs::create_dir_all(&log_dir)?;
        let main_log = log_dir.join(MAIN_LOG);
        let size = fs::metadata(&main_log).map(|m| m.len()).unwrap_or(0);

        Ok(Self {
            log_dir,
            main_log,
            current_size: AtomicU64::new(size),
            max_size,
            max_files,
            level: AtomicU8::new(level.as_u8()),
        })
    }

    pub fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    pub fn set_level(&self, level: LogLevel) {
        self.level.store(level.as_u8(), Ordering::Relaxed);
    }

    pub fn level(&self) -> LogLevel {
        LogLevel::from_u8(self.level.load(Ordering::Relaxed))
    }

    /// Append one entry. Silently drops entries below the current level, and
    /// swallows I/O errors: logging must never take the app down.
    pub fn write(&self, level: LogLevel, category: &str, message: &str) {
        if level.as_u8() > self.level.load(Ordering::Relaxed) {
            return;
        }
        self.append(&self.format(level, category, message));
    }

    /// Write an ERROR entry to both `infi-g.log` and `errors.log`.
    ///
    /// Every user-visible failure goes through here, which is what makes the
    /// export a real bug report.
    pub fn write_error(&self, category: &str, error: &str, backtrace: Option<&str>) {
        let mut line = self.format(LogLevel::Error, category, error);
        if let Some(trace) = backtrace {
            line.push_str("Backtrace:\n");
            line.push_str(trace);
            line.push('\n');
        }

        self.append(&line);
        self.append_to(&self.log_dir.join(ERROR_LOG), &line);
    }

    /// Every log file the Export Logs action should ship, newest first.
    pub fn all_files(&self) -> Vec<PathBuf> {
        let mut files = vec![self.main_log.clone()];
        for i in 1..self.max_files {
            let path = self.log_dir.join(format!("{MAIN_LOG}.{i}"));
            if path.exists() {
                files.push(path);
            }
        }

        let errors = self.log_dir.join(ERROR_LOG);
        if errors.exists() {
            files.push(errors);
        }

        if let Ok(entries) = fs::read_dir(&self.log_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("crash-") && name.ends_with(".log") {
                    files.push(entry.path());
                }
            }
        }

        files
    }

    /// Write a crash dump and mirror a one-line summary into the main log.
    pub fn write_crash(&self, kind: &str, detail: &str) -> Option<PathBuf> {
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
        let path = self.log_dir.join(format!("crash-{stamp}.log"));
        let body = format!(
            "{kind} at {}\n{detail}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f")
        );

        if fs::write(&path, &body).is_err() {
            return None;
        }

        self.append(&self.format(
            LogLevel::Error,
            "crash",
            &format!("{kind}: {detail}"),
        ));
        Some(path)
    }

    fn format(&self, level: LogLevel, category: &str, message: &str) -> String {
        let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        format!("[{stamp}] [{:<5}] [{category}] {message}\n", level.label())
    }

    fn append(&self, line: &str) {
        if self.current_size.load(Ordering::Relaxed) + line.len() as u64 > self.max_size {
            self.rotate();
        }
        if self.append_to(&self.main_log, line) {
            self.current_size
                .fetch_add(line.len() as u64, Ordering::Relaxed);
        }
    }

    fn append_to(&self, path: &Path, line: &str) -> bool {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(line.as_bytes()))
            .is_ok()
    }

    /// Shift `infi-g.log` → `.1` → `.2` … and drop the oldest.
    fn rotate(&self) {
        let oldest = self.log_dir.join(format!("{MAIN_LOG}.{}", self.max_files - 1));
        let _ = fs::remove_file(oldest);

        for i in (1..self.max_files - 1).rev() {
            let from = self.log_dir.join(format!("{MAIN_LOG}.{i}"));
            let to = self.log_dir.join(format!("{MAIN_LOG}.{}", i + 1));
            if from.exists() {
                let _ = fs::rename(from, to);
            }
        }

        let _ = fs::rename(&self.main_log, self.log_dir.join(format!("{MAIN_LOG}.1")));
        self.current_size.store(0, Ordering::Relaxed);
    }
}

/// Capture panics into a crash file. Call once, first thing in `main`.
///
/// Keeps the default hook so the process still aborts loudly in debug builds.
pub fn install_panic_hook(log_dir: impl Into<PathBuf>) {
    let log_dir = log_dir.into();
    let default_hook = panic::take_hook();

    panic::set_hook(Box::new(move |info| {
        let message = if let Some(text) = info.payload().downcast_ref::<&str>() {
            (*text).to_string()
        } else if let Some(text) = info.payload().downcast_ref::<String>() {
            text.clone()
        } else {
            "unknown panic payload".to_string()
        };

        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown location".to_string());

        let detail = format!(
            "Location: {location}\nMessage: {message}\nBacktrace:\n{}",
            std::backtrace::Backtrace::force_capture()
        );

        if let Ok(writer) = LogWriter::new(&log_dir, cfg!(target_os = "android")) {
            writer.write_crash("Panic", &detail);
        }

        default_hook(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = format!(
            "infi-g-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        );
        std::env::temp_dir().join(unique)
    }

    #[test]
    fn error_entries_land_in_both_files() {
        let dir = temp_dir("errors");
        let writer = LogWriter::with_limits(&dir, 1024 * 1024, 5, LogLevel::Trace).expect("writer");

        writer.write_error("streaming", "resolve failed", Some("at resolver.rs:12"));
        writer.write(LogLevel::Info, "playback", "playing");

        let main = fs::read_to_string(dir.join(MAIN_LOG)).expect("main log");
        let errors = fs::read_to_string(dir.join(ERROR_LOG)).expect("error log");

        assert!(main.contains("playing"));
        assert!(errors.contains("resolve failed"));
        assert!(errors.contains("resolver.rs:12"));
        assert!(!errors.contains("playing"));
        assert_eq!(writer.all_files().len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotates_at_the_size_limit() {
        let dir = temp_dir("rotate");
        // Every formatted line is >= 40 bytes, so 200 bytes rotates often.
        let writer = LogWriter::with_limits(&dir, 200, 3, LogLevel::Trace).expect("writer");

        for i in 0..24 {
            writer.write(LogLevel::Info, "test", &format!("entry {i}"));
        }

        assert!(dir.join(MAIN_LOG).exists());
        assert!(dir.join(format!("{MAIN_LOG}.1")).exists());
        // max_files = 3 means .1 and .2 only.
        assert!(!dir.join(format!("{MAIN_LOG}.3")).exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn level_filter_suppresses_noise() {
        let dir = temp_dir("level");
        let writer = LogWriter::with_limits(&dir, 1024 * 1024, 5, LogLevel::Warn).expect("writer");

        writer.write(LogLevel::Info, "noise", "should not appear");
        writer.write(LogLevel::Error, "real", "should appear");

        let main = fs::read_to_string(dir.join(MAIN_LOG)).expect("main log");
        assert!(!main.contains("should not appear"));
        assert!(main.contains("should appear"));

        let _ = fs::remove_dir_all(&dir);
    }
}
