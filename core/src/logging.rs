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
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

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

    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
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

#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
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
#[allow(dead_code)] // wired by Core::open outside test builds; dead only in the lib-test target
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

/// Capacity of the tracing hand-off channel (DECISION #26): bounded so a
/// flooding caller drops events (counted) instead of blocking or growing
/// memory without bound.
pub const TRACING_CHANNEL_CAPACITY: usize = 1024;

static TRACING_INSTALLED: AtomicBool = AtomicBool::new(false);
static GLOBAL_INFLIGHT: std::sync::OnceLock<Arc<AtomicU64>> = std::sync::OnceLock::new();

/// Install the global `tracing` subscriber that forwards events into
/// `writer` through a bounded channel and one writer thread (DECISION
/// #26). Returns `true` when this call installed it; a second call is a
/// no-op returning `false`. Never panics.
///
/// The level parameter is the verbosity ceiling for this crate's own
/// targets; foreign targets are capped at WARN. `writer`'s own level is
/// set to match so admitted events are not filtered a second time.
pub fn install_tracing(writer: Arc<LogWriter>, level: LogLevel) -> bool {
    if TRACING_INSTALLED.swap(true, Ordering::SeqCst) {
        return false;
    }
    writer.set_level(level);
    let subscriber = TracingSubscriber::new(writer, level);
    let _ = GLOBAL_INFLIGHT.set(Arc::clone(&subscriber.inflight));
    match tracing::subscriber::set_global_default(subscriber) {
        Ok(()) => true,
        Err(_) => {
            TRACING_INSTALLED.store(false, Ordering::SeqCst);
            false
        }
    }
}

/// One rendered event waiting for the writer thread.
/// Wait (boundedly) until the global tracing writer thread has written
/// every queued event. For examples and shutdown paths: process exit does
/// not wait for the writer thread, so a final flush keeps the last lines.
/// A no-op when no global subscriber was installed.
pub fn flush_tracing(timeout: std::time::Duration) {
    let Some(inflight) = GLOBAL_INFLIGHT.get() else {
        return;
    };
    let deadline = std::time::Instant::now() + timeout;
    while inflight.load(Ordering::Relaxed) > 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

struct QueuedEvent {
    level: LogLevel,
    category: String,
    message: String,
}

/// Minimal event-only `tracing` subscriber (DECISION #26): no spans, no
/// new dependency — only the `tracing` crate's public `Subscriber` trait.
/// Events are rendered and handed to the writer thread over a bounded
/// channel with a non-blocking send, so callers (including the audio
/// error callback) never perform I/O or block on a full channel.
pub struct TracingSubscriber {
    sender: SyncSender<QueuedEvent>,
    dropped: Arc<AtomicU64>,
    inflight: Arc<AtomicU64>,
    level: LogLevel,
    /// Receiver parked here only when no writer thread was started
    /// (`start_writer = false`, tests); the writer thread owns it otherwise.
    #[allow(dead_code)]
    receiver: Option<Mutex<Option<Receiver<QueuedEvent>>>>,
}

impl TracingSubscriber {
    pub fn new(writer: Arc<LogWriter>, level: LogLevel) -> Self {
        Self::with_channel(writer, level, TRACING_CHANNEL_CAPACITY, true)
    }

    fn with_channel(
        writer: Arc<LogWriter>,
        level: LogLevel,
        capacity: usize,
        start_writer: bool,
    ) -> Self {
        let (sender, receiver) = sync_channel(capacity);
        let dropped = Arc::new(AtomicU64::new(0));
        let inflight = Arc::new(AtomicU64::new(0));
        let parked = if start_writer {
            let counter = Arc::clone(&dropped);
            let pending = Arc::clone(&inflight);
            // If the OS refuses the thread, the receiver drops with the
            // closure and later events count as dropped — logging never
            // panics the caller.
            let _ = std::thread::Builder::new()
                .name("infi-g-log-writer".to_owned())
                .spawn(move || writer_loop(&writer, receiver, &counter, &pending));
            None
        } else {
            Some(Mutex::new(Some(receiver)))
        };
        Self {
            sender,
            dropped,
            inflight,
            level,
            receiver: parked,
        }
    }

    #[cfg(test)]
    fn dropped_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.dropped)
    }
}

fn writer_loop(
    writer: &LogWriter,
    receiver: Receiver<QueuedEvent>,
    dropped: &AtomicU64,
    inflight: &AtomicU64,
) {
    for event in receiver {
        report_dropped(writer, dropped);
        write_queued(writer, &event);
        inflight.fetch_sub(1, Ordering::Relaxed);
    }
    // Channel closed: flush the final drop report, if any.
    report_dropped(writer, dropped);
}

