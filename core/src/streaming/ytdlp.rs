//! `yt-dlp` as the optional last-resort [`StreamSource`] (DECISION #15).
//!
//! The tool is **not bundled, not downloaded and not updated** by the app. It is
//! discovered once per session, in this order:
//!
//! 1. the path in `INFI_G_YTDLP`;
//! 2. `tools\yt-dlp.exe` next to the executable;
//! 3. `yt-dlp.exe` on `PATH`.
//!
//! When none is found the source is simply not added to the chain: it is not
//! counted in `all N sources failed`, and one info line is logged. The tool is
//! invoked directly with separate arguments — never through a shell — under a
//! hard deadline, with a 1 MiB stdout cap, and its output is treated as
//! untrusted: the URL must be `https` on `.googlevideo.com`, and every
//! unrecognised failure is Transient.
//!
//! The classification table matches yt-dlp's message text, which is the same
//! kind of debt as the `innertube-rs` message match (ARCHITECTURE §11).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{NaiveDate, Utc};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::time::timeout;

use crate::error::{AppError, ErrorSource};
use crate::streaming::resolve::{BoxFuture, Client, StreamSource};

/// Hard deadline for one extraction. A tool that hangs must not hang the chain.
pub const DEADLINE: Duration = Duration::from_secs(15);

/// Deadline for the one-off `--version` probe at discovery. The Windows build
/// is a PyInstaller one-file executable that unpacks itself on the first start;
/// on a cold run that alone took over five seconds here, which silently lost
/// the version and the 60-day warning. Same bound as an extraction.
const VERSION_DEADLINE: Duration = Duration::from_secs(15);

/// Output caps. Anything larger is a broken or hostile tool.
pub const MAX_STDOUT: usize = 1024 * 1024;
const MAX_STDERR: usize = 64 * 1024;
const MAX_VERSION: usize = 4096;

/// Windows `CREATE_NO_WINDOW`: the sidecar must not flash a console.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Audio only, AAC/MP4 preferred, then Opus/WebM, then whatever audio exists.
pub const FORMAT: &str = "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio";

/// The exact argument list, recorded in `docs/API_DECISIONS.md` and pinned by a
/// test. `--` ends option parsing so a malformed id can never become a flag.
pub const ARGS: [&str; 7] = [
    "--ignore-config",
    "--no-playlist",
    "--no-progress",
    "-f",
    FORMAT,
    "-j",
    "--",
];

/// Age after which the discovery log warns that the tool is stale.
const STALE_AFTER_DAYS: i64 = 60;

/// The optional `yt-dlp` sidecar.
pub struct YtDlpSource {
    program: PathBuf,
    /// Test-only: lets a fake script stand in for the executable. Production
    /// discovery leaves this empty and invokes the tool directly.
    prefix_args: Vec<String>,
    deadline: Duration,
    /// The `--version` string read at discovery, for the health report
    /// (DECISION #19). `None` when the tool did not answer.
    version: Option<String>,
    /// Whether the last timed-out call's tree-kill helper finished within
    /// `KILL_TREE_LIMIT` (DECISION #25). Observable by tests in this module
    /// only; never part of the public facade, and recording it changes no
    /// behaviour (bound and direct kill are unchanged).
    kill_outcome: Arc<Mutex<Option<bool>>>,
}

