//! Test-only helpers shared by module tests.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::db::Database;

/// One audio device open at a time across the lib suite.
///
/// Opening the Windows output device costs ~0.75 s idle and up to 10 s when
/// several tests open devices at once, which is long enough to starve a test's
/// event timeout (`a_refused_stream_is_refreshed_and_loads`, #8). The gate
/// covers the open itself in `AudioOutput::open` and is released before it
/// returns, so a test waits at most one device open. Nothing in production
/// takes this lock.
///
/// A panicking test poisons the lock; the data is `()`, so recovering the
/// guard is always sound. Recovering means one failed test cannot turn every
/// later device open into a lock failure and look like a cascade (REVIEW #15,
/// follow-up 3). The regression test below pins the recovery.
pub(crate) fn audio_device() -> std::sync::MutexGuard<'static, ()> {
    static DEVICE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    DEVICE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A fresh, migrated database in the OS temp directory.
///
/// Each call gets its own file, so tests can run in parallel.
pub async fn temp_database() -> Database {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let path = std::env::temp_dir().join(format!(
        "infi-g-test-{}-{nanos}-{unique}.db",
        std::process::id()
    ));

    Database::connect(&path)
        .await
        .expect("connect temp database")
}

/// A real local HTTP server with scripted answers.
///
/// No dev-dependency: the stream code under test speaks HTTP, so the test
/// should too, and a refused request must be a real 403 rather than a mocked
/// error value.
pub mod http {
    use std::collections::VecDeque;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    /// One scripted answer.
    #[derive(Clone)]
    pub enum Step {
        /// Serve from the requested offset, at most `limit` bytes, then close.
        Send {
            limit: Option<usize>,
        },
        Refuse(u16),
    }

    /// A running server and the range headers it received.
    pub struct Server {
        pub url: String,
        pub ranges: Arc<Mutex<Vec<String>>>,
        pub agents: Arc<Mutex<Vec<String>>>,
        /// Raw request heads in the order they arrived.
        pub requests: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        /// The `Range` header line a client sends for a closed chunk.
        pub fn served_range(&self, start: usize, end: usize) -> String {
            format!("range: bytes={start}-{end}")
        }
    }