fn report_dropped(writer: &LogWriter, dropped: &AtomicU64) {
    let count = dropped.swap(0, Ordering::Relaxed);
    if count > 0 {
        writer.write(
            LogLevel::Warn,
            "logging",
            &format!("dropped {count} tracing event(s): channel full"),
        );
    }
}

fn write_queued(writer: &LogWriter, event: &QueuedEvent) {
    match event.level {
        LogLevel::Error => writer.write_error(&event.category, &event.message, None),
        LogLevel::Warn => {
            writer.write(LogLevel::Warn, &event.category, &event.message);
            let line = writer.format(LogLevel::Warn, &event.category, &event.message);
            writer.append_to(&writer.log_dir.join(ERROR_LOG), &line);
        }
        level => writer.write(level, &event.category, &event.message),
    }
}

/// A target is one of this project's when it lives under `infi_g_core::`
/// or carries no path at all: explicit targets (`playback`, `health`) are
/// project conventions, while foreign crates name module paths with `::`.
fn own_target(target: &str) -> bool {
    !target.contains("::") || target.starts_with("infi_g_core::")
}

/// `infi_g_core::playback::engine` → `playback`; an explicit target with
/// no path separator (`playback`, `health`) is used as-is; a foreign
/// target (`reqwest::async_impl::client`) maps to its crate name.
fn tracing_category(target: &str) -> String {
    if let Some(rest) = target.strip_prefix("infi_g_core::") {
        rest.split("::").next().unwrap_or("infi_g_core").to_owned()
    } else if target.contains("::") {
        target.split("::").next().unwrap_or(target).to_owned()
    } else {
        target.to_owned()
    }
}

fn tracing_level(level: tracing::Level) -> LogLevel {
    match level {
        tracing::Level::ERROR => LogLevel::Error,
        tracing::Level::WARN => LogLevel::Warn,
        tracing::Level::INFO => LogLevel::Info,
        tracing::Level::DEBUG => LogLevel::Debug,
        tracing::Level::TRACE => LogLevel::Trace,
    }
}

/// Renders event fields: the `message` field becomes the line body, every
/// other field appends as `key=value`. Never panics on any field type;
/// unknown types use their debug form.
#[derive(Default)]
struct RenderVisitor {
    message: Option<String>,
    fields: Vec<(String, String)>,
}

impl RenderVisitor {
    fn push(&mut self, field: &tracing::field::Field, value: String) {
        if field.name() == "message" {
            self.message = Some(value);
        } else {
            self.fields.push((field.name().to_owned(), value));
        }
    }

    fn render(self, fallback_name: &str) -> String {
        let mut line = self
            .message
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| fallback_name.to_owned());
        for (key, value) in &self.fields {
            line.push_str(&format!(" {key}={value}"));
        }
        line
    }
}

impl tracing::field::Visit for RenderVisitor {
    fn record_i64(&mut self, field: &tracing::field::Field, value: i64) {
        self.push(field, value.to_string());
    }

    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        self.push(field, value.to_string());
    }

    fn record_i128(&mut self, field: &tracing::field::Field, value: i128) {
        self.push(field, value.to_string());
    }

    fn record_u128(&mut self, field: &tracing::field::Field, value: u128) {
        self.push(field, value.to_string());
    }

    fn record_f64(&mut self, field: &tracing::field::Field, value: f64) {
        self.push(field, value.to_string());
    }

    fn record_bool(&mut self, field: &tracing::field::Field, value: bool) {
        self.push(field, value.to_string());
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.push(field, value.to_owned());
    }

    fn record_bytes(&mut self, field: &tracing::field::Field, value: &[u8]) {
        self.push(field, String::from_utf8_lossy(value).into_owned());
    }

    fn record_error(
        &mut self,
        field: &tracing::field::Field,
        value: &(dyn std::error::Error + 'static),
    ) {
        self.push(field, value.to_string());
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.push(field, format!("{value:?}"));
    }
}

