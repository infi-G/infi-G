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

- **Status:** workaround (decode switched to symphonia; FFmpeg kept for later)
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
- **Rule:** never name a `thiserror` field `source` unless it is a real wrapped
  error.

### E-007 update (session 3)

The LGPL **shared** FFmpeg 9.1 build was fetched from BtbN's GitHub releases
(`ffmpeg-n9.1-latest-win64-lgpl-shared-9.1.zip`, 82 MB) and unpacked to the
gitignored `vendor/ffmpeg` (it ships `include/`, `*.lib` import libraries and
the DLLs). That removed the header/library problem but not the next one:
`ffmpeg-sys-next` generates its bindings with **bindgen**, so the build needs
`libclang`, and there is no LLVM on this machine.

Decision: do not block M1 on a ~700 MB LLVM install. Decode with **symphonia**
(pure Rust); keep the FFmpeg build and the plan for the Opus/WebM backend and
the M6 transcode step, where the `ffmpeg` CLI is already installed.

---

## E-008 — 44.1 kHz track on a 48 kHz WASAPI device needs our own resampling

- **Status:** fixed
- **Area:** playback
- **Symptom:** the track announces 44 100 Hz, the device mix format is
  48 000 Hz.
- **Cause:** `cpal` 0.15.3's WASAPI backend initialises a shared-mode stream
  with `AUDCLNT_STREAMFLAGS_EVENTCALLBACK` only; it does **not** set
  `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM`, so the stream must match the device
  mix format exactly and Windows will not convert for us.
- **Fix:** `playback::convert::RateConverter` (rubato `FftFixedInOut`, 1024-frame
  chunks converted to 1029 → 1120 frames at 44.1 → 48 kHz) runs between the
decoder and the output queue; same-rate tracks bypass it entirely.
- **Verified:** unit test renders 400 ms of 44.1 kHz input to ~19 200 frames
  (±300); the output clock measures 1.00–1.01× realtime against wall time.

---

## E-009 — Playback froze ~1.3 s in, and opening a track took tens of seconds

- **Status:** fixed
- **Area:** playback / network
- **Symptom:** the first live run resolved and started, printed
  `at 1.1 s`, then stopped advancing (`final: playing at 1.3 s` after 12 s).
  A later probe showed `DecodedStream::open` taking 20–60 s for a 3.4 MB
  track, and a seek taking 1.8–7 s.
- **Cause (three, found in this order):**
  1. The CDN **ends the response body after roughly a second of audio**.
     Treating that close as end of stream stopped the track at the buffer
     edge — exactly the 1.3 s freeze.
  2. `HttpSource::seek` refused `SeekFrom::End`, so the MP4 demuxer could not
     jump to its index and read the whole file instead.
  3. Every demuxer seek opened a new range request (~200 ms each), and MP4
     box skipping alone seeks every ~80 KiB, so opening scanned the file in
     dozens of round trips.
- **Fix:** the stream is **spooled** to a temp file by sequential ranged
  requests — reopened from the current byte while the `Content-Range` total is
  not reached — and decoded from disk. The spool deletes itself when the
  stream is dropped.
- **Verified:** decode 81× realtime, `seek` 0 ms, live playback 10 s of audio
  in 11 s of wall clock, and a mid-run `seek -> 90.0 s` landing exactly and
  continuing at realtime (`cargo run --example play -- <id> 12 90000`).
- **Also learned:** a `reqwest::blocking` client must not be created, used or
  dropped inside a tokio runtime context — it panics with
  `Cannot drop a runtime in a context where blocking is not allowed`. The
  engine owns the blocking client on its own thread, which is why playback is
  unaffected; only an async example hit it.
- **Rule:** never assume a 200/206 body is complete; check the resource length.
- **Follow-up:** play while downloading (progressive spooling) so a 90 s
  spool does not delay the first note.

---

## E-010 — Four-group search overflowed the stack

- **Status:** fixed
- **Area:** rust / network
- **Symptom:** `MusicSearch::all("arijit singh")` aborted with
  `thread 'main' (15668) has overflowed its stack` on the first live run,
  after the same four filters had each succeeded sequentially.
- **Cause:** `tokio::join!` inside one `async fn` polls all four futures on the
  caller's stack. Each music search response is a large, deeply nested JSON
  document, and four parsers nested on the 1 MB main-thread stack overflowed.
  The probe showed the other wrong assumption too: an **unfiltered** music
  search returns songs only (`albums 0, artists 0, playlists 0`), so the four
  groups really are four requests.
- **Fix:** every group runs in its own `tokio::spawn` task (`spawn_group`) and
  the handles are joined; error classification happens inside the task, and a
  task panic becomes a transient `search task failed` error instead of a
  silently empty group.
