# infi-G — Agent Handoff & History

Living document. **Read this first, update it last, every session.**
Newest entry on top. Keep entries short: what changed, what was decided, what
is next, and what is blocking.

Related docs:

- `docs/BUILD-PLAN.md` — milestones and scope.
- `docs/ERRORS.md` — error/solution log (every failure, with the fix).
- `docs/API_DECISIONS.md` — dependency and license decisions.
- `refs/` — design references (scratch, may stay untracked).

---

## 2026-12-02 — Session 1: workspace + core skeleton

### Built

- Rust workspace at repo root; single member crate `core` (`infi-g-core`).
- `core/src/error.rs` — four-way error classification (`Transient`,
  `Permanent`, `Auth`, `NotFound`), `ErrorSource`, `AuthAction`, and the
  `with_retry` wrapper that retries only transient failures.
- `core/src/quality.rs` — `QualityTier` (Performance/Balanced/High/Ultra),
  per-feature overrides (`QualityConfig`), pure `detect_tier(ram, cores, gpu)`.
- `core/src/logging.rs` — rotating `infi-g.log` (1 MB × 5 Android, 5 MB × 5
  Windows), dedicated `errors.log`, crash dump per panic, `install_panic_hook`.
- `core/src/db/mod.rs` — 1 writer + N read-only SQLite pools (WAL, busy
  timeout, non-blocking reader), embedded migrations.
- `core/migrations/0001_initial.sql` — full schema from the storage spec:
  tracks + FTS5, stream/lyrics/search/home caches, play history, playlists,
  imported tracks, accounts, settings, downloads.
- Core tests: retry semantics, quality detection/overrides, log rotation and
  error mirroring, migration + FTS round-trip.

### Verified

- `cargo check` clean, `cargo test` 11/11 pass, `cargo clippy --all-targets -- -D warnings` clean.
- schema applied to a real temp database; FTS5 triggers matched "dil" from the
  inserted track, so FTS5 is available in the bundled SQLite build.

### Decisions

- Project name is **infi-G** everywhere. The old notes say "Nanobeats"; that is
  a codename in the spec only. Log file is `infi-g.log`.
- Platform facts are passed **into** the core (`detect_tier` takes RAM/cores/
  GPU) so detection is testable and the core stays free of platform crates.
- Hand-rolled logging instead of `tracing-appender`: rotation size, error
  mirroring and crash naming must agree with the spec exactly.
- Dual SQLite pools instead of a single pool, per the corrected spec (23× P99
  improvement).
- No Compose or Android project yet: `ANDROID_HOME` is unset on this machine
  and no Android SDK is installed, so Gradle builds cannot be verified. Windows
  is the first target.

### Next

1. Streaming resolver module: `innertube-rs` client selection
   (WEB_REMIX → ANDROID_VR), `stream_cache` TTL handling, 403 re-resolve.
2. Playback engine on Windows (FFmpeg/libmpv decision pending — see
   `API_DECISIONS.md`).
3. Queue state machine + shuffle/prev/track-ended rules.
4. Search: suggestion endpoint + 80 ms debounce + local FTS fallback.
5. Then the Compose Multiplatform shell (desktop first).

### Blocked / open questions

- **Android SDK missing.** Needed before any Android build. Install Android
  Studio (or command-line tools) or confirm Windows-only for now.
- **Audio engine choice** — FFmpeg (`ffmpeg-next`) vs libmpv vs Media3 per
  platform. Needs a decision before playback code lands.
- Naming inside the UI: confirm "infi-G" is displayed everywhere (including
  "infi-G" vs "Infi-G" casing in window titles).
- Whether `refs/` (design images) should be committed; currently untracked.

---

## How to resume

1. `cd Documents/infi-G`
2. Read this file, `docs/BUILD-PLAN.md`, `docs/ERRORS.md`.
3. `cd core && cargo check && cargo test`
4. Take the first unchecked item in **Next**, implement it with tests, then
   update this file and `docs/ERRORS.md`, then commit.
