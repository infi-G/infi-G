# infi-G — Error & Solution Log

Every real failure encountered while building, what caused it, and the fix.
Append new entries at the bottom. Never delete history; add a correction entry
instead. A fix that is not logged gets rediscovered.

Status values: `open`, `fixed`, `workaround`, `wontfix`.

---

## E-001 — MCP servers failed when the project folder contained a space

- **Status:** fixed
- **Area:** tooling / MCP
- **Symptom:** `filesystem` and `git` MCP servers exited 1; `design-inspiration`
  could not resolve its dist file. Server names probed as failing only in the
  shell-launch path.
- **Cause:** the workspace lived at `C:\Users\aryan\Documents\NANOBEATS 2.0`.
  When the client launches servers through a shell, the argument is split on
  whitespace: `...NANOBEATS` + `2.0`, so both the root path and the nested
  dist path were wrong.
- **Fix:** renamed the folder to `C:\Users\aryan\Documents\infi-G` (also the
  real project name) and updated all three absolute paths in `mcp.json`:
  filesystem root, `design-inspiration` dist, git `--repository`.
- **Verified:** `8/8` stdio servers OK, `8/8` skills valid.
- **Rule:** no spaces in any path referenced by `mcp.json`.

---

## E-002 — Android SDK not installed

- **Status:** open
- **Area:** build
- **Symptom:** `ANDROID_HOME` is empty and no SDK directory exists, so a
  Gradle Android build cannot run on this machine.
- **Impact:** Android is untestable right now; Windows is the first target.
- **Fix options:** install Android Studio, or command-line tools +
  `sdkmanager "platform-tools" "platforms;android-35" "build-tools;35.0.0"`.
- **Rule:** never claim an Android build passed on a machine without the SDK.

---

## E-003 — `sqlx` migrations must be embedded, not read at runtime

- **Status:** fixed (design decision, logged preemptively)
- **Area:** storage
- **Symptom (expected):** shipping the app without a `migrations/` directory
  next to the executable breaks schema creation on fresh installs.
- **Fix:** `sqlx::migrate!("./migrations")` embeds the SQL in the binary at
  compile time. Keep migration files under `core/migrations/` and never load
  them from disk at runtime.
- **Rule:** all schema changes are new numbered migration files; never edit an
  applied migration.

---

## E-004 — `thiserror` treated the `source` field as an underlying error

- **Status:** fixed
- **Area:** rust
- **Symptom:** `E0599: the method as_dyn_error exists for reference &ErrorSource,
  but its trait bounds were not satisfied` on every `AppError` variant, plus
  `E0631` in derived code.
- **Cause:** `thiserror` gives special meaning to a field named `source`: it is
  emitted as `Error::source()`, so the type must implement
  `std::error::Error`. `ErrorSource` is a plain classification enum and
  should not.
- **Fix:** renamed the field to `origin` in all four variants and kept a
  `pub fn origin()` accessor. Constructors unchanged.
- **Verified:** `cargo check` clean.

---

## E-005 — YouTube reset every HTTP/2 request from `reqwest`

- **Status:** fixed
- **Area:** streaming
- **Symptom:** `Innertube::new()` failed with
  `error sending request for url (https://www.youtube.com/iframe_api)`, while
  `curl` fetched the same URL with `200` in 0.46 s. Full cause chain:
  `hyper::Error(Http2, Error { kind: Reset(StreamId(5), PROTOCOL_ERROR, Library) })`.
- **Cause:** YouTube's load balancers reset HTTP/2 streams that do not come
  from a browser TLS fingerprint. This is pitfall #1 in the streaming spec.
- **Fix:** the crate builds its own `reqwest::Client` and exposes no knob, so
  `innertube-rs` 0.12.0 is vendored at `vendor/innertube-rs` (MIT, license
  kept) with `.http1_only()` added to the builder, wired via
  `[patch.crates-io]`.
- **Verified:** session bootstrap succeeds; live resolve returns a
  `googlevideo.com` URL and a range request answers `206 Partial Content`.
- **Rule:** never upgrade that client to HTTP/2, and re-apply the patch on
  every `innertube-rs` bump.

---

## E-006 — `client_name` alone gave `404 Requested entity was not found`

- **Status:** fixed
- **Area:** streaming
- **Symptom:** every `/player` call returned
  `{"error":{"code":404,"message":"Requested entity was not found."}}`
  with `status: NOT_FOUND`, for several known-good video ids.
- **Cause:** setting `SessionOptions::client_name = "WEB_REMIX"` leaves
  `client_version` at the WEB default, and the user agent stays a desktop
  Chrome one — an inconsistent client context that YouTube rejects.
- **Fix:** one session with `Innertube::new()`, and per-request client
  overrides: `get_music_stream_url` (the `YTMUSIC` alias, WEB_REMIX context)
  for the primary client, and `FormatOptions { client: ANDROID_VR, .. }` for
  the fallback. `POST /player` then gets a matching version, UA and platform.
- **Verified:** `web_remix` resolves; `206 Partial Content` on the URL.
- **Rule:** select the client per request, never by mutating the session.

---

## E-007 — `ffmpeg-next` cannot build: no FFmpeg development libraries

- **Status:** open
- **Area:** playback / build
- **Symptom:** only the `ffmpeg` CLI exists
  (`.../WinGet/Links/ffmpeg`); `FFMPEG_DIR` and `FFMPEG_ROOT` are unset, there
  is no `C:/ffmpeg`, and no `pkg-config`, so `ffmpeg-next` cannot find headers
  or import libraries.
- **Impact:** the Windows playback engine (FFmpeg decode + WASAPI output, per
  `API_DECISIONS.md`) cannot be compiled or verified yet. The resolve layer is
  unaffected.
- **Fix plan:** fetch an LGPL **shared** FFmpeg build (headers + `lib` +
  `bin`) into `vendor/ffmpeg` (gitignored), set `FFMPEG_DIR` for the build, ship
  the DLLs next to the exe with the notice from `LICENSES/`.
- **Rule:** never claim the playback engine works until a range request decodes
  through it; the stream URL check only proves resolution.

- **Rule:** never name a `thiserror` field `source` unless it is a real wrapped
  error.

---

## Template

```text
## E-XXX — <short title>

- Status: open | fixed | workaround | wontfix
- Area: build | rust | ui | storage | network | tooling
- Symptom: what was observed (copy the error line, not a summary)
- Cause: the actual mechanism
- Fix: what was changed
- Verified: the command or check that proved it
- Rule: the one-line lesson to apply next time
```