- **Verified:** live probe now prints
  `all groups: songs 20, albums 20, artists 15, playlists 20 (continuation: true)`
  with no overflow; `cargo test` 67/67 and clippy clean.
- **Rule:** concurrency multiplies stack depth, not just CPU. Fan out response
  parsers into tasks, and check the shape of an API answer instead of assuming
  it returns everything in one document.
- **Limitation observed:** `innertube-rs` leaves `year`, `track_count` and
  `subscribers` as `None` for these cards, so the model keeps them optional
  rather than filling them from a second request.

## E-011 — A real YouTube Opus stream panics the decoder in a debug build

- **Status:** fixed (2026-12-07, DECISION #10) — vendored `opus-decoder` 0.1.1,
  `src/celt/vq.rs` only; panic guard added. **The vendored fix is retired
  (2026-12-08, DECISION #12):** that crate is no longer used, so the patch and
  `vendor/opus-decoder` are gone; this entry stays as the historical record.
- **Area:** rust / network
- **Symptom:** the first real itag 251 stream (audio/webm, Opus, 213 s,
  3 433 755 bytes) spools and opens correctly, then every decode run dies at
  `thread 'main' panicked at opus-decoder-0.1.1\src\celt\vq.rs:118:21:
  attempt to shift left with overflow`, at **7 368 frames = 0.153 s** into the
  track. `cargo test` cannot see it: the 100 s synthetic fixture passes all
  four conformance tests.
- **Cause:** `extract_collapse_mask` builds the anti-collapse mask as a `u8`
  with `mask |= 1 << i` for `i in 0..b`. Short-block counts above 8 push the
  literal past the width of a `u8`, so `1u8 << 8` overflows. The synthetic
  single-tone fixture never reaches that parameter range; real music does, on
  the fourth packet. Debug builds panic. A build without debug assertions would
  wrap instead and silently drop the collapse bit, which can misapply
  anti-collapse on transient frames — not measured here, because a release
  build of this tree was not completed.
- **Fix:** DECISION #10 approved option 1. `vendor/opus-decoder` is the
  crates.io 0.1.1 archive with one change in `extract_collapse_mask`: the mask is
  built in `u32` (`mask |= 1u32 << i`) and cast once at the end, mirroring
  libopus's `unsigned` arithmetic plus `unsigned char` storage. The `=0.1.1` pin
  is unchanged; `[patch.crates-io]` points at the vendor copy, and
  `vendor/opus-decoder/PATCHES.md` states the change. Release builds enable
  overflow checks for this crate, so a wrapping shift cannot pass silently
  again. `core/src/playback/opus.rs` now wraps `decode_float` in
  `catch_unwind`; a decoder panic becomes a permanent error starting
  `opus decoder fault:`, which the engine reports as `Failed` instead of
  crashing. Gates (all on this tree): the real 213 s stream decodes end to end
  (10 226 568 vs 10 226 069 frames, 10.4 ms after pre-skip, whole-file
  −84.9 dBFS, worst second −69.3 dBFS); a loud/percussive stream
  (`hTWKbfoikeg`, 278 s) measures −76.4 dBFS whole-file and −53.3 dBFS worst
  second; a quiet stream (`WNcsUNKlAKw`, 313 s) measures −101.0 and −99.4 dBFS.
  The new 6 s tone-burst fixture (`core/tests/fixtures/opus_transient.webm`,
  152 KB) panics with the unpatched crate at `vq.rs:118` and matches `ffmpeg` at
  −94.6 dBFS with the patch; the full conformance suite passes with
  `INFI_REQUIRE_FFMPEG=1`.
- **Retired by #12:** `rusty-opus` 1.2.1 replaced this vendored crate on
  2026-12-08. There is no local patch to carry, `vendor/opus-decoder` and its
  `[patch.crates-io]` entry are removed, and the conformance suite plus the
  three real streams pass unpatched. The panic guard in
  `core/src/playback/opus.rs` stays.
- **Known divergence:** dense broadband transient content (noise bursts and
  clicks at 64 kbit/s) still differs from libopus after the fix (about
  −37 dBFS whole-file). Steady noise, tone bursts and three real music streams
  match, so this is confined to content where anti-collapse injects noise into
  many collapsed bands; see `docs/upstream/opus-decoder-vq-mask.md`. Opus stays
  out of the production resolve filter until the #2 candidate list lands.
- **Verified:** the same bytes decode cleanly with `ffmpeg -i target/tmp/real.webm
  -f null -` (exit 0, full 213 s), `ffprobe` reports `codec_name=opus`,
  `sample_rate=48000`, `channels=2`; the reported duration matches the player
  response exactly (213 061 ms vs 213 061 ms). So the file is valid and the
  fault was in the decoder, not the stream or the demuxer.
- **Rule:** a synthetic conformance fixture proves the happy path only. A codec
  backend is not done until one real file from the production source has been
  decoded end to end — different content exercises different bitstream
  parameters.

---

## E-012 — Every file looks modified, but nothing changed (CRLF phantom diff)

- Status: fixed
- Area: tooling
- Symptom: `git status` lists 35 modified files on a clean checkout; each one
  shows the same number of insertions and deletions (e.g. 181/181), and
  `git diff` appears to rewrite the whole file.
- Cause: the Windows checkout wrote CRLF into every text file while the blobs in
  the index hold LF. With neither `.gitattributes` nor `core.autocrlf` set, git
  compares bytes and reports every file as changed. `git diff
  --ignore-all-space` still shows them, because CR is not covered by that flag;
  `--ignore-cr-at-eol` removes the diff. `--name-only` keeps listing them even
  with the ignore flag, which makes the count look worse than the diff.
- Fix: `git config core.autocrlf true` in that clone. This normalises on add and
  checkout; nothing in the working tree is rewritten and no file content
  changes. Do not `git add -A` or make a "recovery" commit before doing this —
  it would rewrite line endings for every tracked file.
- Verified: after the config change `git status --porcelain` returns 0 lines;
  `tr -d '\r'` on the working file and `git show HEAD:<file>` are byte-identical
  for every flagged file.
- Rule: when a dirty tree shows equal insertions and deletions per file, check
  line endings before believing it is work.

---

## E-013 — A mid-track seek reports the target plus the pre-seek position

- Status: fixed (2026-12-09, DECISION #14)
- Area: rust
- Symptom: seeking to 60 000 ms after 10 s of playback reports **90 190 ms**,
  and the error grows with the pre-seek position (from 3 s: 63 490 ms).
  Codec-independent: the AAC/MP4 path shows it too. The audio itself lands at
  the target; only the reported clock is wrong.
- Cause: `Engine::position_frames()` returned
  `base_frames + output.frames_played()`, and `frames_played()` is cumulative
  since the output opened. A seek moved `base_frames` to the target but never
  rebased the counter, so the pre-seek frames were added on top.
- Fix: DECISION #14, approach 1. `OpenStream` keeps `seek_base_played`, the
  `frames_played()` value taken after the output is silenced and its queue is
  cleared and immediately before it is reactivated; the callback does not count
  frames while inactive. `position_frames()` now returns
  `base_frames + (frames_played − seek_base_played)`. Every `base_frames` path
  sets the snapshot (live seek, consecutive seeks, paused seek, deferred load
  seek, deferred retry). `frames_played()` is still monotonic and never reset.
- Verified: new tests in `core/src/playback/engine.rs` seek while playing from
  0/3/10 s to 60 s and assert the position 500 ms later is inside
  `[T, T + elapsed + 250 ms]` and never decreases; two consecutive seeks report
  their own targets; a paused seek holds exactly T; a seek to 109 s of 110 s
  still ends; the deferred load seek reports exactly its target. The #9 bounds
  and tests are unchanged. The playing-seek test passed **100/100** consecutive
  runs with the rest of the lib suite in parallel. On the real Opus stream
  (`WNcsUNKlAKw`, 313.90 s), `seek(60_000)` after 10 s of playback reported
  **60 490 ms** at +500 ms (was 70 480), with the first 10 s at
  played/wall **1.0024**. The AAC `play` example sought from 6.6 s to 60 s and
  reported 60.0 s, then advanced in time.
- Rule: a cumulative counter added to a rebased base needs the base's counter
  snapshot too; test seeks from a non-zero, playing position, not only paused
  from zero.

---

## Flake recurrence log — audio-device engine tests

Gate-reliability record for the audio-device flake. The real fix is the
`AudioOutput` test double (measurement consultation filed from #17); until then
every recurrence is recorded here. An entry needs the test name, the first
failure text, and the host state at the time.

| # | Date | Commit | Test(s) | Host state | Outcome |
| --- | --- | --- | --- | --- | --- |
| 1 | 2026-12-11 | `3d17aba` (#16) | `a_refused_stream_is_refreshed_and_loads` | Working tree, full 134-test lib suite in parallel, other engine tests opening devices | Failed once; passed standalone and in the next Tier 2 run. |
| 2 | 2026-12-11 | `54f5d81` (#15) | `a_refused_stream_is_refreshed_and_loads` first, then `a_decoder_error_fails_the_track_instead_of_crashing`, `a_stale_load_never_becomes_the_loaded_track`, `a_new_load_clears_the_intent_of_the_previous_one`, `a_deferred_seek_applied_after_loading_reports_exactly_its_target`, `pause_then_play_during_loading_ends_playing`, `play_before_the_load_finishes_starts_playback` | Working tree, full suite immediately after a clippy run; host busy | First failure `Loaded must arrive after a refresh: [State(Loading)]`; the panic held the device and six engine tests failed behind it. Two full reruns green (148/148). |
| 3 | 2026-12-11 | `54f5d81` (#15) | Same seven tests | Fresh clone in `opus-eval\tier2`, own target dir, `CARGO_BUILD_JOBS=2`, host still loaded from the build | Same first failure and the same six cascades; the test passed standalone in 2.15 s and the full clean rerun was 148/148. |
| 4 | 2026-12-13 | `3f171be` + #19 tree | `seek_from_a_playing_stream_reports_target_plus_elapsed_only` | Working tree, full 171-test lib suite in parallel, immediately after a clippy run | First failure `the fixture must load; state is Loading`; the whole lib run took **1162.83 s** but that was the ytdlp deadline test's unbounded `powershell` probes (issue #25), not the device. The test passed standalone in 3.92 s and the next full run was 171/171 in 58.22 s. |
| 5 | 2026-12-13 | `4d35c85` fresh clone, and `3f171be` fresh clone | The seven `playback::engine` loading tests, plus `streaming::ytdlp::tests::oversized_stdout_is_transient` | Clean checkout at `C:\Users\aryan\Documents\opus-eval\tier2-19`, own target dir, `CARGO_BUILD_JOBS=2`, while Windows Defender ran a scheduled scan (`MpCmdRun` running, `MsMpEng` at ~4.5 k CPU-seconds) and the host reported 18% CPU | Five red runs in a row: one to three device tests (`the fixture must load; state is Loading`) and, in four of them, `oversized_stdout_is_transient` failing with `[transient:streaming] yt-dlp exceeded its 15000 ms deadline`. **Not a #19 regression:** the same suite at `3f171be` (before #19) was red on the same two names. The fake itself takes 6.8–8.0 s on this host now (measured `timing-big.cmd`), so a 15 s deadline has little headroom under a Defender scan. Once the scan finished every run was green: standalone device test 4.36–5.28 s, standalone ytdlp test 7.39 s, full clone suite **171/171** in 54 s (lib 18.31 s). Combined with the marker assertion and the unbounded `powershell` probes, this is consultation **#25**. |
| 6 | 2026-12-13 | #18 measurement batch (`9efb136` era) | `loader_cancel::cancelling_a_load_ends_the_loader_and_leaves_no_spool` | Full-suite runs on the dev host; Windows reuses process ids quickly, so a spool left by an interrupted earlier run (or an orphaned process from the contaminated measurement batch) carried this binary's pid prefix | The old starting assertion (`this binary must start with no spool files of its own`) failed before the test did any work — 1 of 20 full runs. Fixed in the #23 commit: snapshot-diff assertion (a stale-fixture file is created pre-action and the test still passes; deliberately breaking `Spool`'s drop cleanup makes it fail, verified uncommitted and reverted). Consultation #23. |
| 7 | 2026-12-13 | `3f171be` + #19/B3.3 trees | `streaming::ytdlp::tests::a_deadline_kills_the_fake_and_leaves_no_completion_marker`, `oversized_stdout_is_transient` | Dev host under load, including a Windows Defender scheduled scan; cold `powershell.exe` took 6.8–8.0 s to start | Marker assertion failed when the bounded-at-10 s tree-kill helper was slow (the documented behaviour allows the grandchild to outlive a helper killed at its bound); `oversized_stdout_is_transient` hit the 15 s tool deadline while its PowerShell fake started. Unbounded `powershell`/WMI polling once stretched a lib run to 1162.83 s. Fixed in the #25 commit: kill-helper outcome is observable, assertions follow the documented guarantee, probes are `tasklist`-based with 5 s limits and ≤10 s polling, 60 s per-test budget in `IMPLEMENTER.md`. Consultation #25. |

Known pattern: the first failure is the signal — the device open misses the
test's 10 s event window when several tests contend for it. The panic then
leaves the engine's device open, so the later failures in the same run are
collateral, not independent bugs. Judge a red run by its first audio failure and
always rerun standalone before treating it as a regression.

Cheap mitigations in place (not the fix): `test_support::audio_device()` now
recovers the guard from a poisoned lock with a regression test, so one panic
cannot fail every later device open; the engine tests are serialised per
changed path by the Tier 1 table.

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