impl YtDlpSource {
    /// Discover the tool and log its version. `None` means the source is skipped.
    pub async fn discover() -> Option<Self> {
        let program = discover_program(
            std::env::var_os("INFI_G_YTDLP").map(PathBuf::from),
            std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_path_buf)),
            std::env::var_os("PATH").as_deref(),
        );

        let Some(program) = program else {
            tracing::info!(
                "yt-dlp not found (INFI_G_YTDLP, tools\\yt-dlp.exe, PATH); \
                 the last-resort source is skipped"
            );
            return None;
        };

        let source = Self {
            program,
            prefix_args: Vec::new(),
            deadline: DEADLINE,
            version: None,
            kill_outcome: Arc::new(Mutex::new(None)),
        };
        let read = source.read_version().await;
        match &read {
            Ok(version) => log_version(&source.program, version),
            Err(error) => tracing::warn!(
                path = %source.program.display(),
                "yt-dlp --version failed: {error}"
            ),
        }
        Some(Self {
            version: read.ok(),
            ..source
        })
    }

    /// The exact argument list, for the documentation test.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn args() -> Vec<String> {
        ARGS.iter().map(|arg| (*arg).to_owned()).collect()
    }

    /// The `--version` string read at discovery, for the health report.
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    /// Test-visible record of the last tree-kill helper outcome: `Some(true)`
    /// finished within `KILL_TREE_LIMIT`, `Some(false)` hit the bound
    /// (DECISION #25). Not part of the public facade.
    #[cfg(test)]
    fn last_kill_finished(&self) -> Option<bool> {
        *self
            .kill_outcome
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The `--version` string, or the failure that prevented reading it.
    async fn read_version(&self) -> Result<String, AppError> {
        let mut command = self.command();
        command.args(["--ignore-config", "--version"]);
        let output = run_with_deadline(command, VERSION_DEADLINE, MAX_VERSION, None).await?;
        Ok(String::from_utf8_lossy(&output).trim().to_owned())
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(&self.prefix_args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }

    /// One extraction. Returns stdout only on a zero exit and a plausible URL.
    async fn extract(&self, track_id: &str) -> Result<String, AppError> {
        if !valid_video_id(track_id) {
            return Err(AppError::permanent(
                ErrorSource::Streaming,
                format!("invalid video id for yt-dlp: {track_id:?}"),
                None,
            ));
        }

        let mut command = self.command();
        command
            .args(ARGS)
            .arg(format!("https://www.youtube.com/watch?v={track_id}"));
        let stdout =
            run_with_deadline(command, self.deadline, MAX_STDOUT, Some(&self.kill_outcome)).await?;
        parse_output(&stdout)
    }

    #[cfg(test)]
    fn from_program(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            prefix_args: Vec::new(),
            deadline: DEADLINE,
            version: None,
            kill_outcome: Arc::new(Mutex::new(None)),
        }
    }

    #[cfg(test)]
    fn with_prefix_args(mut self, prefix: Vec<String>) -> Self {
        self.prefix_args = prefix;
        self
    }
}

impl StreamSource for YtDlpSource {
    fn client(&self) -> Client {
        Client::YtDlp
    }

    fn resolve<'a>(&'a self, track_id: &'a str) -> BoxFuture<'a, Result<String, AppError>> {
        Box::pin(async move { self.extract(track_id).await })
    }
}

/// Spawn, read capped output, wait, and kill on deadline. A missing executable
/// is a Transient spawn failure, never a panic.
async fn run_with_deadline(
    mut command: Command,
    deadline: Duration,
    stdout_cap: usize,
    kill_outcome: Option<&Arc<Mutex<Option<bool>>>>,
) -> Result<Vec<u8>, AppError> {
    let mut child = command.spawn().map_err(|error| {
        AppError::transient(
            ErrorSource::Streaming,
            format!("yt-dlp could not be started: {error}"),
        )
    })?;

    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let mut wait = Box::pin(child.wait());

    let run = async {
        let (out, err) = tokio::join!(
            read_capped(&mut stdout, stdout_cap),
            read_capped(&mut stderr, MAX_STDERR),
        );
        let status = (&mut wait).await;
        (out, err, status)
    };

    match timeout(deadline, run).await {
        Err(_) => {
            drop(wait);
            // A timed-out tool may have started children of its own (the
            // PyInstaller launcher runs the real yt-dlp as a child), and those
            // children keep our pipes open. Kill the tree before the direct
            // child, while the tree still exists; `taskkill` is a Windows
            // system executable, not a shell. The helper is bounded at
            // `KILL_TREE_LIMIT` (10 s): if it is stuck, it is killed and the
            // direct kill below still runs, so a broken taskkill cannot defeat
            // the 15 s deadline.
            #[cfg(windows)]
            if let Some(pid) = child.id() {
                let finished = kill_tree(pid).await;
                if let Some(sink) = kill_outcome {
                    *sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                        Some(finished);
                }
            }
            let _ = child.kill().await;
            Err(AppError::transient(
                ErrorSource::Streaming,
                format!("yt-dlp exceeded its {} ms deadline", deadline.as_millis()),
            ))
        }
        Ok((out, err, status)) => {
            let (out, out_truncated) = out.map_err(|error| io_error("stdout", error))?;
            let (err, _) = err.map_err(|error| io_error("stderr", error))?;
            if out_truncated {
                return Err(AppError::transient(
                    ErrorSource::Streaming,
                    format!("yt-dlp produced more than {stdout_cap} bytes on stdout"),
                ));
            }
            let status = status.map_err(|error| io_error("wait", error))?;
            if status.success() {
                return Ok(out);
            }
            Err(classify_failure(&String::from_utf8_lossy(&err)))
        }
    }
}

