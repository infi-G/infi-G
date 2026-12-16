# infi-G — Build Plan

Scope: free, open-source music player for **Windows first, Android second**.
Rust core + Compose Multiplatform UI. MIT, no GPL. Guest mode is always
100% functional; login only adds features.

Spec sources live in `C:\Users\aryan\Notes` (read them, do not copy GPL code
from reference projects).

---

## Work order (Roadmap v1, owner-approved 2026-12-07)

Backend first. The backend track runs **B1 → B7 in this order**; **UI
implementation starts after B7**. Design work only (brief, reference board,
design system, mockups) may run in parallel and needs no agent code.

Each backend item B1–B6 that adds a dependency, a schema, a public API, a build
tool or infrastructure (for example CI, the yt-dlp sidecar, credential storage
for imports) starts with a `consultation-needed` issue. Items that add none of
these are implemented against their written exit criteria and reported.

**Status, 2026-12-08:** B1.1 (Opus decoder evaluation) is **done** (DECISION
#12) and #12/#13 wait on `REVIEW`. B1.2 and B1.3 are next and wait for the
owner's next DECISION; B2–B7 are not started. Nothing is in progress while that
ruling is pending.

### B1 — Close M1

The #12 outcome (Opus decoder and seek pre-roll), the AAC-first
candidate-format list (#2), and the yt-dlp last-resort source.

Exit criteria (from M1/M1.5):

- The resolve chain `cache → WEB_REMIX → ANDROID_VR → yt-dlp` is fully
  implemented; every source is covered by the existing classification and
  refresh rules (DECISION #6, #7).
- The candidate list offers **AAC first, Opus second**; the temporary MP4/AAC
  narrowing is repaid.
- A real Opus/WebM stream plays with correct duration and seek, and the Opus
  conformance, throughput and seek gates stay green (DECISION #4, #12).
- First audio within 2 s of `Load` on the 3.4 MB sample, Stop/Pause/Load
  answered within 250 ms, and a seek past the downloaded edge waits instead of
  failing (M1.5, DECISION #8).

### B2 — Online safety nets

A resolver health check, CI on GitHub Actions, and a written upgrade routine
for the vendored `innertube-rs`.

Exit criteria:

- The health check reports per-source health without turning into a request
  storm, and classifies failures the same way the resolve chain does.
- CI runs `cargo check --all-targets`, `cargo test` and
  `cargo clippy --all-targets -- -D warnings`, plus the Opus conformance gate,
  on every push to `main`.
- `docs/API_DECISIONS.md` (or an equally authoritative doc) carries the
  step-by-step `innertube-rs` upgrade routine, including re-applying
  `.http1_only()` (E-005) and rerunning the live resolve probe.

### B3 — Discovery backend

The remaining M2 groups and the M3 home feed: browse, charts, moods/genres,
region handling, shelf paging, and stale-while-revalidate.

Exit criteria (from M2/M3):

- Albums, artists and playlists already join songs and music videos in the
  parallel four-group search (live `20/20/10/20`); B3.1 completed their
  continuation pagination and local fallback, so a network failure keeps the
  same semantics for all four groups (playlists local-empty until M4).
- The local FTS fallback, first paint and prefix cache from M2 keep their
  existing semantics (`local` marks a local answer; the network answer wins).
- `browse("FEmusic_home")`, charts and moods/genres return a shelf model with
  paging (✅ B3.2: shared `ShelfFeed` model in `streaming::browse`, at most 5
  pages per call, unknown shelves skipped/counted/logged); region handling
  (`gl` + `formData.selectedValues`, never written back) and the
  stale-while-revalidate `browse_cache` landed in B3.3.
- Stale-while-revalidate serves the cached shelf while refreshing it, and a
  failure leaves a usable cached or empty `offline` state. (✅ B3.3)

### B4 — M5: lyrics + metadata

Lyrics and metadata chains, caching, and the owner's parallel selection rule.

Exit criteria (from M5):

- Lyrics use the rule below; the first provider being slow must not make total
  time the sum of the providers, and a candidate whose length differs beyond
  the limit is rejected.
- At most one request per provider per track; a rate-limit signal is honoured;
  if nothing passes, no lyrics are shown rather than wrong lyrics.
- The winner and the next-best are cached in `lyrics_cache`;
  line-level and word-level rendering data is preserved.
- Metadata merges Deezer → iTunes → MusicBrainz → CAA with ISRC matching, and
  never invents a field from a second request without recording the source.

### B5 — M4 backend

Library, playlists, queue persistence, accounts and imports.

Exit criteria (from M4):

- The queue state machine (shuffle, 3 s previous rule, track-ended +
  scrobble) persists across restarts.
- Local playlists CRUD, liked songs and recently played work without login.
- Import from Spotify / YTM / Apple / Tidal / Subsonic / Jellyfin sits behind
  its own account status, and a missing or failed account never breaks the
  local library.

### B6 — M6 backend

Downloads, scrobbling and the settings model.

Exit criteria (from M6):

- The download pipeline transcodes or copies with FFmpeg, embeds metadata and
  verifies the result.
- ListenBrainz is primary, Last.fm secondary, with an offline queue.
- The settings tree covers quality, log export and the crash-report dialog
  model.

### B7 — Core facade review and freeze

Public types and the error envelope are reviewed and frozen **before any UI
binding exists**.

Design rule: the facade consists of plain data types and commands only, usable
from any binding technology.

Exit criteria:

- No UI or Gradle files exist in the repository before the B7 REVIEW.
- The facade exposes plain data types (no lifetimes, no generics, serde-able)
  and commands, plus the error envelope; FFI concerns stay outside the core.
- B1–B6 are reported; the public surface is frozen, and later changes need a
  new DECISION.

Status (2026-12-16): DECISION #32 landed in two steps — `Core` composition
root + Core-only harness, then the five-export JSON C-ABI adapter and the
`pub(crate)` demotion (test-knob-gated integration surface). Remaining public
surface is listed in `docs/FACADE-INVENTORY.md`; the status becomes FROZEN
only after the senior REVIEW. The `desktop/` spike exists as an
owner-directed experiment (mock state; number reporting only) and does not
wire the real backend until the freeze is accepted.

After B7: the UI stack spike, M7 and M8.

---

## Milestones

### M0 — Workspace + core skeleton ✅

**Status:** complete, verified.

- Rust workspace, `core` crate.
- Error classification + retry wrapper.
- Quality tiers + overrides + detection.
- Rotating logs, `errors.log`, crash dumps, panic hook.
- SQLite dual pools + initial schema + FTS.
- Docs: handoff, errors, API decisions, this plan.

Done when: `cargo check`, `cargo test`, `cargo clippy -D warnings` pass.

### M1 — Streaming resolve + Windows playback ✅

**Status:** complete.

- `innertube-rs` client chain: `WEB_REMIX` → `ANDROID_VR`. ✅
- `stream_cache` read/write with TTL; 403 mid-playback re-resolve. ✅
- Audio engine on Windows: symphonia decode + cpal/WASAPI output, spooled
  stream input, resampling to the device rate. ✅
- Position/duration events (`PlayerEvent`), seek, pause, volume. ✅
- Error paths: geo-block, removed track, network drop, expired URL. ✅
- Re-resolve on a 403 *during* playback: **implemented** (DECISION #6) — the
  engine's mandatory refresher invalidates and re-resolves, then resumes at the
  next unwritten byte.
- Remaining M1 work is scheduled as **B1**: the AAC-first candidate list and
  the yt-dlp last-resort source.

Spec: `1 Streaming Playback`, `10 Final Summary`.

### M1.5 — Progressive spooling ✅

**Status:** complete.

Approved as the repayment for DECISION #3: spool-then-play ships in M1, and
these exit criteria close the debt before M4 starts.

- **First audio within 2 s of `Load` on the 3.4 MB sample over the link where a
  full spool takes about 6 s.** ✅ Live: `loaded after 1.33 s` with 256 KiB
  spooled (full download ~3.2 s on the test link).
- **Stream acquisition runs on a cancellable loader thread (DECISION #8).** ✅
- **Stop, Pause and Load are answered within 250 ms while a download or a
  refresh wait is in flight.** ✅
- Stop and Load cancel an in-flight download within 250 ms. ✅
- **Seeks inside the downloaded range stay local.** ✅ A seek past the edge
  waits for the download and returns deferred if a command interrupts it; it
  never fails the track.
- The refresher contract from #6 still holds.
- **Orphan spool files older than 24 h are swept at engine start.** ✅ The
  sweep runs on the engine thread before the command loop and only touches
  `infi-g-stream-*.m4a` files past the age threshold, so a second live
  instance is never affected.

### M2 — Search

**Status:** backend half built; UI-side work moved to M7.

- Suggestion endpoint + parallel search merge. ✅ endpoint
  (`MusicSearch::suggestions`); ✅ four tasks merged into `SearchResults`;
  songs + music videos deduped; continuation pagination for songs, albums,
  artists and playlists (B3.1). Live: songs/albums/artists/playlists
  `20/20/10/20` on first pages; group second pages verified live in B3.1
  (`love`: albums/artists/playlists p1/p2 20/20).
- **Local FTS fallback when offline; prefix cache.** ✅ query
  (`db::search_local`, quoted tokens, prefix on the final token, bm25 ranking);
  ✅ wired through `SearchService` — `all`/`songs`/`albums`/`artists` fall back
  to the library when the network fails and mark the answer `local` (playlists
  fall back to an empty `local` group until M4), `local()` is the 0 ms first
  paint; ✅ prefix cache with a TTL for suggestions and results
  (`cached_suggestions`/`cached_results` name the prefix they answered from).
- The search UI items — 80 ms debounce, request cancellation and play
  straight from the dropdown — are part of **M7**, not the M2 backend.

Spec: `4 Search`.

### M3 — Home feed + browse

**Status:** browse backend built (B3.2 shelf model + B3.3 region/cache in
`streaming::browse`); "Listen again" from play history still later.

- `browse("FEmusic_home")`, charts, moods/genres. ✅ B3.2 (one shared shelf
  model, paging capped at 5 pages/call; live home 9 shelves/93 items, charts
  3/50, moods 2/50).
- Local "Listen again" from play history; region handling
  (`gl` + `formData.selectedValues`). ✅ region in B3.3 (stored setting,
  else system locale per request, never written back); Listen again later.
- Shelf model + paging; ✅ paging in B3.2. Stale-while-revalidate ✅ B3.3
  (`browse_cache`, home 15m/7d, charts 1h/7d, moods 24h/30d).

Spec: `5 Recommendation Home Feed`.

### M4 — Library, playlists, queue

**Status:** queue state machine done; library and playlists not started.

- Queue state machine, shuffle, prev (3 s rule), track-ended + scrobble. ✅
- Local playlists CRUD; liked songs; recently played.
- Import from Spotify / YTM / Apple / Tidal / Subsonic / Jellyfin
  (each behind its own account status).

Spec: `6 Account Login Playlist Extraction`, `## 7'S CONTINUATION` §25.

### M5 — Lyrics + metadata

**Status:** not started (backend scheduled as **B4**).

- Lyrics chain: YTM → lrc.red → Unison → LRCLIB → lrcmux → plain, fetched
  under the rule below.
- Line-level and word-level rendering; cache in `lyrics_cache`.
- Metadata chain: Deezer → iTunes → MusicBrainz → CAA; ISRC matching.

**Lyrics rule (owner-approved 2026-12-07):** Cache first: a cached winner for
this track is used without any request. On a miss, ask every provider in the
chain at the same time, each with its own timeout and the whole fan-out under
one deadline. Score every candidate that comes back and keep the best:
audio-length match ranks first (the track's audio length against the
candidate's stated or implied length), then timing detail (word-level over
line-level over plain text), and the chain order from the owner's notes only
breaks ties. A candidate whose length differs from the audio by more than a
limit is rejected. If nothing passes, show no lyrics rather than wrong lyrics.
Cache the winner and the next-best. The audio length is the resolved stream's
duration when it is known, and the track's metadata duration until then. The
numbers (provider timeouts, overall deadline, length limit, grace window, early
accept) are fixed by the M5 DECISION, with tests.

**Politeness rule (recorded with the lyrics rule):** a descriptive
User-Agent, at most one request per provider per track, no retries beyond the
transient rule, and any rate-limit signal is honoured.

Spec: `2 Lyrics`, `3 Metadata`.

### M6 — Downloads + scrobbling + settings

**Status:** not started (FFmpeg CLI already installed for transcode; backend
scheduled as **B6**).

- Download pipeline (FFmpeg transcode/copy, metadata embed, verification).
- ListenBrainz primary, Last.fm secondary, offline queue.
- Settings tree, quality UI, log export, crash report dialog.

Spec: `## 7'S CONTINUATION` §24, `9 Scrobbling`, `10 Final Summary`.

### M7 — Compose Multiplatform shell (desktop)

**Status:** not started. **UI implementation starts after B7.**

- Sidebar, mini player, Now Playing, library, search, settings.
- Search UI: 80 ms debounce, request cancellation, play straight from the
  dropdown.
- Dynamic color from album art, Haze, staggered shelves, reduce motion.
- WCO title bar + tray + taskbar playback.

Spec: `7 Design UI`, `Custom Window Frame`, `System Tray`.

### M8 — Android

**Status:** not started — no Android SDK on this machine.

- Compose Android + MediaSessionService (background playback).
- Onboarding (3 screens), permissions, quality auto-detect, deep links.
- Requires an Android SDK on the build machine (see `ERRORS.md` E-002).

Spec: `7 Design UI` §6a, `10 Final Summary`.

---

## Verification gate (every milestone)

```bash
cd core && cargo check && cargo test && cargo clippy --all-targets -- -D warnings
```

UI milestones additionally build via Gradle once the SDK/toolchain is present.
Never mark a milestone done when a check was skipped.
