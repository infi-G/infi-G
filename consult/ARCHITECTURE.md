# INFI-G — Architecture

Authoritative architecture document for review. Reconstructed from the code in
the repository, not from memory. If this file and the code disagree, the code is
wrong **or** this file is stale — raise it; do not silently pick one.

Status: 2026-12-09, session 20. Windows desktop only; no UI layer
yet. M0, M1 and M1.5 are complete: resolve, progressive spooling, decode, seek,
refresh and Opus on real streams are verified (#4/#8/#9/#10/#12). The Opus
decode budget now **passes** — `rusty-opus` 1.2.1 sustains 175–263× realtime
(§10, DECISION #12). The mid-track seek report is fixed by #14 (formula in §10)
and awaits the repeat of the #4 end-to-end check. M2 search has its network and
local halves; the backend track B1–B7 is the plan of record (B1.1 done;
B1.2/B1.3 wait for the next DECISION), and M3 and later are not started.

Companion documents: `consult/PROJECT.md` (what the product is),
`docs/ERRORS.md` (every real failure with its fix), `docs/API_DECISIONS.md`
(dependency/licence decisions), `docs/HANDOFF.md` (per-session trail).

---

## 1. System context

```text
┌──────────────────────────────────────────────┐
│ Compose Multiplatform UI (desktop, Android)  │  not started (M7/M8)
│  - screens, state holders, design system     │
└───────────────▲───────────────┬──────────────┘
                │ events        │ commands (sync calls)
        ┌───────┴───────────────▼───────┐
        │  FFI boundary (UniFFI, planned)│
        └───────────────▲───────────────┘
                        │
┌───────────────────────┴──────────────────────────────────────────────┐
│ Rust core (`infi-g-core`, this repo)                                 │
│  error · quality · logging · db · streaming · playback               │
└──────▲───────────────────────▲───────────────────────▲───────────────┘
       │ HTTPS (ranged)        │ SQLite (local)        │ WASAPI
   YouTube Music          app data dir            system audio device
```

Principles:

- **Local-only.** One SQLite database on disk, no server, no telemetry.
- **Guest mode is complete.** Logging in adds playlist import and scrobbling,
  never basic playback.
- **Core owns policy.** The UI reads values (`QualityConfig::effective_*`) and
  renders; it does not re-implement thresholds.

---

## 2. Runtime and thread model

| Thread | Owner | What runs there | Rules |
| --- | --- | --- | --- |
| UI thread | Compose | rendering, `Core::poll_events()` | must never block; no I/O |
| `audio-engine` | `playback::engine::Player::start` | decoder, spool download, cpal stream | blocking HTTP is **allowed here**; no async runtime |
| `loader` | `playback::loader::spawn` (M1.5) | stream acquisition: spool, refresh, probe, decoder construction, then keeps downloading the same spool while playback reads it | cancellable through one atomic flag, one in flight at a time, never joined by the engine; answers with a generation-tagged handover message and publishes progress/failure through a shared `Progress` (DECISION #8, M1.5) |
| tokio workers | one multi-thread runtime owned by `Core` (DECISION #32) | resolve chain, SQLite, health scheduler | hosts never build a runtime or a service; `Core` I/O methods spawn onto this runtime; must not use `reqwest::blocking` (E-009) |
| cpal callback | OS audio thread | pops samples from the queue | never locks a decoder, never allocates, never blocks |
| SQLite pool threads | sqlx | queries | writer is serialized (1 connection) |

Why the engine is its own thread: `cpal::Stream` is deliberately `!Send`, and a
blocking HTTP client panics if dropped inside a tokio runtime. Keeping both on a
dedicated thread isolates those constraints from the async world.

Communication:

```text
UI ── Command (mpsc) ──▶ engine
UI ◀─ PlayerEvent (mpsc) ── engine          (non-blocking poll)
UI ◀─ Arc<Shared> atomics ── engine          (state, position, duration)
```

`Shared` is four atomics (state byte, position frames, duration ms, sample
rate). Position is derived from frames the sound card actually consumed, so it
cannot run ahead of audible audio.

---

## 3. Module map (`core/src`)

| Module | Responsibility | Key invariant |
| --- | --- | --- |
| `error` | 4-way classification + `with_retry` | only `Transient` is retried; `Permanent`/`Auth`/`NotFound` return immediately |
| `facade` | composition root `Core` + `CoreConfig` + `CoreEvent` (DECISION #32): the only public entry point; builds DB pools, logger/tracing, sources/refresher, player, search/browse/lyrics/metadata/downloads, settings, queue restore and the health scheduler inside the core; player commands sync, I/O async on the core runtime, one bounded 4,096-slot event stream (drop-oldest with `Dropped` counter) | hosts construct nothing (no pools, runtimes, services, providers or sources); `CoreConfig` is plain data, secrets never part of it |
| `ffi` | JSON-over-C-ABI adapter (DECISION #32): exactly five exports — `infi_g_open` / `infi_g_call` / `infi_g_poll` / `infi_g_free_string` / `infi_g_close`; payloads are `Core`'s serde forms; all exports catch panics | a panic never unwinds out of the ABI; strings returned by call/poll are freed only via `infi_g_free_string`; the spike-era `infi_g_version` export is removed |
| `quality` | tiers, overrides, device detection | overrides beat tier; `Performance` never degrades further |
| `logging` | rotating `infi-g.log`, `errors.log` mirror, crash dumps, panic hook, dependency-free `tracing` subscriber (`install_tracing`: bounded channel + writer thread into `LogWriter`, DECISION #26) | logging never panics and never takes the app down; tracing callers never block (non-blocking hand-off, drops counted) |
| `lyrics` | lyrics model + cache (DECISION #28, B4.2) and parallel fetch with scored selection (DECISION #27, B4.1): plain serde `Lyrics` at four timing levels with provenance and score breakdown, the `lyrics_cache` store (migration `0003`), shared name/text normalisation (`text`), LRC/TTML/plain parsers (`parsers`), gates + five-signal scoring (`score`), provider adapters (`providers`: ytm, unison, lrclib, lrcmux, plain), and the cache-first fan-out service (`service`, 5 s/provider, 6 s deadline, 90+ early-accept with 300 ms grace) | a corrupt or wrong-version row is a miss, never an error; nothing passing the gates (or scoring under 60) means no lyrics, never wrong lyrics; at most one request per provider per track, rate-limit windows honoured in memory; the fan-out never runs on the audio thread and logs one INFO line with no lyric text or URLs |
| `metadata` | metadata chain (DECISION #29, B4.3): stage-1 Deezer/iTunes/MusicBrainz search at once (limiters 0.1 s/3 s/1.1 s, 4 s each, 6 s stage deadline), ISRC-or-fuzzy matching (title ≥0.85, artist ≥0.70, duration ≤3 s), anchor + precedence merge (Deezer → iTunes → MusicBrainz) with per-field provenance, stage-2 Cover Art Archive artwork URLs only, and the `metadata_cache` store (migration `0004`) | title/artist/duration are never written back; a record that does not match supplies nothing and a missing field stays missing; MusicBrainz is the only source of MB ids; no image bytes downloaded or cached; metadata never blocks or fails a load/play |
| `library` | library, playlists, queue persistence and imports (DECISION #30, B5): `tracks`/`playlists`/`playlist_tracks`/`play_history` store functions, liked songs (the `is_liked` playlist), the persisted queue snapshot (`queue_persistence`, migration `0005`; `Queue::snapshot`/`restore` in `playback::queue`), track-ended records `play_history` + a pending `scrobble_events` row for B6 to drain, and account-status importers (`imports`: Spotify client-credentials, YTM public playlists, Subsonic md5-token, Jellyfin login+items; Apple/Tidal recorded unavailable) | guest mode first: local playlists/liked/recents work with no login; a failed or unconfigured import writes only its account-status row and never touches the library; credentials are per-call only, never stored or logged; a corrupt queue snapshot restores as a fresh queue, never an error |
| `downloads` | download pipeline (DECISION #31, B6.1): FFmpeg CLI transcode/copy (AAC/M4A, MP3, FLAC, Opus, OGG) with metadata + cover art embedded (MP3/M4A/FLAC; Ogg muxers reject pictures), duration/decodes verification before `done`, job rows in `downloads` (migration `0006` adds error/updated stamps) | a failed verification or transcode marks the job `failed` with the reason and deletes partials; FFmpeg is an external CLI discovered via `INFI_G_FFMPEG` → PATH, never linked |
| `settings` | settings model, log export, crash-report data (DECISION #31, B6.3): typed settings over the `settings` table (unknown keys preserved), in-tree stored-ZIP log export, plain-data `CrashReport` + JSON file | loading never writes rows; missing/unparseable keys fall back to documented defaults; no secrets are settings |
| `scrobble` | ListenBrainz delivery (DECISION #31, B6.2): drains pending `scrobble_events` (B5 outbox) to ListenBrainz with a per-call user token; Last.fm rejected by senior decision (2026-12-15) — ListenBrainz only, default-off behind `INFI_G_LISTENBRAINZ=1` | HTTP failure leaves events pending for the next drain; undeliverable (track-missing) events are marked dispatched so they cannot wedge the queue; the token is never stored or logged |
| `db` | dual SQLite pools + embedded migrations | one writer; readers are read-only; WAL |
| `streaming::cache` | `stream_cache` rows | 4 h trust, 6 h ceiling; expired or unknown client = miss |
| `streaming::resolve` | `StreamSource`, `ResolveChain`, `refresh` | transient advances, permanent stops; an exhausted chain is transient unless every client lacked AAC and Opus (DECISION #7, #16); a failed resolve is never cached |
| `streaming::innertube` | two InnerTube clients on one session | client identity is per **request**, never by mutating the session (E-006) |
| `streaming::search` | music suggestions, four-group parallel search (songs, albums, artists, playlists), continuation pagination for every group | hits carry the namespaced id, so a result is immediately queueable and resolvable; a missing secondary group degrades to empty instead of failing the screen |
| `streaming::search_service` | network search + local FTS fallback + bounded prefix/query cache | the network answer wins; the library answers only after a failure, and an empty library keeps the network error instead of an empty screen; local albums/artists are derived from matched tracks, playlists fall back to an empty `local` group until M4, and continuation pages are network-only (DECISION #21, B3.1) |
| `streaming::browse` | home/charts/moods browse feeds (DECISION #21, B3.2/B3.3): raw per-request `WEB_REMIX` browse responses parsed into the plain `ShelfFeed`/`Shelf`/`ShelfItem` model (at most 5 native pages per `feed` call), plus `BrowseService` region resolution and the `browse_cache` stale-while-revalidate layer | unknown shelf renderers are skipped, counted in `ShelfFeed::unknown_shelves` and logged under `browse`, never discarding the known shelves; the shared session identity is never mutated (client selected per request inside the vendored session; a dedicated session per `(region, language)` carries `gl`/`hl`); region/language resolve from settings, else the system locale for that request only, and are never written back |
| `playback::queue` | order, shuffle, repeat, next/previous | pure state: no I/O, no player, reproducible from a seed |
| `playback::refresh` | `StreamRefresher`: fresh URL for a refused stream | trait only; playback imports nothing from `streaming` |
| `streaming::refresher` | `ChainRefresher`: sync contract over the async chain | calls `ResolveChain::refresh`, never `resolve`; 20 s deadline |
| `streaming::health` | daily resolver health check (DECISION #19): one track per source, the canary through the full chain, plain-data report and `health` log lines | never fails startup, never touches `stream_cache`, writes nothing off the machine; a failing run is retried once after an hour |
| `playback::decoder` | spool + demux + decode to `f32` | spool file is deleted on drop; a read at the written edge waits; container/codec errors are permanent |
| `playback::loader` | cancellable stream acquisition on its own thread | one load in flight; generation-tagged handover, never joined by the engine; Stop is answered within 250 ms (DECISION #8) |
| `playback::opus` | `rusty-opus` 1.2.1 wrapper for WebM/Opus packets | OpusHead pre-skip applied, 48 kHz output, 320 ms pre-roll before a seek target, decoder faults become `AppError` |
| `playback::convert` | channel folding, rate conversion | same-rate audio bypasses the resampler |
| `playback::output` | cpal stream, 2 s queue, volume | callback writes silence on underrun instead of blocking |
| `playback::engine` | command loop, buffering, seek, events | seek silences output before touching the queue, so position is exact |

---

## 4. Data flow

### 4.1 Resolve

```text
track id
   │
   ├─ stream_cache hit (expires_at > now, known client) ──▶ URL (0 ms)
   │
   ├─ WEB_REMIX  (MP4/AAC)   transient? → next   permanent? → stop
   ├─ ANDROID_VR (MP4/AAC)   transient? → next   permanent? → stop
   ├─ no client had AAC ──▶ second pass in the same client order, WebM/Opus
   └─ yt-dlp sidecar         optional last resort (DECISION #15): user-installed,
                             15 s deadline, killed on deadline, output validated

terminal classification (DECISION #7), from ALL recorded failures:
   every failure was "no AAC"/"no Opus" ──▶ permanent "no AAC or Opus format"
   otherwise ─────────────────────────────▶ transient "all N sources failed for <track id>: …"
```

A permanent error (geo-block, removal, auth) returns from the loop immediately,
so it never reaches the terminal block. A transient terminal error is returned
directly: `resolve` retries nothing, and `ChainRefresher` retries nothing, so a
caller's backoff is the only repetition and one `resolve` call asks each source
at most once for AAC plus, only when no client had AAC, once more for Opus
(DECISION #16). The `all N sources failed` prefix is stable because the owner's
risk table detects IP blocking by it.

This overrides the streaming spec's "All sources failed is Permanent" rule with
owner sign-off on 2026-12-05 (see `DECISIONS-GIVEN.md` §7): an outage must read
as "Retrying", not as "this track is unavailable".

Cache write happens only on success, always `now + 4 h` (≤ 6 h spec ceiling).

### 4.2 Playback

```text
resolved URL
   │  player.load(url)
   ▼
loader thread (cancellable, DECISION #8)
   ├─ spool: GET bytes=N- (range), reopen while Content-Range total unreached;
   │         403/410 → StreamRefresher → fresh URL, resume at the next byte
   ├─ probe (symphonia) + pick default audio track + decoder
   ├─ duration from track.n_frames × time_base
   └─ hand over once 128 KiB is on disk, then keep downloading the same spool
   ▼
AudioOutput::open              default device, F32, device mix rate
   ▼  RateConverter::new(source_rate, device_rate)
fill loop (20 ms tick)
   next_packet → to_stereo → RateConverter → AudioOutput queue (2 s cap)
   ▼
cpal callback ── pops samples, counts frames played, writes silence on underrun
   ▼
PlayerEvent::Progress { position, duration }   every 250 ms
PlayerEvent::Ended                             when decoder EOF **and** queue drained
```

Seek: silence output → clear queue → reset converter → decoder seeks (local
spool, 0 ms measured) → set position base → resume if it was playing. A target
past the written edge is remembered (`Seeked::Deferred`): the output stays
silent while the loader downloads to it, then playback resumes there — the
track never fails (debt 14).

Commands that arrive while a load is still running are remembered, never
dropped (DECISION #11): `Seek` keeps the latest target, `Play`/`Pause` the
latest intent, and `start_stream` applies both before the output is activated,
so the first audible sample is at the seek target. `Stop` and a newer `Load`
clear the remembered intent; `SetVolume` is stored and applied when the output
opens. There is no command queue.

The refresher call happens **inside the spool step**, executed by caller-owned
code through `StreamRefresher`: the engine never touches the network or a
runtime itself. A refreshed stream resumes at the next unwritten byte; if the
fresh stream reports a different total length the spool restarts at byte 0.

---

## 5. Storage

- `Database::connect(path)`: WAL, `synchronous=NORMAL`, `busy_timeout=5 s`.
- Writer pool: `max_connections = 1` (serialized). Reader pool: read-only
  connections, `available_parallelism().max(4)`.
- Migrations are embedded (`sqlx::migrate!("./migrations")`) and idempotent.
- `tracks` is the spine; `tracks_fts` (FTS5, `unicode61`) is kept in sync by
  triggers on insert/update/delete.
- Track ids are namespaced (`yt:<video_id>`, `local:/path/...`), so sources
  never collide.
- Caches have their own tables with explicit TTL columns (`stream_cache`,
  `lyrics_cache`, and `browse_cache` since `0002_browse_cache.sql`); expiry is
  enforced on read, not by a background job. `browse_cache` is keyed by
  `(kind, region, language)` and stores `fetched_at` / `fresh_until` /
  `stale_until` plus the serialised `ShelfFeed`; a stale-but-usable entry is
  served immediately while a background refresh rewrites it (DECISION #21,
  B3.3). `lyrics_cache` (replaced by `0003_lyrics_cache.sql`, DECISION #28)
  is keyed by the namespaced track id and stores the parsed winner and
  runner-up `Lyrics` as versioned JSON with `schema_version`, `audio_ms`,
  `fetched_at` / `fresh_until` / `stale_until` / `negative_until` and
  `last_used_at`; a positive entry is fresh 30 days and usable 365, a
  negative entry is respected 24 h, and an audio-length drift over 3 s is
  a miss. No full provider URL or credential is stored. `metadata_cache`
  (`0004_metadata_cache.sql`, DECISION #29) mirrors that shape for the
  merged metadata record (fresh 30 d / usable 365 d, negative 24 h, row
  cap 20,000 pruned to 18,000 in the background); it stores URLs only,
  never artwork bytes.

Rule: **expiry is a read-side decision**. A background pruner only reclaims
space; it never changes behaviour.

---

## 6. Error model

Four classes, one type crossing FFI (`AppError`, serde-tagged `kind`):

| Class | Retry | UI |
| --- | --- | --- |
| `Transient` | yes (`with_retry`, exponential, honours `retry_after_ms`) | "Retrying…" |
| `Permanent` | no | "Not available in your region" / "no longer exists" |
| `Auth` | no | Settings banner with an `AuthAction` |
| `NotFound` | no | calm empty state, not an error |

Classification happens at the source module (`ErrorSource`), never in the UI.
`thiserror` field is named `origin` for a concrete reason (E-004).

---

## 7. Fallback chains

This section is the reason this document exists. **Weakening any row requires a
`DECISION` on an issue.**

| Chain | Order | State |
| --- | --- | --- |
| Stream resolve | cache → `WEB_REMIX` → `ANDROID_VR` → `yt-dlp` (→ opt-in `INFI_G_SOUNDSCLOUD=1` SoundCloud, `INFI_G_IOS_CLIENT=1` IOS direct, `INFI_G_JIOSAAVN=1` JioSaavn last or `INFI_G_JIOSAAVN_FIRST=1` first; all default off) | **all four implemented** (DECISION #15, 2026-12-11): the yt-dlp sidecar is optional and user-installed; when it is absent the chain is exactly `cache → WEB_REMIX → ANDROID_VR` |
| Search (M2/B3.1 + fallback extension) | network (YTM) → general YouTube search → iTunes-hydrated candidates → local FTS only after all online stages fail | implemented for songs, albums and artists; playlists fall back to an empty `local` group until the library exists in M4. The network answer always wins; an empty local albums/artists/songs library keeps the network error (`local` flags mark a local answer). Continuation pages have no local fallback (DECISION #21, B3.1) |
| Browse discovery (B3.2/B3.3) | `browse_cache` (fresh) → `browse_cache` (stale, refresh in background) → network (≤5 pages) → cached/empty `offline` | implemented (DECISION #21): a usable cached entry is returned immediately (`stale` past its fresh window) and refreshed in the background; a failed or empty refresh never replaces a good cached entry; with no usable cache and no network the result is an empty feed flagged `offline`, never an error. Region/language come from settings, else the system locale for that request only, and are never written back; a response echoing a different `gl` is logged |
| Format (per stream) | AAC/MP4 → Opus/WebM | **implemented** (DECISION #16, 2026-12-11): every client is asked for AAC first; only when no client has AAC are the same clients asked for Opus/WebM, in client order. AAC from any client beats Opus from any client; one stream is returned |
| Expired URL mid-playback | `ResolveChain::refresh` (invalidate + resolve) | **implemented and wired** (DECISION #6): a 403/410 in the spool refreshes and resumes at the next unwritten byte |
| Decoder | symphonia → Opus wrapper → FFmpeg | symphonia for AAC/FLAC/MP3 and the demuxers; **Opus in WebM decoded by the pure-Rust `rusty-opus`** (DECISION #4, swapped in by #12, 2026-12-08); FFmpeg still not linked |
| Lyrics (M5) | cache first (DECISION #28); on a miss, parallel fetch of every provider, scored selection with audio-length match first, chain order as the tie-break (owner-approved 2026-12-07); weights and gates fixed by DECISION #27 | **implemented** (DECISIONS #28/#27): every provider asked at once (5 s each, 6 s deadline, 90+ early-accept with 300 ms grace), hard gates G1–G5 then five-signal scoring, winner/runner-up at 60+ cached; lrc.red recorded unavailable (two requests needed, over the one-request rule) — see `docs/API_DECISIONS.md` |
| Metadata (M5) | Deezer → iTunes → MusicBrainz (stage 1, merged by precedence with provenance) → CAA artwork (stage 2) | **implemented** (DECISION #29, B4.3): ISRC/fuzzy matching, anchor merge, MB ids only from MusicBrainz, `metadata_cache` (fresh 30 d / usable 365 d, negative 24 h); Deezer search currently returns zero rows upstream (recorded in `docs/API_DECISIONS.md`), so iTunes/MusicBrainz carry the chain today |
| Library / imports (M4, B5) | local library first (playlists CRUD, liked, recents, queue persistence) → per-service imports behind account status | **implemented** (#30, owner-directed ahead of a senior DECISION): queue snapshot persists across restarts (shuffle/repeat/cursor/history/seed), track-ended writes history + a pending scrobble event for B6, Spotify/YTM/Subsonic/Jellyfin imports land in `tracks` + `imported_tracks` (+ optional local playlist); Apple/Tidal report `not_configured` (no developer credentials exist); secrets are never persisted in this slice |
| Downloads (M6, B6.1) | FFmpeg CLI transcode/copy → metadata embed → verify → done | **implemented** (DECISION #31): AAC/M4A (native encoder) or MP3, ffprobe duration tolerance + decode fallback, failed jobs carry the reason |
| Scrobbling (M6, B6.2) | ListenBrainz primary → Last.fm secondary, offline queue | **ListenBrainz implemented** (DECISION #31): drains the B5 `scrobble_events` outbox with a per-call token; Last.fm deferred (registered API key does not exist) |
| Settings (M6, B6.3) | settings tree: quality, online lookups, downloads, scrobble toggle, crash reports; log export | **implemented** (DECISION #31): typed keys with defaults, stored-ZIP log export, crash-report data model + JSON (dialog is M7) |
| Artwork quality | tier default → explicit override → 250 px fallback | policy in `quality`, no renderer yet |
| Playback path | progressive spool → decode → output | single path; the loader hands the stream over at 128 KiB and playback reads the growing spool (DECISION #3, #8; M1.5 complete) |

Degradation rules already honoured:

- A permanent resolve error stops the chain (no wasted retries).
- An expired URL is a cache miss, not a track failure: the mandatory refresher
  replaces it (DECISION #6), and a refresh that fails is reported transiently.
- Artwork failures must fall back to the next size, never to a blank card.

---

## 8. Invariants (do not break without a `DECISION`)

1. One writer connection; readers never write.
2. `stream_cache` rows expire after 4 h and are never served past 6 h.
3. Only transient errors retry; permanent errors stop the chain.
4. Client identity is set per request, never by mutating the shared session.
5. The engine never performs network I/O outside the spool step, and never
   inside the audio callback.
6. A seek is silent until it is positioned: output inactive → clear → seek →
   reactivate.
7. Position is measured from frames the device consumed, never from wall clock.
8. Spool files are deleted when the stream is dropped.
9. The UI thread never blocks on I/O.
10. Logging failures are swallowed; they never propagate. `tracing` events
    reach the log files through a bounded, non-blocking hand-off to one
    writer thread (DECISION #26), so no logging call can block its caller —
    in particular the audio thread. Audit: no `tracing` call exists in the
    audio data callback (queue + atomics only); the one in the stream error
    callback (`playback/output.rs`) is allowed because the hand-off cannot
    block or do I/O on that thread.
11. A 403/410 during stream acquisition triggers a refresh through the
    refresher; the player cannot be constructed without one.
12. The facade is the only public entry point (DECISION #32): every module
    other than `facade` is `pub(crate)`, and the crate root re-exports only
    `Core`/`CoreConfig`/`CoreEvent`, the error envelope and frozen plain-data
    types (`docs/FACADE-INVENTORY.md` is the authority). The sole exception is
    the `test-knob` feature, which opens `playback`/`library` for the
    process-isolated integration tests and the manual `youtube_login`
    example; no production build enables it.

---

## 9. Dependency and licence boundaries

- Allowed: MIT, Apache-2.0, ISC, BSD-2-Clause, BSD-3-Clause, Unlicense,
  Unicode-3.0, Zlib, CDLA-Permissive-2.0.
- MPL-2.0: unmodified dependencies only, with the full text and a notice in
  `LICENSES/` (DECISION #1, 2026-12-04). Modifying or vendoring an MPL crate
  needs a new DECISION.
- `rusty-opus 1.2.1`: BSD-3-Clause, pure Rust, no dependencies, no build
  script (DECISION #4, #12). Pinned exactly and **not vendored**: the crate
  comes from crates.io unmodified, and `LICENSES/BSD-3-Clause.txt` plus
  `LICENSES/rusty-opus-NOTICE.txt` carry the licence and the upstream
  attributions. It has 113 `unsafe` blocks and 74 `unsafe fn` in 42,412 lines
  and a single maintainer, so Opus is only reached for tracks with no AAC
  format; the exposure rule and removal triggers are in
  `docs/API_DECISIONS.md`.
- LGPL: dynamic link only, with a notice (`LICENSES/`).
- GPL/AGPL: study only, no code.
- Current non-trivial dependencies: `innertube-rs` 0.12.0 (vendored, MIT, one
  local patch), `rusty-opus` 1.2.1 (BSD-3-Clause, unmodified, exact pin),
  `sqlx`, `tokio`, `serde`, `chrono`, `thiserror`, `tracing`, `moka`,
  `reqwest`, `cpal` (Apache-2.0), `rubato` (MIT), `symphonia` 0.5.5
  (**MPL-2.0**, approved unmodified; notice in `LICENSES/NOTICE`).
- `vendor/ffmpeg` is a local, gitignored LGPL shared build; it is not linked
  yet (issues #1, #4).

---

## 10. Performance and quality budgets

| Budget | Value | Enforced where |
| --- | --- | --- |
| UI frame | 60 fps, 8 dp grid | UI layer (not built) |
| Standard transition | 300 ms (tier-dependent 0–400) | `QualityConfig::effective_animation_ms` |
| Progress updates | 250 ms | `playback::engine` |
| Output buffer | 2 s | `playback::output` |
| Engine tick | 20 ms | `playback::engine` |
| Decode budget | must exceed 1× realtime; the #4 criterion is **at least 10×**. AAC: 81×. **Opus: passes** — 262.9× / 208.3× / 175.1× sustained on the three real streams through the production wrapper, and 893.0× release / 53.4× debug on the 100 s fixture (2026-12-08, DECISION #12) | #4 criterion; `core/tests/opus_throughput.rs` covers only the fixture |
| Opus decode, measured (2026-12-08) | decode-only, release, production wrapper, full streams: `dQw4w9WgXcQ` **262.9×**, `hTWKbfoikeg` **208.3×**, `WNcsUNKlAKw` **175.1×**. Whole-file difference against ffmpeg: **-89.1 / -83.6 / -123.8 dBFS**; worst 1 s: **-77.7 / -66.6 / -104.5**; frame-count error 10.4 / 4.3 / 6.2 ms. Seek at 60 s / 120 s with the 320 ms pre-roll, first 80 ms: **-116.4 / -121.3**, **-107.5 / -113.2**, **-149.8 / -132.7 dBFS** | temp probe, removed; numbers in the #12 report |
| Seek | local, measured 0 ms | `docs/ERRORS.md` E-009 |
| Position after seek | `base_frames + (frames_played − seek_base_played)`, where `seek_base_played` is the cumulative counter read after the output is silenced and cleared, immediately before reactivation | DECISION #14; `core/src/playback/engine.rs`; the counter itself is never reset |

---

## 11. Known debt and risks

| # | Debt | Repayment trigger | Issue |
| --- | --- | --- | --- |
| 1 | ~~First note waits for the full spool~~ — repaid: the loader hands the stream over once 128 KiB is on disk and the decoder reads the growing spool, so the first note is ~1.4 s live | — | #3 |
| 2 | ~~An in-flight download cannot be cancelled~~ — repaid: the loader reads one flag between range requests, so Stop and Load cancel it | — | #3, #8 |
| 12 | ~~An in-flight refresh blocks the engine thread for up to 20 s~~ — repaid: acquisition runs on the loader thread, so Stop is answered within 250 ms | — | #8 |
| 3 | ~~A crash leaves `infi-g-stream-*.m4a` in temp; cleanup only runs on drop~~ — repaid: `decoder::sweep_orphan_spools` sweeps spool-shaped files older than 24 h at engine start | — | #3 |
| 9 | ~~Format chain narrowed to MP4/AAC on 2026-12-04~~ — repaid by DECISION #16: AAC from any client first, Opus/WebM only when no client has AAC, one stream returned | — | #2, #16 |
| 10 | ~~No re-resolve on a 403 during playback~~ — repaid: mandatory refresher, refresh inside the spool | — | #6 |
| 4 | ~~`symphonia` MPL-2.0 unconfirmed~~ — repaid: MPL approved for unmodified dependencies, notice shipped | — | #1 |
| 4 | No automated licence check in CI | the first dependency added after 2026-12-04 (manual re-check) | — |
| 5 | Output is F32-only | if a device reports an I16 mix format | — |
| 6 | No UI/FFI layer, so nothing is verified end-to-end through Compose | M7 | — |
| 11 | Opus seek placement within one packet (measured 2 ms early); the reported position follows the formula above and is exact after a mid-track seek (#14) | (a) >10 ms on a real Opus stream, (b) a feature needing sub-packet alignment, (c) a lyrics/position lag traced to seek placement | #9, #14 |
| 14 | A seek past the downloaded edge waits for the sequential download (7.28 s to 90 s of a 213 s track, live); the target is remembered, the output stays silent while it waits, then playback resumes there | M4 or the first scrubbing UI: seek beyond the downloaded range needs a ranged fetch at the target | #11 |
| 13 | ~~`opus-decoder` 0.1.1 is vendored with one local patch (anti-collapse mask in `u32`)~~ — repaid by DECISION #12: `rusty-opus` 1.2.1 is unmodified from crates.io, has no dependencies or build script, and `vendor/opus-decoder` is gone | — | #10, #12 |
| 15 | `rusty-opus` carries 113 `unsafe` blocks and 74 `unsafe fn` in 42,412 lines and has a single maintainer, while decoding network bytes | any one: a published memory-safety advisory; no upstream release for 12 months; an unexplained crash or caught decoder fault in the field; the owner asks for process isolation | #12 |
| 16 | ~~A mid-track seek reported the target plus the pre-seek position, because the cumulative output counter was never rebased~~ — repaid by DECISION #14: the counter is snapshotted when a seek takes effect, and the formula is above | — | #14 |
| 17 | No decode-time fallback between formats: if an AAC URL opens but fails to decode, the load fails instead of re-resolving the same clients as Opus | the first track whose AAC URL opens but fails to decode, or any decision to prefer Opus | #16 |
| 18 | yt-dlp and InnerTube failure classification matches message text; the health check classifies the same way and its canary is the drift detector | the first `classification drift` warning, or a misclassified live failure | #15, #19 |
| 19 | No app-managed yt-dlp updater: the tool is never bundled, downloaded or updated, so a stale copy is the user's responsibility (a discovery warning fires after 60 days) | a separate consultation when the owner wants one | #15 |
| 20 | The health scheduler is not started by any runtime yet: `spawn_scheduler` exists and is tested, but nothing calls it, so the daily lines appear only from the `health` example | M7, when an application runtime exists | #19 |
| 21 | Local album/artist fallback uses synthetic browse ids (`local:album:<title>`, `local:artist:<name>`) because `tracks` stores no YouTube album/artist browse ids; those hits are display results, not openable YouTube pages | M4, when the library schema stores real browse ids | #21 B3.1 |
| 22 | Browse shelf parsing tracks raw renderer/item shapes in `streaming::browse`; unknown renderers are skipped and counted, but their content is unavailable until the parser is extended | a sustained unknown-shelf warning for a content shelf (the home `musicTastebuilderShelfRenderer` prompt is expected), or a shelf unexpectedly losing its items | #21 B3.2 |
| 23 | System-locale fallback for browse region/language reads locale environment variables (`LC_ALL`/`LANG`/`LANGUAGE`) because no OS locale API is in the dependency set; when none yields a region, no region override is sent (cache key `-`), never a guessed `US` | M7, when the shell can supply the platform locale (or a DECISION adds a locale dependency) | #21 B3.3 |
| 7 | Android untestable (no SDK on the build machine) | M8 | E-002 |

Risk: the whole streaming path depends on `innertube-rs` internals and one
vendored patch. An upstream bump must re-apply `.http1_only()` (E-005) or the
session bootstrap fails with HTTP/2 resets; the written routine, including the
live proof and the rollback, is `docs/INNERTUBE-UPGRADE.md` (DECISION #19). That
is now the only vendored patch
in the tree: the Opus side runs on unmodified `rusty-opus` 1.2.1, exact-pinned,
so a bump is a deliberate version change rather than a re-applied hand fix
(DECISION #12, debt 15).

| 24 | Lyrics scoring weights are a first calibration without field data (DECISION #27); wrong-version risk is mitigated by gates + consensus, not eliminated | a measured wrong-lyrics rate on real tracks retunes the weights under a new DECISION | #27 |
| 25 | lrc.red not built: its search returns metadata only, so lyrics need a second request, over the one-request-per-provider-per-track rule as written | a DECISION revisiting that rule for two-request providers | #27 |
| 26 | Deezer `/search/track` returned totals with zero rows for every query on 2026-12-14 (anonymous rows withheld upstream; `/track/{id}` still answers), so the Deezer stage contributes no candidates today | re-probe Deezer search when the chain is next touched; if rows return, no code change is needed (the parser is built) | #29 |
| 27 | Metadata matching thresholds (title 0.85 / artist 0.70 / duration 3 s) are a first calibration; the live probe matched a bootleg-live Nirvana recording within them | a measured mismatch rate in field use retunes the thresholds under a new DECISION | #29 |
| 28 | Import credentials are per-call only; nothing secret is stored (`accounts.auth_json_encrypted` holds `{}`), so imports need credentials supplied each run until a storage DECISION | B6 settings phase: keyring/encrypted-store DECISION (a new crate needs its own consultation) | #30 |
| 29 | Apple Music and Tidal imports are `not_configured`: Apple needs a MusicKit developer key, Tidal a registered OAuth app — neither exists for infi-G | a developer-app/credential DECISION provides them; adapters slot behind the same trait | #30 |
| 30 | ListenBrainz submission is pinned by scripted-server tests only: live API responses were bot-checked from this machine during research, and no user token was available | first real-token drain (harness with `INFI_G_LISTENBRAINZ_TOKEN`) verifies the live shape; adjust payload if ListenBrainz rejects it | #31 |
| 31 | Last.fm delivery deferred: needs a registered API key/secret + per-user session, none of which exists for infi-G | a credential/app-registration DECISION; the outbox is provider-neutral so delivery slots in without schema change | #31 |
| 32 | Last.fm rejected (senior decision 2026-12-15): ListenBrainz is the sole, default-off scrobbling backend; no Last.fm credential is embedded or accepted | revisit only on a new DECISION | #31 |
| 33 | JioSaavn-first only bites for query-style track ids: `ResolveChain::resolve` passes just a track id, so YouTube ids are refused instantly by the Saavn source until resolve becomes metadata-aware (title/artist/duration into sources) | a DECISION on metadata-aware resolve (chain signature change) | #31 |
---

## 12. How to verify the current state

```bash
cargo check --all-targets
cargo test                      # 198 tests; the 15 device-opening tests run locally only
INFI_REQUIRE_FFMPEG=1 cargo test -p infi-g-core --test opus_conformance
                                # the Opus gate: a missing ffmpeg CLI fails here
cargo test --release --test opus_conformance   # same gate with overflow checks
cargo clippy --all-targets -- -D warnings

# live, needs network and an audio device
cargo run --example resolve -- dQw4w9WgXcQ
cargo run --example play -- dQw4w9WgXcQ 12 90000   # 12 s, seek to 90 s
INFI_G_LOG_DIR=target/tmp/health cargo run --example health   # health check, once
INFI_G_LOG_DIR=target/tmp/browse cargo run --example browse   # B3.2 browse probe, once
```

CI (`.github/workflows/ci.yml`, DECISION #20) runs the same gates on
`windows-latest` for every push to `main` and every pull request: both clippy
runs and `cargo test` with the 15 device-opening tests named in
`.github/ci-skip-device-tests.txt` skipped, and the executed count printed and
checked (183 of 198 at the time of writing). **Known gap:** the runner has no
audio device, so those 15 tests, and any test added to the list's "local-only
timing" section, are covered by local Tier 2 only.

Acceptance for playback, as measured: `loaded` reports the real duration and
device format, a seek lands on the requested millisecond, and no `Failed` event
is emitted. For AAC the position advances at 1.0× wall clock; for Opus it also
tracks 1.0× wall clock and decodes at 175–263× realtime, so the #4 budget
passes (§10, DECISION #12). Audio content itself has **not** been confirmed by a
human listener.
