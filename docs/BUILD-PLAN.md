# infi-G — Build Plan

Scope: free, open-source music player for **Windows first, Android second**.
Rust core + Compose Multiplatform UI. MIT, no GPL. Guest mode is always
100% functional; login only adds features.

Spec sources live in `C:\Users\aryan\Notes` (read them, do not copy GPL code
from reference projects).

---

## Milestones

### M0 — Workspace + core skeleton ✅

- Rust workspace, `core` crate.
- Error classification + retry wrapper.
- Quality tiers + overrides + detection.
- Rotating logs, `errors.log`, crash dumps, panic hook.
- SQLite dual pools + initial schema + FTS.
- Docs: handoff, errors, API decisions, this plan.

Done when: `cargo check`, `cargo test`, `cargo clippy -D warnings` pass.

### M1 — Streaming resolve + Windows playback (in progress)

- `innertube-rs` client chain: `WEB_REMIX` → `ANDROID_VR`. ✅
- `stream_cache` read/write with TTL; 403 mid-playback re-resolve. ✅
- Audio engine on Windows: symphonia decode + cpal/WASAPI output, spooled
  stream input, resampling to the device rate. ✅
- Position/duration events (`PlayerEvent`), seek, pause, volume. ✅
- Error paths: geo-block, removed track, network drop, expired URL. ✅
- Re-resolve on a 403 *during* playback: **implemented** (DECISION #6) — the
  engine's mandatory refresher invalidates and re-resolves, then resumes at the
  next unwritten byte.
- Still open in M1: yt-dlp fallback source; progressive spooling so playback
  does not wait for the whole file (M1.5).

Spec: `1 Streaming Playback`, `10 Final Summary`.

### M1.5 — Progressive spooling (before M4)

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

### M2 — Search (in progress)

- Suggestion endpoint + 80 ms debounce + request cancellation. ✅ endpoint
  (`MusicSearch::suggestions`); debounce and cancellation are UI-side and
  still open.
- Parallel full search (songs/albums/artists/playlists) and merge. ✅ four
  tasks merged into `SearchResults`; songs + music videos deduped; pagination
  via continuation token. Live: 20 / 20 / 15 / 20.
- **Local FTS fallback when offline; prefix cache.** ✅ query
  (`db::search_local`, quoted tokens, prefix on the final token, bm25 ranking);
  ✅ wired through `SearchService` — `all`/`songs` fall back to the library when
  the network fails and mark the answer `local`, `local()` is the 0 ms first
  paint; ✅ prefix cache with a TTL for suggestions and results
  (`cached_suggestions`/`cached_results` name the prefix they answered from).
- Play straight from the dropdown. ❌ (needs the UI shell)

Spec: `4 Search`.

### M3 — Home feed + browse

- `browse("FEmusic_home")`, charts, moods/genres.
- Local "Listen again" from play history; region handling
  (`gl` + `formData.selectedValues`).
- Shelf model + paging; stale-while-revalidate.

Spec: `5 Recommendation Home Feed`.

### M4 — Library, playlists, queue

- Queue state machine, shuffle, prev (3 s rule), track-ended + scrobble.
- Local playlists CRUD; liked songs; recently played.
- Import from Spotify / YTM / Apple / Tidal / Subsonic / Jellyfin
  (each behind its own account status).

Spec: `6 Account Login Playlist Extraction`, `## 7'S CONTINUATION` §25.

### M5 — Lyrics + metadata

- Lyrics chain: YTM → lrc.red → Unison → LRCLIB → lrcmux → plain.
- Line-level and word-level rendering; cache in `lyrics_cache`.
- Metadata chain: Deezer → iTunes → MusicBrainz → CAA; ISRC matching.

Spec: `2 Lyrics`, `3 Metadata`.

### M6 — Downloads + scrobbling + settings

- Download pipeline (FFmpeg transcode/copy, metadata embed, verification).
- ListenBrainz primary, Last.fm secondary, offline queue.
- Settings tree, quality UI, log export, crash report dialog.

Spec: `## 7'S CONTINUATION` §24, `9 Scrobbling`, `10 Final Summary`.

### M7 — Compose Multiplatform shell (desktop)

- Sidebar, mini player, Now Playing, library, search, settings.
- Dynamic color from album art, Haze, staggered shelves, reduce motion.
- WCO title bar + tray + taskbar playback.

Spec: `7 Design UI`, `Custom Window Frame`, `System Tray`.

### M8 — Android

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