impl tracing::Subscriber for TracingSubscriber {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        if metadata.is_span() {
            return false;
        }
        let level = tracing_level(*metadata.level());
        if own_target(metadata.target()) {
            level.as_u8() <= self.level.as_u8()
        } else {
            level.as_u8() <= LogLevel::Warn.as_u8()
        }
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        // Spans are disabled by `enabled`; unreachable in normal use.
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let metadata = event.metadata();
        if !self.enabled(metadata) {
            return;
        }
        let mut visitor = RenderVisitor::default();
        event.record(&mut visitor);
        let queued = QueuedEvent {
            level: tracing_level(*metadata.level()),
            category: tracing_category(metadata.target()),
            message: visitor.render(metadata.name()),
        };
        self.inflight.fetch_add(1, Ordering::Relaxed);
        match self.sender.try_send(queued) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                self.inflight.fetch_sub(1, Ordering::Relaxed);
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}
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

    fn wait_for_contents(path: &Path, needle: &str) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if fs::read_to_string(path).is_ok_and(|text| text.contains(needle)) {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn scoped_writer(tag: &str) -> (Arc<LogWriter>, PathBuf) {
        let dir = temp_dir(tag);
        let writer = Arc::new(
            LogWriter::with_limits(&dir, 1024 * 1024, 5, LogLevel::Trace).expect("writer"),
        );
        (writer, dir)
    }

    #[test]
    fn tracing_levels_and_categories_map() {
        let (writer, dir) = scoped_writer("tracing-map");
        let subscriber = TracingSubscriber::new(writer, LogLevel::Info);

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "infi_g_core::playback::engine", "loaded in {} ms", 42);
            tracing::warn!(target: "playback", "explicit target warn");
            tracing::info!(target: "playback", "explicit target info");
            tracing::info!(target: "some_dep::thing", "foreign info");
            tracing::warn!(target: "some_dep::thing", "foreign warn");
            tracing::debug!(target: "infi_g_core::playback", "debug dropped");
            tracing::error!(target: "health", "health error");
        });

        let main = dir.join(MAIN_LOG);
        assert!(wait_for_contents(&main, "loaded in 42 ms"), "own INFO lands");
        assert!(wait_for_contents(&main, "[playback] explicit target warn"));
        assert!(wait_for_contents(&main, "[playback] explicit target info"));
        assert!(wait_for_contents(&main, "[some_dep] foreign warn"));
        assert!(wait_for_contents(&main, "[health] health error"));
        let text = fs::read_to_string(&main).expect("main log");
        assert!(!text.contains("foreign info"), "foreign INFO is below WARN cap");
        assert!(!text.contains("debug dropped"), "DEBUG dropped at INFO level");

        let errors = fs::read_to_string(dir.join(ERROR_LOG)).expect("error log");
        assert!(errors.contains("[health] health error"), "ERROR mirrors");
        assert!(errors.contains("[playback] explicit target warn"), "WARN mirrors per DECISION #26");
        assert!(!errors.contains("loaded in"), "INFO stays out of errors.log");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tracing_fields_render_after_the_message() {
        let (writer, dir) = scoped_writer("tracing-fields");
        let subscriber = TracingSubscriber::new(writer, LogLevel::Info);

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                target: "infi_g_core::streaming::ytdlp",
                path = %"C:\\tools\\yt-dlp.exe",
                version = "2026.08.19",
                ids = ?vec![1, 2],
                "yt-dlp found"
            );
        });

        let main = dir.join(MAIN_LOG);
        assert!(
            wait_for_contents(&main, "yt-dlp found path=C:\\tools\\yt-dlp.exe version=2026.08.19 ids=[1, 2]"),
            "fields append as key=value, unknown types debug-rendered"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_channel_drops_without_blocking() {
        let (writer, dir) = scoped_writer("tracing-full");
        // Capacity 1 and no writer thread: deterministic fill.
        let subscriber =
            TracingSubscriber::with_channel(writer, LogLevel::Info, 1, false);
        let dropped = subscriber.dropped_counter();

        let started = std::time::Instant::now();
        tracing::subscriber::with_default(subscriber, || {
            for i in 0..4 {
                tracing::warn!(target: "playback", "event {i}");
            }
        });
        let elapsed = started.elapsed();

        assert!(
            elapsed < std::time::Duration::from_secs(1),
            "producers must not block on a full channel (took {elapsed:?})"
        );
        assert_eq!(
            dropped.load(Ordering::Relaxed),
            3,
            "one queued, three dropped and counted"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failing_writer_is_swallowed() {
        let (writer, dir) = scoped_writer("tracing-failing");
        let _ = fs::remove_dir_all(&dir);
        let subscriber = TracingSubscriber::new(writer, LogLevel::Info);

        // Must simply return: the writer thread swallows I/O failures.
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "playback", "nowhere to write");
            tracing::error!(target: "playback", "also nowhere");
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    #[test]
    fn double_installation_is_a_noop() {
        let (writer, dir) = scoped_writer("tracing-install");
        let other = scoped_writer("tracing-install-other").0;

        assert!(install_tracing(writer, LogLevel::Info));
        assert!(
            !install_tracing(other, LogLevel::Info),
            "second installation reports the no-op"
        );
        // Deliberately leaked: the global subscriber (and its writer
        // thread) lives for the rest of this test process by design.
        let _ = &dir;
    }
}