/// Hard upper bound on the tree-kill helper (follow-up 1 of REVIEW #15). The
/// 15 s deadline covers the tool; the helper may spend at most this much on
/// top of it, and the direct child kill runs regardless.
#[cfg(windows)]
const KILL_TREE_LIMIT: Duration = Duration::from_secs(10);

/// `taskkill /F /T` on the timed-out tree, bounded by `KILL_TREE_LIMIT`.
/// Failure or expiry is ignored: the direct kill still runs, and the deadline
/// error is already decided.
#[cfg(windows)]
async fn kill_tree(pid: u32) -> bool {
    let mut command = Command::new("taskkill");
    command
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    kill_within(command, KILL_TREE_LIMIT).await
}

/// Runs a helper command with a hard bound. On expiry the future is dropped,
/// which drops the child; `kill_on_drop` kills it. Returns whether the helper
/// finished successfully before the bound.
#[cfg(windows)]
async fn kill_within(mut command: Command, limit: Duration) -> bool {
    command.kill_on_drop(true);
    matches!(timeout(limit, command.status()).await, Ok(Ok(status)) if status.success())
}

async fn read_capped<R: AsyncRead + Unpin>(
    reader: &mut R,
    cap: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
    let mut buffer = Vec::with_capacity(cap.min(16 * 1024));
    let read = reader.take(cap as u64 + 1).read_to_end(&mut buffer).await?;
    let truncated = read > cap;
    buffer.truncate(cap);
    Ok((buffer, truncated))
}

fn io_error(stream: &str, error: std::io::Error) -> AppError {
    AppError::transient(
        ErrorSource::Streaming,
        format!("yt-dlp {stream} failed: {error}"),
    )
}

/// The video id must be exactly 11 characters from `A-Z a-z 0-9 _ -`.
pub fn valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// Parse `-j` output and validate the URL before it leaves the source.
fn parse_output(stdout: &[u8]) -> Result<String, AppError> {
    let text = std::str::from_utf8(stdout)
        .map_err(|_| transient("yt-dlp output is not UTF-8"))?
        .trim();
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|error| transient(&format!("yt-dlp output is not the expected JSON: {error}")))?;

    let url = value
        .get("url")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| transient("yt-dlp JSON has no url field"))?;
    // The argument contract asks for these; their absence means a different
    // tool or a changed output shape, which is Transient until proven otherwise.
    value
        .get("ext")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| transient("yt-dlp JSON has no ext field"))?;
    value
        .get("duration")
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| transient("yt-dlp JSON has no duration field"))?;

    validate_url(url)?;
    Ok(url.to_owned())
}

/// `https` on a `.googlevideo.com` host, with no userinfo. Everything else is
/// a Transient error with a short, non-reflective message.
fn validate_url(url: &str) -> Result<(), AppError> {
    let reject = || {
        transient(&format!(
            "yt-dlp returned an untrusted URL (want https on .googlevideo.com): {}",
            truncate(url, 120)
        ))
    };

    let rest = url.strip_prefix("https://").ok_or_else(reject)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return Err(reject());
    }

    let host = match authority.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => host,
        _ => authority,
    }
    .trim_end_matches('.')
    .to_ascii_lowercase();

    let valid_host = host.len() > ".googlevideo.com".len()
        && host.ends_with(".googlevideo.com")
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if valid_host {
        Ok(())
    } else {
        Err(reject())
    }
}

fn transient(message: &str) -> AppError {
    AppError::transient(ErrorSource::Streaming, message)
}