    /// Serve `body` from a fresh port, answering requests with `steps` in
    /// order. Once the script is spent its last step repeats, so one `Send`
    /// can serve a ranged download that takes several requests.
    pub fn serve(body: Vec<u8>, steps: Vec<Step>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let port = listener.local_addr().expect("addr").port();
        let ranges = Arc::new(Mutex::new(Vec::new()));
        let agents = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let steps = Arc::new(Mutex::new(VecDeque::from(steps)));
        let last = Arc::new(Mutex::new(None::<Step>));
        let seen = Arc::clone(&ranges);
        let seen_agents = Arc::clone(&agents);
        let seen_requests = Arc::clone(&requests);

        std::thread::spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else { break };
                let request = read_request(&mut stream);
                seen_requests.lock().expect("requests").push(request.clone());
                let range = request
                    .lines()
                    .find(|line| line.to_ascii_lowercase().starts_with("range:"))
                    .unwrap_or("")
                    .to_owned();
                seen.lock().expect("ranges").push(range.clone());
                let agent = request
                    .lines()
                    .find(|line| line.to_ascii_lowercase().starts_with("user-agent:"))
                    .map(str::to_owned)
                    .unwrap_or_default();
                seen_agents.lock().expect("agents").push(agent);

                let (start, requested_end) = range
                    .split('=')
                    .nth(1)
                    .map(|value| {
                        let mut parts = value.splitn(2, '-');
                        let start = parts
                            .next()
                            .and_then(|start| start.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        let end = parts
                            .next()
                            .and_then(|end| end.trim().parse::<usize>().ok());
                        (start, end)
                    })
                    .unwrap_or((0, None));
                let start = start.min(body.len());

                let step = {
                    let mut script = steps.lock().expect("steps");
                    let mut last = last.lock().expect("last step");
                    match script.pop_front() {
                        Some(step) => {
                            *last = Some(step.clone());
                            step
                        }
                        None => last.clone().unwrap_or(Step::Refuse(500)),
                    }
                };

                match step {
                    Step::Refuse(code) => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 {code} Refused\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                    Step::Send { limit } => {
                        let by_range = requested_end
                            .map(|end| end.saturating_add(1).saturating_sub(start))
                            .unwrap_or(body.len());
                        let want = limit.map_or(by_range, |limit| limit.min(by_range));
                        let end = (start + want).min(body.len());
                        let chunk = &body[start..end];
                        let _ = write!(
                            stream,
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                            chunk.len(),
                            start,
                            body.len().saturating_sub(1),
                            body.len()
                        );
                        let _ = stream.write_all(chunk);
                    }
                }
            }
        });

        Server {
            url: format!("http://127.0.0.1:{port}/audio"),
            ranges,
            agents,
            requests,
        }
    }

    /// Serve a sequence of whole bodies (last repeats), for multi-step
    /// flows (token then items, login then items). Each request is
    /// counted in `ranges` like [`serve`].
    pub fn serve_sequence(bodies: Vec<Vec<u8>>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let port = listener.local_addr().expect("addr").port();
        let ranges = Arc::new(Mutex::new(Vec::new()));
        let agents = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&ranges);
        let seen_agents = Arc::clone(&agents);
        let seen_requests = Arc::clone(&requests);
        let queue = Arc::new(Mutex::new(std::collections::VecDeque::from(bodies)));
        let last = Arc::new(Mutex::new(Vec::<u8>::new()));

        std::thread::spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else { break };
                let request = read_request(&mut stream);
                seen_requests.lock().expect("requests").push(request.clone());
                // Consume a POST body before answering, or the client
                // fails writing it (token/login flows).
                let content_length: usize = request
                    .lines()
                    .find_map(|line| {
                        let lower = line.to_ascii_lowercase();
                        lower
                            .strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse().ok())
                    })
                    .unwrap_or(0);
                if content_length > 0 {
                    let mut body = vec![0u8; content_length];
                    let _ = stream.read_exact(&mut body);
                }
                let range = request
                    .lines()
                    .find(|line| line.to_ascii_lowercase().starts_with("range:"))
                    .unwrap_or("")
                    .to_owned();
                seen.lock().expect("ranges").push(range);
                let agent = request
                    .lines()
                    .find(|line| line.to_ascii_lowercase().starts_with("user-agent:"))
                    .map(str::to_owned)
                    .unwrap_or_default();
                seen_agents.lock().expect("agents").push(agent);

                let body = {
                    let mut queue = queue.lock().expect("queue");
                    match queue.pop_front() {
                        Some(body) => {
                            *last.lock().expect("last") = body.clone();
                            body
                        }
                        None => last.lock().expect("last").clone(),
                    }
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });

        Server {
            url: format!("http://127.0.0.1:{port}/audio"),
            ranges,
            agents,
            requests,
        }
    }

    fn read_request(stream: &mut TcpStream) -> String {
        let mut bytes = Vec::new();
        let mut byte = [0u8; 1];
        while !bytes.ends_with(b"\r\n\r\n") {
            match stream.read(&mut byte) {
                Ok(1) => bytes.push(byte[0]),
                _ => break,
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// A minimal 16-bit mono PCM WAV.
///
/// The engine test needs a stream the decoder can actually open, without
/// committing an audio fixture or depending on the `ffmpeg` CLI.
pub fn wav_bytes(seconds: f32, sample_rate: u32) -> Vec<u8> {
    let frames = (seconds * sample_rate as f32) as u32;
    let data_len = frames * 2;

    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());

    for frame in 0..frames {
        let value = ((frame as f32 * 0.02).sin() * 3_000.0) as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }

    out
}

#[cfg(test)]
mod tests {
    use super::audio_device;

    /// REVIEW #15, follow-up 3: a panicking test poisons the device gate, and
    /// the next test must still get it instead of failing on `PoisonError`.
    #[test]
    fn the_device_gate_survives_a_panicking_holder() {
        let panicked = std::thread::spawn(|| {
            let _gate = audio_device();
            panic!("simulated test failure while holding the device gate");
        })
        .join();
        assert!(panicked.is_err(), "the holder must panic");

        // The lock is now poisoned. Recovery must hand the guard back rather
        // than panic; a poisoned gate would fail every later device open.
        let recovered = audio_device();
        drop(recovered);
    }
}
