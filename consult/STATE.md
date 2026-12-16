# INFI-G — State Snapshot for the Senior Consultant

Snapshot: 2026-12-13, session 27 (senior REVIEW follow-ups #21/#23/#25, #18 measurement).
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
| M1 streaming resolve + Windows playback | **complete**: resolve, progressive spool, decode, seek, refresh and Opus on real streams verified (#4/#8/#9/#10/#12) |
| M2 search | **backend half built**: suggestions, four-group parallel search (songs + videos, albums, artists, playlists; live `20/20/10/20`), continuation pagination for all groups, local FTS fallback for songs/albums/artists (playlists empty `local` until M4), offline prefix cache; the UI-side debounce/cancellation/play-from-dropdown moved to M7 |
| M3 home feed | **browse backend built (B3.2+B3.3 complete)**: `streaming::browse` shared shelf model for home/charts/moods-genres, region resolution (never written back), `browse_cache` stale-while-revalidate, plus the local Listen-again shelf from play history (#30 follow-up) |
| M4 library/playlists/queue | **B5 done** (#30): library store (tracks/playlists/liked/recents), queue persistence across restarts, track-ended history + pending scrobble events for B6, account-status imports (Spotify/YTM/Subsonic/Jellyfin; Apple/Tidal not_configured) |
| M5 lyrics/metadata | **B4 done** (DECISIONS #28/#27/#29): lyrics model+cache, parallel scored lyrics fan-out, and the metadata chain (Deezer/iTunes/MusicBrainz → CAA) with `metadata_cache`; next waits for the next DECISION (no B5) |
| M6 downloads/scrobble/settings | **B6 done except Last.fm** (DECISION #31): download pipeline (FFmpeg CLI + verify), ListenBrainz drain of the B5 outbox, settings model + log export + crash-report data; Last.fm deferred (no registered API key) |
| M7 Compose desktop shell | not started |
| M8 Android | not started — **no Android SDK on this machine** (`ANDROID_HOME` empty) |
| Work order | **UI implementation starts after B7**; backend B1–B7 first (Roadmap v1, owner-approved 2026-12-07) |

Open now: senior REVIEWs ACCEPTED #18/#19/#20/#21 with follow-ups done
(#21 region fix, #23 snapshot-diff, #25 bounded probes, #18 measurement, tracing
consultation filed). #22/#20 closed completed; #19/#21/#18 closed after their
follow-ups; #23/#25 await REVIEW. Next backend phase (B4) waits for the next
DECISION.

## What exists in code

| Path | Contents |
| --- | --- |
| `core/src/error.rs` | four-way classification (transient / permanent / auth / not-found), `with_retry` retries only transient |
| `core/src/quality.rs` | four quality tiers, overrides, `detect_tier(ram_gb, cores, has_gpu)` |
| `core/src/logging.rs` | rotating logs, `errors.log` mirror, crash dumps, panic hook, minimal dependency-free `tracing` subscriber (`install_tracing`/`flush_tracing`: bounded channel + writer thread into `LogWriter`, DECISION #26) |
| `core/src/db/` + `migrations/0001_initial.sql` | dual SQLite pools (1 writer, N readers), full schema incl. FTS5 |
| `core/src/library/` + `migrations/0005_library.sql` | library store functions (the `LibraryService` wrapper was removed at the #32 demotion; `Core` is the service surface): track upserts, playlist CRUD, liked songs, recents, queue snapshot persistence (`queue_persistence`), `play_history` + `scrobble_events` outbox written at track end, and imports behind account status — Spotify (client-credentials), YTM (public playlists), Subsonic (in-tree MD5 token), Jellyfin (login+items); Apple/Tidal `not_configured`; secrets never stored (DECISION #30) |
| `core/src/lyrics/` + `migrations/0003_lyrics_cache.sql` | plain serde lyrics model at four timing levels (syllable/word/line/static) with provenance + score breakdown, and the `lyrics_cache` store: winner + runner-up per track, freshness on read (fresh 30 d / usable 365 d, negative 24 h, 3 s duration drift = miss), background prune past 5,000 rows (DECISION #28, B4.2) |
| `core/src/streaming/cache.rs` | `stream_cache`, 4 h TTL, expired = miss, `invalidate`, `prune_expired` |
| `core/src/streaming/resolve.rs` | `Client::CHAIN`, `StreamSource` trait, `ResolveChain` (cache → WEB_REMIX → ANDROID_VR → yt-dlp; AAC first across all clients, Opus only when no client has AAC), `refresh` for 403 |
| `core/src/streaming/innertube.rs` | both InnerTube clients on one session, per-request client identity, AAC/MP4 pass then Opus/WebM pass |
| `core/src/streaming/ytdlp.rs` | optional last-resort `YtDlpSource` (DECISION #15): discovery (`INFI_G_YTDLP` → `tools\yt-dlp.exe` → `PATH`), `--ignore-config`/`--no-playlist`, 15 s deadline with tree kill, 1 MiB stdout cap, URL host validation, fixed failure table; `default_sources()` appends it only when found |
| `core/src/streaming/health.rs` | daily resolver health check (DECISION #19): one fixed track per source, the canary through the full chain with no cache, plain-data `HealthReport`, `health` log lines, schedule with backoff, panics caught per run |
| `core/src/streaming/search.rs` | `MusicSearch`: music suggestions, four-group parallel search (one task per group), continuation pagination for songs/albums/artists/playlists, `SearchHit`/album/artist/playlist mapping, duration parsing |
| `core/src/streaming/search_service.rs` | `SearchService`: network search with local FTS fallback for songs/albums/artists (playlists empty `local` until M4), network-only continuation pages, 0 ms local paint, bounded prefix/query cache |
| `core/src/streaming/browse.rs` | `MusicBrowse` + `BrowseService`: home/charts/moods-genres raw per-request `WEB_REMIX` browse parsed into plain `ShelfFeed`/`Shelf`/`ShelfItem`; unknown shelves skipped/counted/logged; `feed` follows at most 5 pages/call; region/language from settings else injected system locale (never written back); `browse_cache` stale-while-revalidate with background refresh/writes (DECISION #21, B3.2+B3.3) |
| `core/src/db/search.rs` | `search_local` plus B3.1 `search_local_albums`/`search_local_artists`: FTS5 query with quoted tokens, prefix match, bm25 ranking for songs; albums/artists grouped from matched `tracks` rows — the offline half of the search chain |
| `core/src/playback/queue.rs` | `Queue`: order, shuffle (seeded, reproducible), repeat off/all/one, next/previous with the 3 s rule |
| `core/src/playback/decoder.rs` | spools a resolved URL to a temp file via sequential ranged requests and decodes while the rest arrives; a read at the written edge waits instead of reporting end of stream (M1.5) |
| `core/src/playback/loader.rs` | cancellable stream acquisition on its own thread: spool, refresh, probe, decoder construction, then keeps downloading for the growing spool (DECISION #8) |
| `core/src/playback/opus.rs` | `rusty-opus` 1.2.1 wrapper: OpusHead pre-skip, 48 kHz output, TOC packet duration, end trimming, 320 ms seek pre-roll, panic guard |
| `core/src/playback/convert.rs` | channel folding + rubato resampler to the device rate |
| `core/src/playback/output.rs` | cpal/WASAPI stream, 2 s queue, pause via `set_active`, frames-played clock, volume |
| `core/src/playback/engine.rs` | `Player` handle + engine thread: commands in, events out, exact seeks, 250 ms progress |
| `core/src/facade.rs` | `Core` composition root (DECISION #32): builds DB, logger/tracing/panic hook, core-owned tokio runtime, sources/refresher, player, search/browse, lyrics, metadata, downloads, settings, queue restore, `HealthSchedule` scheduler; sync player commands, async I/O on the core runtime, bounded 4,096 event stream with drop counter |
| `core/src/ffi.rs` | JSON-over-C-ABI adapter (DECISION #32): five exports (`infi_g_open`/`infi_g_call`/`infi_g_poll`/`infi_g_free_string`/`infi_g_close`), panic-catching, serde-form payloads; the only symbols a host links |
| `.github/workflows/ci.yml` | CI on `windows-latest` (DECISION #20): both clippy runs and `cargo test` with the device list skipped and the executed count checked |
| `.github/ci-skip-device-tests.txt` | the 15 measured device-opening tests (method and date in the header), the three watched tests, and the empty "local-only timing" section |

| `core/src/downloads/` + `migrations/0006_downloads.sql` | download jobs: FFmpeg CLI transcode (AAC/MP3) with embedded metadata, ffprobe/decode verification, `downloads` rows with failure reasons (DECISION #31) |
| `core/src/settings/` | typed settings over the `settings` table (defaults, unknown keys kept), stored-ZIP log export (in-tree writer), `CrashReport` data model + JSON (DECISION #31) |
| `core/src/scrobble/` | ListenBrainz drain of pending `scrobble_events` with a per-call token; Last.fm deferred (DECISION #31) |

Examples (all `Core`-based since DECISION #32; `probe` talks to innertube-rs directly):
`resolve` (URL only), `play` (live playback + optional seek), `probe`
(session error chain), `health` (one live health check, JSON + `health` log
lines), `search` (live four-group search and B3.1 group-pagination probe),
`browse` (live B3.2 home/charts/moods shelf probe), `lyrics`/`metadata` (live B4 probes), `harness` (whole-backend headless flow, B7 preparation).

## Verified — measured (numbers, not adjectives)

- Gate (DECISION #17), measured 2026-12-13 at the #21 B3.3 tree:
  `cargo clippy --all-targets -- -D warnings` and
  `cargo clippy --all-targets --features test-knob -- -D warnings` both clean,
  and `INFI_REQUIRE_FFMPEG=1 cargo test` **199/199** (192 lib, 1 loader
  cancellation, 4 Opus conformance, 1 Opus throughput, 1 Opus mutation), in the
  working tree and in a fresh clone at the reported SHA. Tier 1 is clippy
  plus the changed modules and the path-triggered suites. Dev/test builds use
  `debug = "line-tables-only"`: incremental rebuild median **13.0 s** against
  **29.9 s** for the default (three runs each, one touched file), and a backtrace
  still prints `file:line`. The Opus gate runs with `INFI_REQUIRE_FFMPEG=1` and
  in release, because `rusty-opus` runs with overflow checks on in release
  (DECISION #10, #12).
- Format chain (DECISION #16), live 2026-12-11 on `dQw4w9WgXcQ` (213.1 s):
  default resolution `web_remix` → **MP4/AAC**, loaded 1.87 s; forced Opus pass
  (`test-knob` + `INFI_G_TEST_OPUS_ONLY`) → **WebM/Opus**, loaded 1.97 s,
  10.0 s played in 9.9 s of wall, seek to 60 s from 10.2 s reported 60.0 s on
  the next progress tick, then 7.2 s of audio in 7.2 s; no failure event.
  AAC from any client beats Opus; Opus is asked only when no client has AAC.
- yt-dlp source (DECISION #15), live 2026-12-11 with the installed tool
  (2026.08.19) on `dQw4w9WgXcQ`: sidecar-only chain (`test-knob` +
  `INFI_G_TEST_YTDLP_ONLY`) reported **1 source**, client `ytdlp`, itag 140
  (MP4/AAC) on `rr3---sn-gwpa-a3ve7.googlevideo.com`. The production downloader
  played the URL through the normal range spool: loaded 2.10 s, **37.0 s played
  in 37.0 s of wall** (1.000). The nonexistent id `aaaaaaaaaaa` returned
  **Permanent** (`This video is unavailable`). The default chain still reported
  3 sources and `web_remix` won, so the sidecar never displaced an earlier
  client. REVIEW #15 follow-ups: the tree kill is bounded at **10 s** (a stuck
  `taskkill` falls back to the direct kill; test with a helper that outlives its
  bound), and the device gate recovers from a poisoned lock (regression test), so
  a panicking engine test cannot turn later device opens into a cascade.
- Health check (DECISION #19), live 2026-12-13 with `cargo run --example
  health` on `dQw4w9WgXcQ`: `overall=ok`, `web_remix` 616 ms MP4/AAC,
  `android_vr` 1004 ms MP4/AAC, `ytdlp` 7002 ms MP4/AAC (itag 140), canary
  **Permanent**, `canary_drift=false`; the yt-dlp line reported
  `version=2026.08.19 age_days=116 stale=true` and the 60-day `WARN`, which is
  correct on this machine. The first run lost the version: a cold PyInstaller
  `--version` took over the old **5 s** `VERSION_DEADLINE`; it is now **15 s**
  (the extraction bound), and the second run read the version in 7 s of
  discovery. Tests: 19 health tests (all-ok, transient, permanent, all-down,
  canary drift and no-drift, absent/present/stale yt-dlp, backoff and daily cap,
  offline skip jitter, cache untouched, panic caught, log lines and WARNs) plus
  one chain test proving `classify_without_cache` writes no row.
- Search chain (M2/B3.1): `SearchService` answers from the local FTS index when
  the network fails (`local: true`), keeps the network error when the library
  has no match, serves a cached prefix while offline, and never calls the
  network for an exact cached query. Albums/artists now paginate by
  continuation and fall back to grouped local tracks; playlists fall back to
  an empty `local` group until M4. Live `search` probe (2026-12-13): for
  `arijit singh`, albums p1/p2 20/20 and playlists p1/p2 20/20, artists p1 10
  with no token (terminal for that query); for `love`, all three groups gave
  p1/p2 20/20. Service/db tests cover network-win, fallback, empty-library
  error preservation, playlist empty-local, continuation delegation, grouping,
  limits and hostile input.
- Browse shelves (B3.2), live 2026-12-13 with `cargo run --example browse`:
  home 9 shelves / 93 items with 1 unknown shelf (tastebuilder prompt) counted
  and logged as `[WARN] [browse] unknown shelves skipped: kind=home count=1
  renderers=musicTastebuilderShelfRenderer`; charts 3 shelves / 50 items;
  moods/genres 2 shelves / 50 items. Titles verified clean (an early build
  harvested endpoint params into titles; text collection now takes only
  `text`/`simpleText` runs, regression-tested). B3.3 cache, live 2026-12-13
  with the same example: cold run fetched home 9/85, charts 3/50, moods 2/50
  (`cache: false`); immediate warm run answered all three from
  `browse_cache` (`cache: true`, same counts). Tests cover fresh/stale SWR
  ordering (stale answer returns while a gated refresh is still blocked),
  failed/empty refresh retention, miss+background-write, offline-empty,
  expired+failure, stored-region-wins with settings row count unchanged,
  windows, locale parsing and region-echo extraction.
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
  engine's reported position is the target exactly (DECISION #9), and a
  mid-track seek from a playing stream now reports target + elapsed only
  (DECISION #14; the earlier formula reported target + pre-seek position).
  Measured on the real 313.90 s stream: `seek(60_000)` after 10 s reported
  **60 490 ms** at +500 ms (bound 60 750), first 10 s at played/wall
  **1.0024**; the new test passed **100/100** consecutive runs with the lib
  suite in parallel. The AAC `play` example sought from 6.6 s to 60.0 s and
  kept time.
- Live resolve of `dQw4w9WgXcQ` via `web_remix`; range request answers
  `206 Partial Content`.
- Live playback: `loaded: 213.1 s at 48000 Hz, 2 ch`; position 1.0 → 10.0 s over
  ~11 s wall clock.
- Live seek: `seek -> 90.0 s` lands exactly, playback continues in time.
- Decode throughput: the 100 s 12 kbit/s fixture measures **53.4× realtime** in
  debug and **893.0×** in release. Through the production wrapper, the three
  real streams sustain **262.9× / 208.3× / 175.1×** (release, full decode) —
  see DECISION #12. Seek 0 ms (local spool).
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
- Opus (DECISION #4, #12): full 100 s fixture decodes to 4,800,024 frames
  against 4,800,000 from ffmpeg (`-67.4 dBFS` at a 2-frame offset); seek to 90 s
  lands 2 ms early with the first 80 ms matching the continuous decode at
  `-71.4 dBFS`; throughput **53.4×** debug / **893.0×** release. Real itag 251
  streams, through the production wrapper: `dQw4w9WgXcQ` whole-file -89.1 dBFS
  / worst second -77.7; `hTWKbfoikeg` -83.6 / -66.6; `WNcsUNKlAKw` -123.8 /
  -104.5, all inside 20 ms sample-count error. Seek at 60 s/120 s with the
  320 ms pre-roll: first 80 ms at -116.4/-121.3, -107.5/-113.2, -149.8/-132.7
  dBFS. The transient fixture matches at -95.9 dBFS.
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
- yt-dlp sidecar: the installed real tool (2026.08.19) resolved and played a
  real track through the production downloader (see the live numbers above);
  the fake-sidecar tests cover the failure table, deadline kill, bad host, bad
  id, oversized output and discovery order. The tool is not bundled; a machine
  without it exercises only the two InnerTube clients.
- A 403/410 during stream acquisition now refreshes through the mandatory
  refresher (DECISION #6) and resumes at the next unwritten byte. A real URL
  expiry cannot be forced on demand, so the live path is **unverified**;
  synthetic 403/410 paths are covered by tests.
- Opus real streams decode through `rusty-opus` (DECISION #12): the vendored
  patch is retired, and the panic guard still turns a decoder fault into
  `opus decoder fault: …` / `Failed` instead of a crash. What is **not** proven:
  (a) memory safety on hostile packets beyond the mutation gates — 100,000
  mutated packets per stream in debug and release came back with 0 panics,
  no packet over 5,760 samples per channel, and none over 50 ms in the clean
  passes, but that is sampling, not proof; (b) dense broadband transient
  content (noise bursts at 64-128 kbit/s) does not track ffmpeg's native
  decoder (-37 to -41 dBFS), because anti-collapse noise is
  implementation-defined (ffmpeg-native vs libopus themselves differ by
  -40.4 dBFS there); real music and tone bursts do track. The production
  resolve chain asks for MP4/AAC first and falls back to WebM/Opus only when no
  client has AAC (DECISION #16), so both paths are reachable.

## Decisions already taken (details in `docs/API_DECISIONS.md`)

1. Windows first; Android after the desktop player works.
2. Naming: display `Infi-G`, identifier `infi-G` (crate, `infi-g.log`).
3. Streaming resolver: `innertube-rs` 0.12.0, vendored, one local patch
   (`.http1_only()`) because YouTube resets HTTP/2 from non-browser clients.
4. Decode: **symphonia** (pure Rust) now; FFmpeg LGPL shared build vendored in
   gitignored `vendor/ffmpeg` for a later backend. MPL-2.0 is allow-listed for
   unmodified symphonia only, with `LICENSES/MPL-2.0.txt` and `LICENSES/NOTICE`
   (DECISION #1); Opus comes from the pure-Rust `rusty-opus` crate
   (DECISION #12).
5. Output: **cpal 0.15** (WASAPI shared mode), resampling done in-house.
6. Stream input: **spool to temp file, decode from disk** (demuxer needs the
   index; network seeks were ~200 ms each).
7. Format preference: **AAC/MP4 first, Opus/WebM second** (DECISION #16,
   2026-12-11). Every client is asked for AAC; only when no client has AAC are
   the same clients asked for Opus, in client order. AAC from any client beats
   Opus from any client; one stream is returned.

## Fallback chains as they exist today

- **Resolve** (implemented): cache hit → `WEB_REMIX` → `ANDROID_VR` → optional
  yt-dlp sidecar (DECISION #15; skipped when the tool is absent, so the source
  count changes with discovery). Per client the chain asks AAC first; when no
  client has AAC it asks the same clients for Opus, in order (DECISION #16).
  Transient failures advance, permanent ones stop.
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
3a. ~~Opus cannot meet the decode budget~~ — **repaid** by DECISION #12:
   swapped to `rusty-opus` 1.2.1, measured 2026-12-08 at 1.84-1.97x
   (30 s bursts), 0.53x (sustained) and 0.64-1.00x (end-to-end) before the
   swap; after it, 262.9x / 208.3x / 175.1x sustained on the three real
   streams, against the 10x criterion.
3a-old. ~~Format chain narrowed to MP4/AAC on 2026-12-04~~ —
   **repaid** by DECISION #16 (2026-12-11): the chain asks every client for
   AAC first, then the same clients for Opus only when no client has AAC, and
   returns one stream. Both codecs decode; the candidate list can no longer
   fail on "no AAC". Residual debt: no decode-time fallback between formats
   (ARCHITECTURE §11 row 17).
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
   sample-exact; the reported position follows the #14 formula and is exact
   after a mid-track seek. Repayment triggers, any one:
   (a) a measured placement error above 10 ms on a real YouTube Opus stream;
   (b) a feature needing sub-packet seek alignment; (c) a lyrics or position
   lag traced to seek placement (DECISION #9).
3g. ~~A mid-track seek reports the target plus the pre-seek position, because
   `frames_played()` is never rebased when `base_frames` moves (#14, found by
   the #4 check on 2026-12-09: seek to 60 s from 10 s reports 70 480 ms)~~ —
   **repaid** by DECISION #14: the counter is snapshotted when a seek takes
   effect (`base_frames + (frames_played − seek_base_played)`); codec-independent,
   so the AAC/MP4 path is covered too.
3f. `rusty-opus` is a single-maintainer crate with 113 `unsafe` blocks and 74
   `unsafe fn` in 42,412 lines, and it decodes bytes from the network. Opus is
   only reached for tracks that have **no AAC format**; the exposure rule and
   the exact pin live in `docs/API_DECISIONS.md`. Repayment triggers, any one:
   a published memory-safety advisory; no upstream release for 12 months; an
   unexplained crash or caught decoder fault in the field; or the owner asks
   for process isolation (DECISION #12).
4. ~~`ARCHITECTURE.md` does not exist~~ — **repaid**: `consult/ARCHITECTURE.md`
   and `consult/PROJECT.md` are the only authoritative copies (DECISION #5).
5. Output is F32-only; devices that expose I16 mix formats are rejected with a
   clear error.
6. The health scheduler is not started by any runtime yet: `spawn_scheduler`
   exists, is tested (immediate return, per-run panic caught, offline skip) and
   the `health` example runs it once, but nothing calls it at app start. Trigger:
   **M7**, when an application runtime exists (DECISION #19; ARCHITECTURE §11
   row 20).