/// Fixed classification table (DECISION #15). Permanent only for the four
/// known "this video cannot play" shapes; everything else is Transient.
fn classify_failure(stderr: &str) -> AppError {
    let lower = stderr.to_ascii_lowercase();

    const PERMANENT: [&str; 8] = [
        "video unavailable",
        "this video is unavailable",
        "private video",
        "has been removed",
        "removed by the uploader",
        "not made this video available in your country",
        "not available in your country",
        "not available in your region",
    ];
    const PERMANENT_EXTRA: [&str; 1] = ["blocked it in your country"];
    const TRANSIENT: [&str; 14] = [
        "429",
        "too many requests",
        "rate limit",
        "sign in",
        "not a bot",
        "confirm you",
        "network",
        "timed out",
        "timeout",
        "connection",
        "temporary failure",
        "http error 5",
        "unable to download",
        "unable to connect",
    ];

    let permanent = PERMANENT
        .iter()
        .chain(PERMANENT_EXTRA.iter())
        .any(|pattern| lower.contains(pattern));
    if permanent {
        return AppError::permanent(
            ErrorSource::Streaming,
            format!("yt-dlp: {}", last_line(stderr)),
            None,
        );
    }

    let known = TRANSIENT.iter().any(|pattern| lower.contains(pattern));
    let message = if known {
        format!("yt-dlp: {}", last_line(stderr))
    } else {
        format!(
            "yt-dlp failed with an unrecognised error: {}",
            last_line(stderr)
        )
    };
    transient(&message)
}

fn last_line(text: &str) -> String {
    let line = text
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("no error output");
    truncate(line, 240).to_owned()
}

fn truncate(text: &str, max: usize) -> &str {
    if text.len() <= max {
        text
    } else {
        // Keep the head; the URL's prefix names the host, which is the reason.
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        &text[..end]
    }
}

fn log_version(path: &Path, version: &str) {
    tracing::info!(path = %path.display(), "yt-dlp {version}");

    if let Some(age) = version_age_days(version) {
        if age > STALE_AFTER_DAYS {
            tracing::warn!(
                path = %path.display(),
                "yt-dlp {version} is {age} days old; the user must update it themselves"
            );
        }
    }
}

/// Age of a `YYYY.MM.DD` version string in whole days, or `None` when the
/// string is not a date (a custom build, for example).
fn version_age_days(version: &str) -> Option<i64> {
    let date = NaiveDate::parse_from_str(version.get(..10)?, "%Y.%m.%d").ok()?;
    Some((Utc::now().date_naive() - date).num_days())
}

