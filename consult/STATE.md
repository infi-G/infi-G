# INFI-G — State Snapshot for the Senior Consultant

Snapshot: 2026-12-07, end of session 15.
Repo: `infi-G/infi-G` (**public**), branch `main`, MIT, no GPL/AGPL code.
Trail: `docs/HANDOFF.md` (sessions, newest first), `docs/BUILD-PLAN.md`
(milestones), `docs/ERRORS.md` (every real failure + fix), `docs/API_DECISIONS.md`
(dependency/licence/architecture decisions).

## What the product is

A free, open-source music player: Windows first, Android second. Rust core +
Compose Multiplatform UI. Guest mode must be fully functional; login only adds
features (playlist import, scrobbling, private playlists).

## Position

| Milestone | Status |
| --- | --- |
| M0 workspace + core skeleton | complete, verified |
| M1 streaming resolve + Windows playback | **complete**: resolve, progressive spool, decode, seek, refresh and Opus on real streams verified (#4/#8/#9/#10) |
| M2 search | **network + local half built**: suggestions, songs + videos merge, pagination, local FTS fallback, offline prefix cache; UI-side debounce/cancellation, play-from-dropdown and album/artist/playlist groups open |
| M3 home feed | not started |
| M4 library/playlists/queue | queue state machine done (`playback::queue`, 12 tests); library and playlists not started |
| M5 lyrics/metadata | not started |
| M6 downloads/scrobble/settings | not started (FFmpeg CLI already installed for transcode) |
| M7 Compose desktop shell | not started |
| M8 Android | not started — **no Android SDK on this machine** (`ANDROID_HOME` empty) |

## What exists in code

| Path | Contents |
| --- | --- |
| `core/src/error.rs` | four-way classification (transient / permanent / auth / not-found), `with_retry` retries only transient |
| `core/src/quality.rs` | four quality tiers, overrides, `detect_tier(ram_gb, cores, has_gpu)` |
| `core/src/logging.rs` | rotating logs, `errors.log` mirror, crash dumps, panic hook |
| `core/src/db/` + `migrations/0001_initial.sql` | dual SQLite pools (1 writer, N readers), full schema incl. FTS5 |
| `core/src/streaming/cache.rs` | `stream_cache`, 4 h TTL, expired = miss, `invalidate`, `prune_expired` |
| `core/src/streaming/resolve.rs` | `Client::CHAIN`, `StreamSource` trait, `ResolveChain` (cache → WEB_REMIX → ANDROID_VR → yt-dlp), `refresh` for 403 |
| `core/src/streaming/innertube.rs` | both InnerTube clients on one session, per-request client identity, MP4/AAC filter |
| `core/src/streaming/search.rs` | `MusicSearch`: music suggestions, song search with continuation, `SearchHit` mapping, duration parsing |
| `core/src/streaming/search_service.rs` | `SearchService`: network search with local FTS fallback, 0 ms local paint, bounded prefix/query cache |
| `core/src/db/search.rs` | `search_local`: FTS5 query with quoted tokens, prefix match, bm25 ranking — the offline half of the search chain |
| `core/src/playback/queue.rs` | `Queue`: order, shuffle (seeded, reproducible), repeat off/all/one, next/previous with the 3 s rule |
| `core/src/playback/decoder.rs` | spools a resolved URL to a temp file via sequential ranged requests, hands the stream over after the first fragment and decodes while the rest arrives (M1.5) |
| `core/src/playback/convert.rs` | channel folding + rubato resampler to the device rate |
| `core/src/playback/output.rs` | cpal/WASAPI stream, 2 s queue, pause via `set_active`, frames-played clock, volume |
| `core/src/playback/engine.rs` | `Player` handle + engine thread: commands in, events out, exact seeks, 250 ms progress |

Examples: `resolve` (URL only), `play` (live playback + optional seek), `probe`
(session error chain).

## Verified this session (numbers, not adjectives)

- `cargo check --all-targets` clean; `cargo test` **125/125** (119 lib, 1 loader
  cancellation, 4 Opus conformance, 1 Opus throughput); `cargo clippy
  --all-targets -- -D warnings` clean. The Opus gate is run as
  `INFI_REQUIRE_FFMPEG=1 cargo test -p infi-g-core --test opus_conformance`
  and in release (`cargo test --release --test opus_conformance`), because the
  vendored decoder has overflow checks on in release (DECISION #10).
- Search chain (M2): `SearchService` answers from the local FTS index when the
  network fails (`local: true`), keeps the network error when the library has
  no match, serves a cached prefix while offline, and never calls the network
  for an exact cached query. Eight tests; live `search` example prints
  `local paint: 0`, 6 suggestions, and `20/20/10/20` groups with
  `local: false`.
- Progressive spooling (M1.5): the loader hands the stream over once
  `FIRST_AUDIO_BYTES` (128 KiB) is on disk and keeps downloading; live
  `cargo run --example play -- dQw4w9WgXcQ` reports `loaded after 1.33 s` with
  `262 144` bytes spooled (the full 3.45 MB download takes ~3.2 s on this link),
  and playback advances while the loader is still writing. Tests:
  `a_partial_spool_decodes_before_the_download_finishes`,
  `a_read_at_the_written_edge_waits_and_resumes`,
  `a_seek_past_the_downloaded_edge_is_deferred_not_fatal`.
- Opus seek, four targets (10.0, 45.5, 90.0, 99.0 s): placement **-96 frames
  (-2.00 ms)** at every one, first 80 ms within -72.2 to -73.2 dBFS; the
  engine's reported position is the target exactly (DECISION #9).
- Live resolve of `dQw4w9WgXcQ` via `web_remix`; range request answers
  `206 Partial Content`.
- Live playback: `loaded: 213.1 s at 48000 Hz, 2 ch`; position 1.0 → 10.0 s over
  ~11 s wall clock.
- Live seek: `seek -> 90.0 s` lands exactly, playback continues in time.
- Decode throughput: the 100 s 12 kbit/s fixture stays above the 10× throughput
  test; a real 136 kbit/s stream decodes at **0.90-1.10× realtime** in release
  (194-237 s for 213 s) — see the risk below. Seek 0 ms (local spool).
- Output clock 1.00–1.01× realtime; resampler unit test: 400 ms of 44.1 kHz →
  ~19 200 frames at 48 kHz.
- Refresher adapter: a still-valid dead cache row is replaced by exactly one
  chain call (`the_adapter_returns_the_refreshed_url_and_replaces_the_dead_row`),
  and `resolve` on the same row returns the dead URL without touching the
  source (`resolving_instead_of_refreshing_returns_the_dead_url`).
- Deadline pinned at 20 s and the smoke probe uses it
  (`the_production_deadline_is_twenty_seconds_and_the_probe_uses_it`).
- The engine still answers Stop after a refresh failure
  (`the_engine_still_answers_stop_after_a_refresh_timeout`).
- Opus (DECISION #4): full 100 s fixture decodes to 4,800,024 frames against
  4,800,000 from ffmpeg (`-67.4 dBFS` at a 2-frame offset); seek to 90 s lands
  2 ms early with the first 80 ms matching the continuous decode at
  `-73.2 dBFS`; throughput **14.3× realtime** in a debug build. Real itag 251
  streams (DECISION #10): `dQw4w9WgXcQ` whole-file -84.9 dBFS / worst second
  -69.3; `hTWKbfoikeg` -76.4 / -53.3; `WNcsUNKlAKw` -101.0 / -99.4, all inside
  20 ms sample-count error. The new transient fixture panics on the unpatched
  crate and matches at -94.6 dBFS with the vendored fix.
- `Play` sent while a load is still running is remembered and applied when the
  loader hands the stream over (issue #11): `play_before_the_load_finishes_starts_playback`,
  and the live example reaches `playing` and advances after `load(); play()`.
- Exhausted chain: every source failing transiently is a **Transient** error
  (DECISION #7), in both mixed orders, with each source called once; the engine
  carries that same error into `Failed`
  (`an_exhausted_chain_reaches_the_engine_as_transient`).

## Not verified (say so, do not imply otherwise)

- **No human has heard the output.** The evidence is the frames-played clock and
  the absence of stream errors; the audio device exists (48 kHz, 2 ch).
- No UI exists yet, so nothing is verified through Compose or UniFFI.
- Nothing Android-related has been built (no SDK).
- yt-dlp fallback source is not implemented; only two InnerTube clients are.
- A 403/410 during stream acquisition now refreshes through the mandatory
  refresher (DECISION #6) and resumes at the next unwritten byte. A real URL
  expiry cannot be forced on demand, so the live path is **unverified**;
  synthetic 403/410 paths are covered by tests.
- Opus real streams now decode (DECISION #10, E-011): the panic is fixed by the
  vendored `u32` mask, and the panic guard turns any future fault into
  `opus decoder fault: …` / `Failed` instead of a crash. What is **not** proven:
  (a) playback headroom — release decode of real music measures 0.90-1.10×
  realtime, so a slower machine would stutter; (b) dense broadband transient
  content (noise bursts at 64-128 kbit/s) does not track ffmpeg's native
  decoder (-37 to -41 dBFS), because anti-collapse noise is
  implementation-defined (ffmpeg-native vs libopus themselves differ by
  -40.4 dBFS there); real music and tone bursts do track. The production
  resolve filter is still MP4/AAC (the #2 candidate list is not built).

## Decisions already taken (details in `docs/API_DECISIONS.md`)

1. Windows first; Android after the desktop player works.
2. Naming: display `Infi-G`, identifier `infi-G` (crate, `infi-g.log`).
3. Streaming resolver: `innertube-rs` 0.12.0, vendored, one local patch
   (`.http1_only()`) because YouTube resets HTTP/2 from non-browser clients.
4. Decode: **symphonia** (pure Rust) now; FFmpeg LGPL shared build vendored in
   gitignored `vendor/ffmpeg` for a later backend. MPL-2.0 is allow-listed for
   unmodified symphonia only, with `LICENSES/MPL-2.0.txt` and `LICENSES/NOTICE`
   (DECISION #1); Opus will come from the pure-Rust `opus-decoder` crate.
5. Output: **cpal 0.15** (WASAPI shared mode), resampling done in-house.
6. Stream input: **spool to temp file, decode from disk** (demuxer needs the
   index; network seeks were ~200 ms each).
7. Format preference: **MP4/AAC only**, approved as a temporary narrowing on
   2026-12-04 (DECISION #2) and repaid by the candidate list + Opus decoder
   before M4.

## Fallback chains as they exist today

- **Resolve** (implemented): cache hit → `WEB_REMIX` → `ANDROID_VR` → `yt-dlp`
  (declared, not implemented). Transient failures advance, permanent ones stop.
- **Playback** (implemented, no chain yet): the engine has one path — spool,
  decode, output. There is no fallback if the decoder rejects a format; it
  reports a permanent error. Q2/Q4 decide whether that is acceptable.
- **Lyrics / metadata / home** (not implemented; chains described only in the
  project notes): YTM → lrc.red → Unison → LRCLIB → lrcmux → plain, and
  Deezer → iTunes → MusicBrainz → CAA.

## Debt register (repayment trigger in brackets)

1. ~~First note waits for the full spool~~ — **repaid** (M1.5): the loader
   hands the stream over after the first fragment and the decoder reads the
   spool while it grows; first audio is ~1.4 s live on the measured link.
2. ~~An in-flight download cannot be cancelled~~ — **repaid** by DECISION #8:
   the loader checks one cancellation flag between range requests.
3. ~~A crash leaves `infi-g-stream-*.m4a` in temp, because cleanup runs only on
   drop~~ — **repaid**: `decoder::sweep_orphan_spools` runs at engine start and
   deletes spool-shaped files older than 24 h (the M1.5 threshold), so a live
   instance's fresh spool is never touched.
3a. **Opus cannot meet the decode budget**: measured 2026-12-07 at 1.84-1.97x
   (30 s bursts), 0.53x (sustained whole file) and 0.64-1.00x end-to-end, against
   the 10x criterion. Consultation **#12** asks whether to hold Opus; the
   recommendation is to keep it in the tree but never offer it in the candidate
   list, shipping #2 AAC-only. This supersedes the "0.90-1.10x" note below.
3a-old. Format chain narrowed to MP4/AAC, approved temporary on 2026-12-04.
   The Opus decoder half is **done** (DECISION #4) and real streams decode
   (DECISION #10), carried as a second vendored patch; the candidate list that
   offers Opus second is still owed **before M4**. New risks from #10: release
   decode of real 136 kbit/s music measures 0.90-1.10× realtime, and dense
   broadband transients do not match ffmpeg's native decoder (anti-collapse
   noise is implementation-defined). Repayment: profile/optimise or move Opus
   to a hold before the #2 list ships it.
3b. ~~No re-resolve on a 403 during playback~~ — **repaid** (DECISION #6):
   `StreamRefresher` is mandatory on `Player::start`, 403/410 only, at most two
   refreshes. Not yet exercised against a real expiry (see above).
3c. ~~An in-flight refresh blocks the engine thread for up to 20 s~~ —
   **repaid** by DECISION #8: spool, refresh, probe and decoder construction run
   on a cancellable loader thread; Stop is answered well inside 250 ms.
3e. A seek past the downloaded edge waits for the sequential download to reach
   the target (live: 7.28 s to 90 s of a 213 s track) instead of fetching that
   range. Today the target is remembered, the output stays silent while it
   waits, and playback resumes there once the download reaches it; a long
   recording would wait much longer. Trigger: **M4 or the first scrubbing UI**
   — a seek beyond the downloaded range needs a ranged fetch at the target
   (#11).
3d. Opus seek placement is within one packet (measured 2 ms early), not
   sample-exact; the reported position is exact. Repayment triggers, any one:
   (a) a measured placement error above 10 ms on a real YouTube Opus stream;
   (b) a feature needing sub-packet seek alignment; (c) a lyrics or position
   lag traced to seek placement (DECISION #9).
4. ~~`ARCHITECTURE.md` does not exist~~ — **repaid**: `consult/ARCHITECTURE.md`
   and `consult/PROJECT.md` are the only authoritative copies (DECISION #5).
5. Output is F32-only; devices that expose I16 mix formats are rejected with a
   clear error.