/// Discovery order, with every input injected so the order is testable without
/// touching the process environment.
fn discover_program(
    env_path: Option<PathBuf>,
    exe_dir: Option<PathBuf>,
    path_var: Option<&OsStr>,
) -> Option<PathBuf> {
    if let Some(candidate) = env_path {
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(dir) = exe_dir {
        let candidate = dir.join("tools").join(EXE_NAME);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(path_var) = path_var {
        for dir in std::env::split_paths(path_var) {
            let candidate = dir.join(EXE_NAME);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

#[cfg(windows)]
const EXE_NAME: &str = "yt-dlp.exe";
#[cfg(not(windows))]
const EXE_NAME: &str = "yt-dlp";

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "infi-g-ytdlp-{}-{}-{tag}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// A fake sidecar: a small `.cmd` script written to a temp folder. Windows
    /// cannot execute a `.cmd` directly, so the fake is launched through
    /// `cmd.exe /c`; the production path passes separate arguments to the real
    /// executable and never uses a shell.
    struct Fake {
        source: YtDlpSource,
        dir: PathBuf,
    }

    impl Fake {
        fn new(tag: &str, script: &str) -> Self {
            let dir = temp_dir(tag);
            let path = dir.join("fake.cmd");
            let body = format!("@echo off\r\n{script}\r\n");
            fs::write(&path, body).expect("write fake");
            let source = YtDlpSource::from_program("cmd.exe")
                .with_prefix_args(vec!["/c".to_owned(), path.display().to_string()]);
            Self { source, dir }
        }

        fn with_deadline(mut self, deadline: Duration) -> Self {
            self.source.deadline = deadline;
            self
        }

        fn args_file(&self) -> String {
            fs::read_to_string(self.dir.join("args.txt")).unwrap_or_default()
        }
    }

    fn resolve(fake: &Fake, id: &str) -> Result<String, AppError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let outcome = runtime.block_on(fake.source.extract(id));
        // Teardown is not part of the deadline: a blocking pipe reader left by
        // the killed child must not be able to stall the measurement.
        runtime.shutdown_background();
        outcome
    }

    /// Whether `pid` is still running, via `tasklist` under a hard 5 s
    /// bound (DECISION #25: every probe the tests spawn is bounded; a probe
    /// that cannot finish reports "alive", the conservative answer for a
    /// survivor check).
    #[cfg(windows)]
    fn pid_alive(pid: u32) -> bool {
        use std::io::Read as _;

        let mut child = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("tasklist runs");

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match child.try_wait().expect("tasklist status") {
                Some(_status) => {
                    let mut stdout = child.stdout.take().expect("stdout is piped");
                    let mut text = String::new();
                    let _ = stdout.read_to_string(&mut text);
                    return text.contains(&pid.to_string());
                }
                None if std::time::Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                None => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return true;
                }
            }
        }
    }

    /// Poll `path` for a pid written by the fake script, giving up after
    /// `budget`.
    #[cfg(windows)]
    fn pid_from_file(path: &std::path::Path, budget: Duration) -> Option<u32> {
        let deadline = std::time::Instant::now() + budget;
        loop {
            if let Ok(text) = fs::read_to_string(path) {
                if let Ok(pid) = text.trim().parse::<u32>() {
                    return Some(pid);
                }
            }
            if std::time::Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    const OK_JSON: &str = r#"{"url":"https://rr1---sn-abc.googlevideo.com/videoplayback?itag=140","ext":"m4a","duration":213.1}"#;

    #[test]
    fn the_argument_list_is_pinned() {
        assert_eq!(
            YtDlpSource::args(),
            vec![
                "--ignore-config",
                "--no-playlist",
                "--no-progress",
                "-f",
                "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio",
                "-j",
                "--",
            ]
        );
        assert_eq!(FORMAT, "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio");
    }

    #[test]
    fn a_successful_extraction_returns_the_url_and_passes_it_as_one_argument() {
        let fake = Fake::new(
            "ok",
            &format!("echo %* > \"%~dp0args.txt\"\r\necho {OK_JSON}"),
        );
        let url = resolve(&fake, "dQw4w9WgXcQ").expect("success");
        assert_eq!(
            url,
            "https://rr1---sn-abc.googlevideo.com/videoplayback?itag=140"
        );

        let args = fake.args_file();
        assert!(args.contains("--ignore-config"), "{args}");
        assert!(args.contains("--no-playlist"), "{args}");
        assert!(args.contains("-j"), "{args}");
        assert!(
            args.contains("-- https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            "the id must follow the option terminator as one argument: {args}"
        );
    }

    #[test]
    fn an_invalid_id_never_starts_the_process() {
        let fake = Fake::new("badid", &format!("echo {OK_JSON}"));
        for id in [
            "short",
            "dQw4w9WgXc",
            "dQw4w9WgXcQQ",
            "dQw4w9WgXc!",
            "dQw4w9WgXc/",
        ] {
            let error = resolve(&fake, id).expect_err(id);
            assert!(
                matches!(error, AppError::Permanent { .. }),
                "{id}: {error:?}"
            );
            assert!(error.to_string().contains("invalid video id"), "{error}");
        }
        assert!(
            !fake.dir.join("args.txt").exists(),
            "no process may run for an invalid id"
        );
    }

    #[test]
    fn every_permanent_classification_is_recognised() {
        for text in [
            "ERROR: Video unavailable",
            "ERROR: Private video. Sign in if you've been granted access",
            "ERROR: This video has been removed by the uploader",
            "ERROR: The uploader has not made this video available in your country",
            "ERROR: This video is not available in your country",
            "ERROR: This video is not available in your region",
            "ERROR: The uploader has blocked it in your country",
        ] {
            let error = classify_failure(text);
            assert!(
                matches!(error, AppError::Permanent { .. }),
                "{text} must be permanent: {error:?}"
            );
        }
    }

    #[test]
    fn every_transient_classification_is_recognised() {
        for text in [
            "ERROR: Unable to download webpage: <urlopen error timed out>",
            "ERROR: unable to connect to the network",
            "HTTP Error 503: Service Unavailable",
            "ERROR: 429 Too Many Requests",
            "ERROR: rate limit reached",
            "Sign in to confirm you're not a bot",
            "ERROR: a connection reset happened",
            "ERROR: something nobody has seen before",
        ] {
            let error = classify_failure(text);
            assert!(
                error.is_transient(),
                "{text} must stay transient: {error:?}"
            );
        }
    }

    #[test]
    fn a_nonzero_exit_uses_the_fixed_table() {
        let fake = Fake::new(
            "unavailable",
            "echo ERROR: Video unavailable 1>&2\r\nexit /b 1",
        );
        let error = resolve(&fake, "dQw4w9WgXcQ").expect_err("removed");
        assert!(matches!(error, AppError::Permanent { .. }), "{error:?}");

        let fake = Fake::new(
            "unknown",
            "echo ERROR: a brand new failure 1>&2\r\nexit /b 1",
        );
        let error = resolve(&fake, "dQw4w9WgXcQ").expect_err("unknown");
        assert!(error.is_transient(), "{error:?}");
        assert!(error.to_string().contains("unrecognised"), "{error}");
    }

    #[test]
    fn a_hostile_url_is_transient() {
        for json in [
            r#"{"url":"http://rr1.googlevideo.com/x","ext":"m4a","duration":1}"#,
            r#"{"url":"https://evil.example/x","ext":"m4a","duration":1}"#,
            r#"{"url":"https://googlevideo.com.evil/x","ext":"m4a","duration":1}"#,
            r#"{"url":"https://user@rr1.googlevideo.com/x","ext":"m4a","duration":1}"#,
            r#"{"url":"https://rr1.googlevideo.com:notaport/x","ext":"m4a","duration":1}"#,
            r#"{"url":"https://.googlevideo.com/x","ext":"m4a","duration":1}"#,
        ] {
            let error = parse_output(json.as_bytes()).expect_err(json);
            assert!(error.is_transient(), "{json}: {error:?}");
            assert!(error.to_string().contains("untrusted URL"), "{error}");
        }
    }

    #[test]
    fn a_good_url_with_a_port_is_accepted() {
        let url = parse_output(
            br#"{"url":"https://rr1---sn-abc.googlevideo.com:443/videoplayback","ext":"webm","duration":1}"#,
        )
        .expect("https + port + googlevideo");
        assert!(url.starts_with("https://rr1---sn-abc.googlevideo.com:443/"));
    }

    #[test]
    fn malformed_json_and_missing_fields_are_transient() {
        for text in [
            "not json",
            "{}",
            r#"{"ext":"m4a","duration":1}"#,
            r#"{"url":"https://rr1.googlevideo.com/x","duration":1}"#,
            r#"{"url":"https://rr1.googlevideo.com/x","ext":"m4a"}"#,
        ] {
            let error = parse_output(text.as_bytes()).expect_err(text);
            assert!(error.is_transient(), "{text}: {error:?}");
        }
    }

    #[test]
    fn oversized_stdout_is_transient() {
        // Batch-native generator (no PowerShell startup to flake against
        // the deadline): `type` dumps exactly cap+1 bytes, so the reader
        // sees the truncation and the fake exits immediately after.
        let fake = Fake::new("big", "type \"%~dp0big.txt\"");
        fs::write(fake.dir.join("big.txt"), vec![b'x'; MAX_STDOUT + 1])
            .expect("write oversized fixture");
        let error = resolve(&fake, "dQw4w9WgXcQ").expect_err("too big");
        assert!(error.is_transient(), "{error:?}");
        assert!(error.to_string().contains("more than"), "{error}");
    }

    #[test]
    fn a_missing_tool_is_a_transient_spawn_failure() {
        let source = YtDlpSource::from_program("definitely-not-a-real-yt-dlp.exe");
        let error = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(source.extract("dQw4w9WgXcQ"))
            .expect_err("missing");
        assert!(error.is_transient(), "{error:?}");
        assert!(
            error.to_string().contains("could not be started"),
            "{error}"
        );
    }

    #[test]
    fn discovery_order_is_env_then_tools_then_path() {
        let dir = temp_dir("discover");
        let env = dir.join("env-yt-dlp.exe");
        let tools = dir.join("tools");
        let on_path = dir.join("path");
        fs::create_dir_all(&tools).unwrap();
        fs::create_dir_all(&on_path).unwrap();
        fs::write(&env, b"").unwrap();
        fs::write(tools.join(EXE_NAME), b"").unwrap();
        fs::write(on_path.join(EXE_NAME), b"").unwrap();

        let path_var = std::env::join_paths([on_path.as_path()]).unwrap();
        assert_eq!(
            discover_program(
                Some(env.clone()),
                Some(dir.clone()),
                Some(path_var.as_os_str())
            ),
            Some(env)
        );
        assert_eq!(
            discover_program(None, Some(dir.clone()), Some(path_var.as_os_str())),
            Some(tools.join(EXE_NAME))
        );
        assert_eq!(
            discover_program(None, None, Some(path_var.as_os_str())),
            Some(on_path.join(EXE_NAME))
        );
        assert_eq!(discover_program(None, None, None), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_deadline_kills_the_fake_and_leaves_no_completion_marker() {
        // The fake is batch-native (no PowerShell startup): `start /b`
        // spawns the grandchild ping, a `tasklist` parse records its pid,
        // then a foreground ping blocks until the deadline kills the tree.
        // Capturing the pid must not depend on a slow shell starting.
        let fake = Fake::new(
            "timeout",
            "start \"ping\" /b ping -n 61 127.0.0.1 >nul 2>&1\r\nfor /f \"tokens=2\" %%a in ('tasklist /FI \"IMAGENAME eq ping.exe\" /NH') do echo %%a > \"%~dp0grandchild.pid\"\r\nping -n 61 127.0.0.1 >nul 2>&1\r\necho done > \"%~dp0done.txt\"",
        )
        .with_deadline(Duration::from_secs(3));

        let started = std::time::Instant::now();
        let error = resolve(&fake, "dQw4w9WgXcQ").expect_err("timeout");
        let elapsed = started.elapsed();
        assert!(error.is_transient(), "{error:?}");
        // The call returns within the deadline plus the helper bound (plus a
        // small scheduling allowance). The direct child kill runs after the
        // helper regardless, and `resolve` only returns once it has run.
        assert!(
            elapsed < Duration::from_secs(3) + KILL_TREE_LIMIT + Duration::from_secs(2),
            "the deadline plus helper bound must bound the call (took {elapsed:?})"
        );

        match fake.source.last_kill_finished() {
            Some(true) => {
                // Normal path: the helper finished within its bound, so the
                // strong guarantee is asserted — grandchild gone (checked
                // by pid via bounded `tasklist` probes) and no marker.
                let pid = pid_from_file(&fake.dir.join("grandchild.pid"), Duration::from_secs(10))
                    .expect("the fake must record its grandchild pid");
                let give_up = std::time::Instant::now() + Duration::from_secs(10);
                while pid_alive(pid) && std::time::Instant::now() < give_up {
                    std::thread::sleep(Duration::from_millis(200));
                }
                assert!(
                    !pid_alive(pid),
                    "grandchild ping (pid {pid}) survived a tree-kill that finished within its bound"
                );
                assert!(
                    !fake.dir.join("done.txt").exists(),
                    "the killed sidecar must not reach its completion marker"
                );
            }
            Some(false) => {
                // The helper hit its 10 s bound: the documented behaviour
                // allows the grandchild to outlive it. Record the outcome
                // explicitly instead of failing (DECISION #25).
                println!(
                    "tree-kill helper hit its bound; grandchild assertion skipped (recorded outcome)"
                );
            }
            None => panic!("the timeout path must record the kill-helper outcome"),
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_tree_kill_is_bounded_at_ten_seconds() {
        assert_eq!(KILL_TREE_LIMIT, Duration::from_secs(10));
    }

    #[cfg(windows)]
    #[test]
    fn a_stuck_tree_helper_is_killed_at_the_bound() {
        // Stand-in for a `taskkill` that never returns. PowerShell is a single
        // process, so dropping it (kill_on_drop) leaves no grandchild behind.
        let dir = temp_dir("stuck-kill");
        let marker = dir.join("done.txt");
        let script = format!(
            "Start-Sleep -Seconds 5; Set-Content -LiteralPath '{}' -Value done",
            marker.display()
        );
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoProfile", "-Command", &script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let started = std::time::Instant::now();
        let completed = runtime.block_on(kill_within(command, Duration::from_millis(800)));
        let elapsed = started.elapsed();
        runtime.shutdown_background();

        assert!(
            !completed,
            "a helper past its bound must not report success"
        );
        assert!(
            elapsed < Duration::from_secs(4),
            "the bound must be enforced, not waited out (took {elapsed:?})"
        );
        std::thread::sleep(Duration::from_millis(500));
        assert!(
            !marker.exists(),
            "the bounded helper must be killed, not allowed to finish"
        );
    }

    #[test]
    fn version_age_parsing_handles_real_and_garbage_versions() {
        assert_eq!(
            version_age_days("2000.01.01").map(|age| age > STALE_AFTER_DAYS),
            Some(true)
        );
        assert_eq!(
            version_age_days("2999.12.31").map(|age| age > STALE_AFTER_DAYS),
            Some(false)
        );
        assert_eq!(version_age_days("garbage"), None);
        assert_eq!(version_age_days(""), None);
    }
}
