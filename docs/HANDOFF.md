# infi-G — Agent Handoff & History

Living document. **Read this first, update it last, every session.**
Newest entry on top. Keep entries short: what changed, what was decided, what
is next, and what is blocking.

**ACTIVE AGENT: deepseek-opencode since 2026-12-06 15:50 (handover from deepseek-main, usage limit)**

## Current task

| Field | Value |
| --- | --- |
| Agent | **deepseek-opencode** |
| Date and time | 2026-12-20 (session 40, History, local playback, local tags, info dialogs and recommendation country #32; owner-directed) |
| Issue and decision | #26 closed completed after REVIEW ACCEPTED. DECISIONs implemented in order #28 (B4.2 model+cache), then #27 (B4.1 fan-out), then #29 (B4.3 metadata). Tier 2 process change from #26 REVIEW applied (clean status + CI per commit; cold Tier 3 at phase end) |
| Last green commit and test count | the `#28:` commit (tip of `main`); **215** tests (208 lib, 1 loader cancellation, 4 Opus conformance, 1 Opus throughput, 1 Opus mutation); clippy clean with and without `test-knob`; Tier 2 in the working tree, clean status + CI url per report (REVIEW #26) |
| WIP branch | none — work is on `main`, pushed |
| Acceptance items done | #8 M1.5, #11, #10, #4, #9, #12, #13, #14, #17, #16, #15, #20, #21 B3.1-B3.3 + region fix, #23, #25, #18 measurement |
| Acceptance items remaining | (a) senior REVIEWs of #28/#27/#29/#30/#31 reports; (b) B7 facade freeze after B6 review; (c) M2 UI-side debounce in M7; (d) UI after B7. B6 done on owner instruction ahead of a senior DECISION (Last.fm deferred, no registered key) |
| Commands to resume | `cd /c/Users/aryan/Documents/infi-G && git status && cargo clippy --all-targets -- -D warnings && INFI_REQUIRE_FFMPEG=1 cargo test` (Tier 2; see `consult/IMPLEMENTER.md`) |

Related docs:

- `consult/IMPLEMENTER.md` — role, channel, shift rules, reporting.
- `docs/ONBOARDING.md` — cold start: layout, toolchain, commands, traps.
- `docs/BUILD-PLAN.md` — milestones and scope.
- `docs/ERRORS.md` — error/solution log (every failure, with the fix).
- `docs/API_DECISIONS.md` — dependency and license decisions.
- [`consult/README.md`](../consult/README.md) — the Senior Consultant channel:
  `PLAYBOOK.md`, authoritative `PROJECT.md` / `ARCHITECTURE.md`, `STATE.md`,
  `DECISIONS-GIVEN.md`; live consultations are GitHub issues labelled
  `consultation-needed`.

---

## 2026-12-23 — Session 41: cover and audio disk cache (#33, owner-directed)

- Cover cache: `Artwork` keeps decoded covers on disk under
  `~/.infi-g/data/cache/covers`, keyed by the SHA-256 hash of the cover URL.
  A cover is fetched once and reused from disk after restart. The disk store
  is bounded (1500 files / 512 MB, oldest evicted), writes go through a temp
  file, and concurrent loads of the same URL share one fetch. Local file
  artwork is read directly and not cached.
- Audio cache: new Core `playback::cache::AudioCache` stores completed stream
  downloads under `<data_dir>/cache/audio/<hash>.m4a`, bounded at 1 GiB with
  least-recently-used eviction. `Core::resolve_and_load` and the playback
  loader open a cached file directly, so a replay needs no URL resolve and
  no network. Incomplete, cancelled or failed downloads are not cached.
  `Player::start` keeps no disk cache (tests); the facade uses
  `Player::start_with_cache`.
- Unit tests for the audio cache (round-trip, replacement, prune order) pass:
  3 passed. `cargo build -p infi-g-core` is clean and `:app:compileKotlin`
  passed. Playback from the cache was not run in the app window.

---

## 2026-12-20 — Session 40: History, local playback, local tags, compact Downloads and recommendation country (#32)

- History: new Core `library_record_play` (history-only insert, no scrobble)
  called on playback start; App fills a missing duration before recording and
  refreshes Recent. New `library_clear_history` wired to the History button.
  Live DB check: `yt:a5HS7oQkiXU` and `yt:YSzfzDcmS04` rows present and shown
  in the History view.
- Downloads play the local file: `loadTrackBlocking` checks the `local:`
  prefix, the downloads state, then a synchronous Core `downloads_list` lookup.
  Local/downloaded playback skips network lyrics and high-res cover fetches.
  Core log: `loaded in 14 ms, 4703298 bytes spooled` equals the BAND4BAND file
  size; the Downloads row shows Playing, with no network metadata/lyrics lines.
- Local tag extraction: new `core/src/library/local.rs` uses symphonia to read
  ID3v2/MP4/Vorbis/FLAC tags, duration and average bitrate, with a cleaned
  filename fallback (`02 - X` becomes title X, not artist "02"). Exposed as
  `local_inspect_file`. `library_local_tracks` persists local rows;
  `AppModel.refreshLocalTracks` loads them at startup, re-inspects each file
  to repair old bad metadata, and refreshes the current/queue entries.
  Probe: 6 real FLAC/M4A/MP3 files plus the downloaded BAND4BAND return proper
  tags; DB rows now show e.g. "Fuck My Computer" by Ninajirachi and
  "Civilian (performed by Wye Oak)" as title.
- Downloads UI: compact 56dp rows (40dp art, title, artist/status, duration/
  Playing/Failed) with an always-visible three-dot menu: Song info, Open in
  folder, Delete download. `RiffSongInfoDialog` shows title, artist, album,
  duration, quality/bitrate, format, size, path, date added/downloaded and
  close; `RiffDropdown` popups are now capped in width/height and scroll, so
  long lists fit on screen. My files rows use `RiffTrackRow(customMenu=...)`:
  Song info, Open in folder, Play next, Add to queue, Add to playlist.
- Sidebar: removed the pin icon from sidebar rows, the Favorites nav item and
  the Albums/Queue tabs (single "Playlists" section); the duplicate Liked
  Songs playlist row is filtered because Liked Songs already appears above.
- Recommendation country: Core `browse_set_region` stores/deletes the
  `region` setting (uppercase 2-letter code, blank = Auto) and clears
  `browse_cache`; Settings → Tracks has a 50-country dropdown persisted in
  UI settings as `recommendationCountry`, applied on start and on change with
  a Home reload. Live check: selecting India then United States wrote
  `region` in DB and reloaded Home; Auto removed the row and cleared the key.
- My files now owns Local files and Downloads as two tabs (segmented control
  in the My files header). The separate Downloads sidebar item is gone;
  `downloads` navigation maps to My files with the Downloads tab selected.
- Region changes refresh immediately: the Settings dropdown calls
  `applyRecommendationCountry` directly and persists the value at once. Old
  Home shelves and Top chart tracks clear at once (skeleton shows), stale
  in-flight loads are ignored with sequence counters, `browse_set_region`
  clears the Core browse cache, and Home + Charts reload in parallel. An
  active search reruns when the country changes.
- Panel resize lag fix: sidebar and right-panel widths now live in state
  objects read only by their host composables, so dragging a resize handle no
  longer recomposes the whole app. The vinyl spin angle is read only inside
  `graphicsLayer`, so the right panel no longer recomposes every frame while
  spinning.
- Compiled only (`:app:compileKotlin`); the owner will check the UI.
- Now playing cover shapes: Settings → Tracks has a "Now playing cover shape"
  dropdown stored as `coverShape`: Rounded, Square (small 8dp rounded corners),
  Circle, Hexagon, Octagon, Diamond, Star and Leaf. Old "Squircle" values map
  to Square. The right-panel artwork now sizes from the panel constraints,
  about 220dp in the default window, up to 440dp when the window or panel
  grows, and down to 120dp when small. `RiffArtwork` accepts a custom `shape`.
  Compiled only; the owner will check the visual result.
- Sidebar collapse: the left panel can collapse to a 76dp icon-only rail.
  The banner has a collapse button; the rail shows the app logo, nav icons,
  playlist covers and a 2x2 bottom bar (Settings, Presets, New playlist,
  Expand). Dragging the resize handle left past the minimum snaps it closed,
  dragging right expands it, and double-click resets. State persists as
  `sidebar_collapsed` in UI settings. Verified by screenshots: toggled closed,
  restarted the app to confirm it opened collapsed, then expanded it back.
- Checks: `cargo build -p infi-g-core`, local lib tests (2), browse test (1),
  Core probe, local file probe, `:app:compileKotlin` all passed. Screenshots
  reviewed for Home sidebar, My files header/rows, Downloads rows/menu/song
  info, local playback and History. Not visually reviewed: the resized song
  info dialog after the 205dp height bump and the local row menu.

---

## 2026-12-19 — Session 39: playbar seek, loading states, working downloads (#32)

- Playbar scrubber: replaced the moving wavy bar with a straight 32dp
  seek bar (4dp rail, primary fill, round white-ring knob, 8dp inset).
  Drag previews the time label and release seeks through `player_seek`.
  Verified in the running app: clicking at ~63% moved Baarish to 3:51.
- Loading states: the play/pause button becomes a spinner while
  `playbackState == "loading"` (start/next/prev/ended), and a new track
  resets the position to 0 immediately. Verified by a fast capture on Next.
- Downloads: core `download_url` now uses Riff's bounded 256 KiB ranged
  requests with Riff headers, query-range 403 fallback and one refreshed-URL
  retry from the facade. Fixed the range end overflow found by the new test.
  Verified with the live DLL: `yt:Bgq6ofooMlA` downloaded a 5.9 MB `.m4a`
  in ~11s, and a download started from the app playbar created a new file
  in `~/Music/infi-G`.
- Download UI: `AppModel.downloadTrack` tracks busy tracks, shows a toast
  with a spinner through Resolving/Downloading (no auto-dismiss while
  loading), shows a spinner in place of the playbar download icon, and
  reports Downloaded / Download failed from the real job result.
- Removed the playbar pencil (edit track metadata) button: no working
  metadata editor exists, so the option is gone for streamed tracks.
- Removed the "Wavy progress bar" setting; "Progress bar knob" defaults on.
- Core checks: `cargo clippy -p infi-g-core --all-targets` clean,
  `cargo test -p infi-g-core` 341 passed. The stale-load engine test now
  expects two refusals (ranged + query-range fallback) before the delayed
  refresh. Live probe: 10/10 different songs played (album, community
  playlist, singles), and seeking to 60s/10s landed at 60310/10770 ms.
- Desktop compile passes; app window screenshots reviewed for the straight
  seek bar, loading ring and download spinner.

## 2026-12-18 — Session 38: Riff 0.8.2 boot skeleton and Home compact tracks (#32)

- Added `RiffBootSkeleton` matching Riff 0.8.2 `#boot-skeleton`: black
  screen, centered search pill, 3-column panel grid (280 | 1fr | 320) and
  76dp bottom bar with staggered 1.35s shimmer. Shown while Core and the
  first Home feed load, then fades over 160ms (12s safety cap).
- Home "Jump back in" now uses Riff 0.8.2 `.home-compact-grid`: up to 10
  recent tracks (liked songs fallback) in a 2-column grid, 42dp covers,
  title, artist + explicit badge, duration and vertical three-dot menu.
- Home "Top chart" uses the Core charts feed (first chart playlist via
  `browse_feed charts` + `browse_playlist`) in the same compact grid.
  The promo card was removed from Home.
- Verified by screenshots of the running app: boot skeleton matches the
  reference wireframe; loaded Home shows Top chart compact rows.
- Still old (pre-0.8.2) Riff chrome on the loaded screen: Your Library
  sidebar, top bar, right credits panel and playbar not yet ported.


## 2026-12-18 — Session 37: Riff UI port — playback region fix and Riff row parity (#32)

- Streaming: `IosSource` is now the first source in the default chain
  (`default_sources_with_ytdlp`), matching Riff's direct IOS player client.
  Live C-ABI probe: `yt:x30_IHP1x3s` resolved (previously the WEB_REMIX
  UNPLAYABLE/region refusal stopped the chain); a genuinely removed video
  still reports unavailable.
- Riff parity fixes:
  - `RiffArtwork` placeholder is flat `surface-container-highest` with the
    music-note icon (no coloured gradient covers).
  - Explicit badge matches Riff `.explicit-badge`: 14×14, radius 3, 9 sp/800,
    #9e9ba8 background, #121212 "E", placed before the artist name.
  - Track rows and Home tiles use Riff's three-dot `RiffIcons.more` button
    that opens the track dropdown menu (anchored at the row's right edge).
  - Home track tiles and the sidebar banner Radio pill now do real work:
    Radio shuffles a queue from home shelves, recent and liked songs.
  - Queue covers in the sidebar and Queue view use the track artwork.
  - Sidebar Settings gear opens the settings overlay (`openSettings()`);
    removed the SoundCloud disabled toasts/options from the top nav,
    Search engine dropdown and Integrations list.
- Checks: `cargo clippy --all-targets -- -D warnings` clean, focused
  `cargo test -p infi-g-core streaming::ios` 3 passed, `:app:compileKotlin`
  passed, `:app:run` smoke started the window without exceptions.
- Not visually reviewed: owner should check the new badge, three-dot menu,
  queue covers, Radio and Settings overlay in the app window.

## 2026-12-17 — Session 36: Riff UI port — Home quick picks tracks and track context menu (#32)

- Home "Home" section now shows the Riff quick-tile grid: Liked songs,
  up to five recently played single tracks, then saved playlists to fill
  the six tiles. Clicking a track tile plays it; each track tile has a
  hover options button and right-click support.
- Track context menu (Riff `.riff-ctx-menu`): Favorite / Remove from
  Favorites, Add to playlist (dialog lists local playlists and calls Core),
  Add to queue, Share link (clipboard), Download (Core downloads). It opens
  on right-click or the row/tile options button for every track row.
- Verified: `:app:compileKotlin` passed, `:app:run` smoke-tested. UI not
  visually reviewed.

---

## 2026-12-17 — Session 35: Riff UI port — YouTube library import, video banner media (#32)

- Core: `youtube_import_library` uses the stored OAuth access token to read
  the user's YouTube playlists and items (YouTube Data API v3, read-only),
  then imports them into the library with `import_candidate_list` (playlist
  per YouTube playlist). The sign-in dialog starts this import on success,
  and Settings → Integrations shows "Import library" once signed in.
- Core: `banner_video_frames` extracts looping video-banner frames with the
  configured ffmpeg (10 fps, first 10 s, max width 360 px) into
  `<data_dir>/banner-video/<hash>` and returns the frame paths.
- Kotlin: `RiffBannerBackdrop` plays those frames at the returned fps for
  mp4/webm/mov/mkv/m4v files; the Settings banner picker accepts video files
  and reports "first 10 seconds loop".
- Verified: clippy clean, 330 tests pass, DLL rebuilt, `:app:compileKotlin`
  passed, `:app:run` smoke-tested. Neither the video banner playback nor the
  YouTube import was visually/end-to-end checked (needs a real video file and
  Google OAuth credentials).
- Remaining: plugin runtime is skipped by owner decision.

---

## 2026-12-17 — Session 34: Riff UI port — HQ enhancer, YouTube sign-in, sidebar/home layout (#32, owner-directed; plugins skipped)

- Core: `AudioSettings` gained `hq_enabled`, `hq_engine` (0 hqmusic-3,
  1 glyphs-7B, 2 fyro1.1), `hq_vocal`, `hq_air`, `hq_bass` and `normalize`.
  `FxChain` now runs the HQ chain (bass shelf 90 Hz, vocal peak 2.5 kHz,
  air shelf 9 kHz, compressor + limiter, harmonic saturation, loudness
  normalize) before EQ. Facade/FFI: `youtube_auth_start`,
  `youtube_auth_status`, `youtube_auth_cancel` run the Google Desktop-app
  loopback flow (`INFI_G_GOOGLE_CLIENT_ID` / `_SECRET`); `library::google`
  is no longer gated behind `test-knob` because the facade uses it.
- Kotlin: audio drawer Enhance tab now drives the HQ DSP; YouTube sign-in
  dialog opens the consent URL in the system browser, polls status and
  keeps tokens in memory for the session; sidebar renders Riff's nav list
  (Home/Favorites/Albums/My files/History/Queue) in the saved order;
  Settings → Customize sidebar & home layout dialog reorders both lists and
  resets them; Home renders sections in the saved `homeOrder`.
- Verified: clippy clean, 330 tests pass, DLL rebuilt, `:app:compileKotlin`
  passed and `:app:run` smoke-tested with no app exception. UI itself was not
  visually reviewed.
- Still open: video (mp4/webm) banner media needs a video renderer (image
  banners work); plugin runtime skipped by owner decision. YouTube tokens
  are not yet wired into the playlist import flow.

---

## 2026-12-17 — Session 33: Riff UI port — karaoke styling, lyrics editors, audio drawer, banner, playbar visualizer (#32, owner-directed)

- Core: `LyricsService` now uses `<data_dir>/custom-lyrics` so user LRC/plain
  overrides win over cache/providers; new facade + FFI `lyrics_save_custom`
  (title, artist, text; empty removes the file). `AudioSettings` gained
  `eq_low` (200 Hz shelf), `eq_mid` (1 kHz Q0.9 peak), `eq_high` (4 kHz shelf)
  and `eq_bands` (10 peaking bands Q1.1 at 32 Hz..16 kHz), implemented as RBJ
  biquads in `FxChain`; new facade + FFI `player_set_audio` applies arbitrary
  audio settings. Core DLL rebuilt; clippy + tests run.
- Kotlin: `RiffKaraoke.kt` karaoke styling panel (font, alignment, size,
  weight, line spacing, animation style/speed, visualizer toggles, connected
  wave, opacity, background blur, reset) applied live to TV karaoke and
  persisted in ui-settings; blurred cover backdrop; connected wave visualizer.
- `RiffExtras.kt` adds: custom lyrics editor modal and sync mode overlay
  (Space/click timestamping, LRC save through `lyrics_save_custom`), audio
  drawer (Tempo: pitch-preserved speed, pitch-coupled speed, pitch, gain;
  Effects: reverb/distortion/echo; Equalizer: 3-band + 10-band; Sleep: 15/30/
  45/60 min fade-out-pause, end of track, turn off), playbar visualizer
  (compact icon or behind-bar wave, opacity/sensitivity/smoothness, liquid
  wave), and right-panel banner backdrop (Fit/Zoom/Stretch, blur, opacity,
  fade; local image file via Settings → Banners → Banner media).
- Wired right panel Edit/Sync to the new editors, playbar Audio icon to the
  audio drawer, and audio settings restore/apply on Core ready.
- Remaining honest gaps: audio drawer "Enhance" tab (HQ compressor/saturation
  engine not in Core), video (mp4/webm) banner media needs a video renderer,
  YouTube sign-in window (OAuth helpers exist in core but no facade/FFI flow),
  custom sidebar/home layout editor (our sidebar does not yet render Riff's
  nav-item list), plugins runtime (requires JS engine dependency).

---

## 2026-12-17 — Session 32: Riff UI port — karaoke, lyrics, vinyl, ripple, shimmer (#32, owner-directed)

- Ported the remaining Riff motion/features in Kotlin/Compose over the same
  Rust core: `RiffKaraoke.kt` adds the fullscreen TV karaoke overlay
  (tvk-in 400ms / tvk-out 300ms cubic-bezier(0.4,0,1,1), tvkOrbit1..4 ambient
  blobs, cover side, word-fill lyrics, play/prev/next, seek bar, cover-mode
  toggle, lyric visualizer; Esc closes) and the shared word-fill lyric list
  (active word primary, past words on-surface, .72em paren words, 450ms
  cubic-bezier(0.786,0.648,0,0.935) line fade, auto-centre scroll).
- Right panel now matches Riff: 220px cover container, centered meta, Word/Line
  toggle pill, vinyl-spin mode (`vfx.vinylSpin` setting under Interface:
  radius 20 -> 50% over 400ms, 3s linear rotation while playing).
- Added `riffRipple` on buttons and track rows (550ms, 16% -> 0, soft edge),
  `riffShimmer` + `RiffSkeleton` for home and detail loading instead of the
  fullscreen spinner, `RiffPaneEnter` artist tab slide-in (260ms, 10px,
  scale 0.99), droplet toast enter/exit (340ms jelly / 200ms ease-in).
- Verified: `:app:compileKotlin` BUILD SUCCESSFUL; `:app:run` opened the
  infi-G window and ran the home feed through the core with no app exception;
  window was not visually reviewed (no clean foreground capture).
- Remaining Riff UI gaps: custom lyrics editor, custom lyrics sync editor,
  right-panel banner media, audio drawer (tempo/effects/EQ/sleep timer tabs),
  visualizer on the playbar, YouTube sign-in window, custom sidebar/home
  layout editor, karaoke styling panel, plugins runtime.

---

## 2026-12-17 — Session 31: Riff-exact UI port — motion layer (#32, owner-directed)

- Owner directive: keep the Rust core; port the Riff v44.1.1 UI exactly
  (every tab, animation and transition) to Kotlin/Compose.
- Commits: `f169ba6` core browse_album / browse_artist / browse_playlist
  detail commands; `986c083` Riff-exact tokens, chrome, views, widgets,
  settings overlay and motion layer; `13c599d` button hover/press motion.
- Motion from Riff styles.css: m3ContainerOpen 400ms on view change;
  m3FadeUp 350ms with stagger on home cards and shelves; sbRowFadeIn 240ms
  with min(i,12)*20ms delay on sidebar rows; settings overlay 190ms fade
  plus panel scale(0.95)/8px 200ms; buttons transition background 180ms
  (hover 8% / press 12%) and morph radius 220ms (pill 28->18, round 50%->40%).
  All motion is off under performance mode.
- Verified: `:app:compileKotlin` BUILD SUCCESSFUL; `:app:run` opened the
  window and loaded the live home feed through the core, no exception in the
  app or core log (screenshot of the window was not readable: another app
  covered it).
- Remaining Riff UI gaps: vinyl-spin cover effect, full karaoke/TVK screen,
  lyric karaoke word-fill animation, click ripple, shimmer skeletons,
  welcome/first-run, sign-in, artist pane slide-in, custom lyrics editor,
  banner media/video, sleep timer/visualiser.

---

## 2026-12-14 — Session 28 (continued): B4.3 metadata chain (#29)

- Research recorded first (`3ddcefe`); chain in the `#29:` commit.
  Live probe: 8 clean matches, 1 questionable (bootleg Nirvana), 1
  no-match on a wrong probe duration; Deezer search returns zero rows
  upstream today (parser built). Cold Tier 3 at this phase end.

---

## 2026-12-14 — Session 28 (continued): B4.1 lyrics fan-out (#27)

- Provider research recorded first (`b1aafa8`): ytm/unison/lrclib/lrcmux/
  plain built; lrc.red recorded unavailable (needs a second request).
- Fan-out + scoring implementation in the `#27:` commit; live probe
  (`--example lyrics`): 8 correct winners, 0 wrong, 2 correct G1
  no-lyrics (incl. a live-version candidate rejected).

---

## 2026-12-14 — Session 30: B6 downloads/scrobble/settings + B7 prep (#31)

- Owner-directed (no DECISION on #31/#32 posted); U0.x explicitly
  excluded. Research commit `484cce7`; implementation in the `#31:`
  commit. Last.fm deferred (no registered API key).
- B7 prep: `docs/FACADE-INVENTORY.md` + `examples/harness.rs`;
  cold Tier 3 at this phase end.

---

## 2026-12-14 — Session 29: B5 library, playlists, queue persistence and imports (#30)

- Owner-directed start ahead of a senior DECISION on #30 (none posted);
  choices recorded in `consult/DECISIONS-GIVEN.md` #30 entry.
- Research commit `d88f589`; library + imports in the `#30:` commit.
  Cold Tier 3 at this phase end.

---

## 2026-12-14 — Session 28: B4.2 lyrics model and cache (#28), #26 closed

- **#26 closed completed** after senior REVIEW ACCEPTED; the Tier 2
  process change from that review is in this commit (clean-status + CI
  per commit; cold Tier 3 at phase end only).
- **#28** (`#28:` commit): `core/src/lyrics/` model (four timing levels,
  provenance, score breakdown) + `lyrics_cache` cache over migration
  `0003` (replaces the unused 0001 placeholder). Next: #27, then #29.

## 2026-12-13 — Session 27: senior review follow-ups (#21 region, #23, #25, #18 measurement)

- **#21 region fix** (`16265e6`): unknown region sends no `gl` override
  (never `US`), caches under `-`, logs `region unknown (service default)`;
  regression test added.
- **#23 snapshot-diff** (`cdc0fdc`): loader-cancel test compares against a
  pre-action snapshot of this pid's spool files with a stale fixture
  present; deliberate-leak check (uncommitted, reverted) fails it. ERRORS
  recurrence 6.
- **#25 kill-helper observable** (`76656b8` + corrective `1014b3d`):
  helper outcome recorded test-visibly; assertions follow the documented
  guarantee; grandchild pid captured batch-natively; `tasklist` probes
  bounded at 5 s, polling ≤10 s; oversized fake is `type` of a cap+1 file.
  IMPLEMENTER.md gains the 60 s per-test budget + 5 s probe rule. ytdlp
  suite 4.87 s. Deliberate-break check fails the strong assertion.
- **#18 measurement** (no commit; probe deleted): 30 opens + 30 loads in
  one process. Open time does not grow (slope −22 ms/index, first10 median
  2064 ms vs last10 1958 ms); load-to-loaded +6% median shift within noise.
  No growth consultation triggered.
- **Tracing consultation** filed from the #19 REVIEW (inventory of all 20
  `tracing::` sites, options to connect them to `LogWriter`); nothing built.
- Gate: clippy clean both feature sets at `76656b8`; full runs flaked only
  on the known device/#25 classes under load before the corrective commit;
  fresh-clone Tier 2 at the final SHA cited in each report.

---

## 2026-12-13 — Session 26: region handling and the browse cache (#21 B3.3)

- `BrowseService` resolves region/language stored-setting-first, else the
  injected system locale for that request only (production: locale env
  vars, debt 23), and never writes settings — tested by row count. A
  dedicated guest session per `(region, language)` carries `gl`/`hl`; the
  shared session is reused untouched when it already matches. Responses
  echoing a different `gl` are logged (live home/charts carry no echo,
  probed).
- `0002_browse_cache.sql` adds `browse_cache(kind, region, language,
  feed_json, fetched_at, fresh_until, stale_until)`, idempotent and tested.
  Windows: home 15m/7d, charts 1h/7d, moods 24h/30d, expiry on read.
  Stale-while-revalidate: usable entries return immediately (`stale` past
  fresh) with a spawned refresh; failed/empty refreshes keep the row;
  misses fetch (≤5 pages) and write in the background (`await_background`
  joins them); no cache + no network returns an empty `offline` feed,
  never an error.
- Live probe (`cargo run --example browse` via `BrowseService`): cold home
  9/85, charts 3/50, moods 2/50 (`cache: false`); immediate warm run all
  three from cache (`cache: true`).
- Gate in the working tree: clippy clean with and without `test-knob`
  (after a `too_many_arguments` refactor of `browse_cache_put` to take the
  row struct). Full runs flaked only on the known #25 pair and one audio
  device test under host load; all pass standalone. **198** tests (191 lib,
  13 added). #21 now awaits review of the third phase report.

---

## 2026-12-13 — Session 25: browse shelf model for home/charts/moods (#21 B3.2)

- New `streaming::browse`: `MusicBrowse` fetches `FEmusic_home`,
  `FEmusic_charts` and `FEmusic_moods_and_genres` through the vendored
  session's per-request WEB_REMIX selection (vendor whitelist name
  `YTMUSIC`; session never mutated) and parses the raw response into the
  plain serde `ShelfFeed`/`Shelf`/`ShelfItem` model. The vendored explore
  parser loses shelf grouping and moods, so core parsing is deliberate.
- `feed` follows continuations for at most 5 pages per call. Unknown shelf
  renderers are skipped, counted in `unknown_shelves`, and logged under
  `browse` — never discarding known shelves (unit-tested). Display text now
  comes only from `text`/`simpleText` runs after the first live run showed
  endpoint params polluting titles (regression-tested).
- Live probe (`cargo run --example browse`, 2026-12-13): home 9 shelves /
  93 items with 1 unknown (tastebuilder prompt, WARN logged), charts 3/50,
  moods/genres 2/50.
- Gate in the working tree: clippy clean with and without `test-knob`;
  **185/185** tests (178 lib, 5 browse tests added). B3.3 (region + cache)
  not started; it begins only after the B3.2 report is posted.

---

## 2026-12-13 — Session 24: search-group pagination and local fallback (#21 B3.1)

- `MusicSearch` gained filter-specific continuation pagination for albums,
  artists and playlists (`GroupPage<T>` / `AlbumPage` / `ArtistPage` /
  `PlaylistPage`), using the vendored filtered search + continuation calls.
  `SearchBackend` and `SearchService` gained the matching six group methods.
- First-page semantics mirror songs: network wins; on failure albums/artists
  derive from the local FTS index and existing `tracks` columns (grouped by
  album/artist, synthetic `local:album:<title>` / `local:artist:<name>` ids,
  debt 21), playlists fall back to an empty `local` group until M4, and an
  empty local albums/artists library preserves the network error.
  `SearchService::all` fallback now includes local albums/artists.
  Continuation pages are network-only. No schema, dependency, error-class or
  resolve-chain change.
- Live probe (`cargo run --example search`, 2026-12-13): `arijit singh` —
  albums p1/p2 20/20, playlists p1/p2 20/20, artists p1 10 with no token
  (terminal for that query); `love` — all three groups p1/p2 20/20 including
  artists, proving artist continuation works when more results exist.
- Tests: 9 added (3 db derivation, 6 service). Gate in the working tree:
  clippy clean with and without `test-knob`; **180/180** tests (173 lib).
  B3.2 not started; it begins only after the B3.1 report is posted.

---

## 2026-12-13 — Session 23: resolver health check and the upgrade routine (#19)

- `streaming::health` runs one fixed track through every production source
  (directly, with the AAC-then-Opus pass) and a nonexistent canary through the
  full chain, and returns a plain-data `HealthReport` (serde, no lifetimes). The
  cache stays untouched by construction: `run_once` takes no cache, and the new
  `ResolveChain::classify_without_cache` takes none either (test: a resolving
  dry walk writes no row).
- The report is written to the existing log files under `[health]` as one
  `key=value` line per source, a summary, and a yt-dlp line; failures, a
  non-Permanent canary (`classification drift`) and a stale yt-dlp are `WARN`,
  so the release default level still records them. Schedule: first run 30–120 s
  after start, then daily with up to an hour of jitter, offline skipped
  silently, one retry after an hour, hard cap three attempts a day; the
  scheduler returns at once and catches a panicking run as a join error.
- Live run (2026-12-13, `dQw4w9WgXcQ`): `overall=ok`; `web_remix` 616 ms,
  `android_vr` 1004 ms, `ytdlp` 7002 ms, all MP4/AAC; canary Permanent;
  yt-dlp 2026.08.19, 116 days old, `stale=true` with the 60-day warning. The
  first run lost the version because a cold PyInstaller `--version` exceeded the
  5 s discovery deadline; `VERSION_DEADLINE` is now 15 s (the extraction bound).
- `docs/INNERTUBE-UPGRADE.md` records the monthly/on-both-clients-failing
  procedure: release notes, diff the vendored copy against the crates.io
  archive (only the `.http1_only()` hunk is allowed), re-apply, three resolves
  plus a 30 s play plus a health run, Tier 2, E-005 entry, rollback.
- Gate: clippy clean with and without `test-knob`; **171/171** tests (164 lib).
  CI green on the pushed SHA (`49089490658`: clippy both, "Executed 156 of 171
  tests (15 skipped)"). The fresh-clone gate went red five times on the same
  host-contention flake (seven `playback::engine` loading tests and
  `oversized_stdout_is_transient` at its 15 s deadline while Defender ran a
  scheduled scan; the same suite at `3f171be` fails identically, so it is not a
  #19 regression), then green: **171/171** in 54 s. Recorded as ERRORS.md
  recurrence 5 and added to consultation **#25**, which also covers the yt-dlp
  marker assertion and the unbounded `powershell` probes that stretched one lib
  run to 19 minutes. #19 does not change those tests.

---

## 2026-12-11 — Session 21: REVIEW #15 follow-ups

- The tree kill after the 15 s deadline is now bounded at **10 s**. On expiry
  the helper is killed (`kill_on_drop`) and the direct child kill still runs, so
  a stuck `taskkill` can no longer defeat the deadline. Pinned by tests: the
  constant is 10 s, and a helper that sleeps past an 800 ms bound is killed and
  never writes its marker.
- `test_support::audio_device()` recovers the guard from a poisoned lock, with
  a regression test that panics while holding it and then reacquires it. One
  failing engine test can no longer turn every later device open into a cascade.
  The true fix remains the `AudioOutput` test double consultation.
- `consult/IMPLEMENTER.md` gains the two standing rules: never rewrite pushed
  history (fix forward), and Tier 2 also runs
  `cargo clippy --all-targets --features test-knob -- -D warnings` whenever the
  change touches feature-gated code. `docs/ERRORS.md` gains a flake-recurrence
  log (test names, host state, first failure, outcome) for the audio-device
  flake. Recurrence 3 is recorded from the #15 clean run.
- Tests: **151** (144 lib; 3 new). `#17`, `#16` and `#15` closed as completed.
  Four consultation issues filed for the next block; none started.

---

## 2026-12-11 — Session 21: optional yt-dlp last resort (#15)

- `YtDlpSource` sits last in the chain and is added only when the tool is found
  (`INFI_G_YTDLP` → `tools\yt-dlp.exe` → `PATH`). A miss logs one info line and
  changes nothing: no source, no count, no request. The app never bundles,
  downloads or updates the tool.
- The tool runs with separate arguments (no shell), `--ignore-config
  --no-playlist`, audio-only format preference m4a then WebM, `-j` JSON, and
  `--` before the URL. Ids are validated as 11 characters from
  `A-Z a-z 0-9 _ -`; the 15 s deadline kills the process tree (so children and
  pipes cannot outlive the call), stdout is capped at 1 MiB, and the URL must be
  `https` on `.googlevideo.com`.
- Fixed failure table: unavailable/private/removed/region text is Permanent;
  rate-limit, sign-in, network and HTTP 5xx text is Transient; unrecognised
  errors and parse failures are Transient. Message-text matching is debt 18;
  the absent updater is debt 19.
- Live 2026-12-11 with yt-dlp 2026.08.19 on `dQw4w9WgXcQ`: sidecar-only chain
  resolved **1 source** as `ytdlp`, itag 140; the production downloader played
  it with loaded 2.10 s and **37.0 s played in 37.0 s of wall** (1.000).
  `aaaaaaaaaaa` returned Permanent. The default chain stayed at 3 sources with
  `web_remix` winning.
- `tokio` gains the `process` and `io-util` features; `Cargo.lock` gains no
  crate. Tests: **148** (14 new fake-sidecar tests). Next: B2 onward, waiting
  for the owner's next DECISION.

---

## 2026-12-11 — Session 21: AAC-first resolve, Opus second (#16)

- The chain is format-aware inside the existing client list: every client is
  asked for AAC/MP4 first; only when no client has AAC are the same clients
  asked for WebM/Opus, in order, and the first Opus URL wins. AAC from any
  client beats Opus from any client; one stream is returned, so the cache
  schema, `StreamSource` shape and facade are unchanged.
- Terminal classification keeps #7: permanent only when every failure was "no
  AAC"/"no Opus" (`no AAC or Opus format for <track> from any of N sources`);
  any real transient failure keeps the chain transient, and a geo-block still
  stops it. The #7 mixed tests and the geo-block stop test are unedited.
- Live proof (real network + device, `dQw4w9WgXcQ`, 213.1 s): default path
  resolved **MP4/AAC** (`web_remix`, loaded 1.87 s); forced Opus path resolved
  **WebM/Opus** (loaded 1.97 s), 10.0 s of audio in 9.9 s of wall, seek to 60 s
  from 10.2 s reported 60.0 s on the next tick, then 7.2 s of audio in 7.2 s.
- The live knob is the off-by-default `test-knob` Cargo feature plus
  `INFI_G_TEST_OPUS_ONLY`; the `play` example calls it only under
  `#[cfg(feature = "test-knob")]`, and production builds cannot reach it.
- Tests: **134** total (127 lib) — two new resolve tests, two new filter tests,
  and the permanent-error test renamed/updated to the new message. Next: #15
  (yt-dlp last resort); B2 onward waits for the next DECISION.

---

## 2026-12-11 — Session 21: gate tiers and the dev-profile debug level (#17)

- Tier rules land in `consult/IMPLEMENTER.md` (GATE TIERS) and
  `docs/ONBOARDING.md` §4: Tier 1 before every push, Tier 2 before every report
  (working tree plus a fresh clone at the pushed SHA with its own target dir),
  Tier 3 at the end of a phase or on a dependency change (empty target dir). The
  separate `cargo check --all-targets` is gone; clippy over all targets covers
  it. Path triggers decide which slow suite runs. One cargo job or probe at a
  time per target directory; contaminated runs are repeated.
- `[profile.dev] debug = "line-tables-only"`. Incremental rebuild medians:
  default 29.9 s, `line-tables-only` 13.0 s (56.5% faster), `debug = 0` 10.0 s.
  A throwaway panic still printed `core\tests\zz_panic_probe.rs:3:5`; the probe
  was deleted and no test changed. The `cargo test -- --list` set is identical:
  130 tests, empty diff.
- Next: #16 (AAC-first candidate list), then #15 (yt-dlp last resort). B2 and
  later stay blocked until the next DECISION.

- `Engine::position_frames()` now returns
  `base_frames + (frames_played − seek_base_played)`. `seek_base_played` is
  read after the output is silenced and its queue cleared, immediately before
  reactivation; the callback counts no frames while inactive. The cumulative
  counter is never reset.
- Every path that moves `base_frames` sets the snapshot: live seek, consecutive
  seeks, paused seek, the #11 deferred load seek, and the retry of a deferred
  seek (which now also clears the queue before reactivating).
- New tests in `core/src/playback/engine.rs`: a playing seek from 0/3/10 s to
  60 s must report inside `[T, T + elapsed + 250 ms]` and never decrease; two
  consecutive seeks each report their target; a paused seek holds exactly T; a
  seek to 109 s of 110 s still ends; the deferred load seek reports exactly its
  target. No existing bound or #9 test changed.
- 130 tests pass; the new playback test passed **100/100 consecutive runs**
  with the rest of the lib suite in parallel.
- Real Opus check repeated cleanly: `seek(60_000)` after 10 s of playback
  reported **60 490 ms** at +500 ms (was 70 480), played/wall **1.0024**; the
  AAC `play` example sought from 6.6 s to 60.0 s and kept time.
- Docs: `docs/ERRORS.md` E-013, the #9/#11 amendments and the #14 record in
  `consult/DECISIONS-GIVEN.md`, the position formula and debt 16 in
  `consult/ARCHITECTURE.md`, and `consult/STATE.md`/`README.md`.
- Next: repeat the #4 end-to-end check on the real Opus stream and the AAC
  `play` example, then report and close #4/#12 after review. B1.2 still waits
  for a DECISION.

## 2026-12-09 — Session 19: #4/#12 review checks, clean-checkout rule (#13 closed)

- **Check 1 (real WebM, #4).** `WNcsUNKlAKw` re-downloaded with `yt-dlp` (itag
  251, 5 791 076 bytes, 313.90 s), served over loopback HTTP range and taken
  through `DecodedStream::open` with the production `ChainRefresher`, then the
  engine. Open 0.161 s, first 30 s at 232.8x, 30 s of playback delivered
  30.040 s against 30.055 s wall (**played/wall 0.9995**, 15 ms missing), and
  `DecodedStream::seek(60_000)` returned `Moved`. The engine's reported
  position after `seek(60_000)` from 30 s was **90 190 ms**: target plus
  pre-seek position. Reproduced from 0/3/10 s (60 480 / 63 490 / 70 480 ms).
  Cause: `Engine::position_frames()` adds `base_frames` to the cumulative
  `AudioOutput::frames_played()`, which a seek never rebases. Filed as **#14**;
  #4 and #12 were **not** closed because criterion 7's exact position fails.
- **Check 2 (mutation, #12).** Ten more debug passes of the `WNcsUNKlAKw`
  mutation run, seed 20261208: 55 packets over 50 ms, 55 distinct indices,
  **zero repeats**; 0 panics, outcome counts unchanged. A first batch of ten
  was discarded as host-contaminated (passes 3-5x slower); the five indices
  slow in both batches decode in 0.8-2.8 ms median on a fresh decoder.
- **Process rule.** `consult/IMPLEMENTER.md` now requires a fresh-clone run of
  `cargo check --all-targets`, `cargo test` and `cargo clippy --all-targets --
  -D warnings` at the pushed SHA before any `## IMPLEMENTATION REPORT`, citing
  that SHA. Verified here at `ed2045c`: 126 tests, check and clippy clean.
- #13 closed as completed. B1.2 and later remain blocked on the next DECISION.

## 2026-12-08 — Session 17: Opus decoder swapped to `rusty-opus` (#12) and Roadmap v1 recorded (#13)

- `34222ea` swaps the vendored `opus-decoder` 0.1.1 for `rusty-opus` **1.2.1**
  (exact pin, BSD-3-Clause, no dependencies, no build script), deletes
  `vendor/opus-decoder` and its `[patch.crates-io]` entry, and raises the seek
  pre-roll to a named **320 ms** constant.
- The #4 speed criterion now passes: through the production wrapper the three
  real streams sustain **262.9× / 208.3× / 175.1×**; the 100 s fixture does
  **893.0×** release / **53.4×** debug. Whole-file -83.6 to -123.8 dBFS, worst
  second -66.6 to -104.5, frame-count error 4.3–10.4 ms, seeks at 60 s/120 s
  -107.5 to -149.8 dBFS on the first 80 ms.
- Hardening: 100,000 mutated packets per stream, seed 20261208, debug and
  release — 0 panics, 0 packets over 5,760 samples, clean passes max 12.6 ms
  per packet. One cold debug pass had 17 wall-time outliers (max 133.6 ms) that
  did not reproduce; disclosed in the #12 report. A 2,000-packet deterministic
  mutation test is committed (`core/tests/opus_mutation.rs`).
- Docs: BSD-3-Clause text + notice, `API_DECISIONS.md` risk note (113 `unsafe`
  blocks / 74 `unsafe fn` in 42,412 lines, single maintainer, AAC-first,
  removal triggers), `ERRORS.md` E-011 retired, ARCHITECTURE §9/§10 and STATE
  refreshed.
- #13 is the documentation commit after it: `BUILD-PLAN` B1–B7 with exit
  criteria, M2 UI items moved to M7, the verbatim lyrics rule, ARCHITECTURE §7
  lyrics row, PROJECT §5/§9 and STATE "UI implementation starts after B7".
- Next is **blocked**: B1.2 and B2 wait for the owner's next DECISION.

### Session 18 — manifest fix after the #12 commit

- The #12 commit merged two lines in `core/Cargo.toml`
  (`rusty-opus.workspace = trueserde.workspace = true`), so that commit's
  workspace did not parse and nothing could be built from it alone. `61619e7`
  splits the lines again; no dependency changed, and the tree after it is the
  one that was tested (126 tests, clippy clean). Correction comments are on
  #12 and #4; the numbers in both reports are unaffected.
- The owner's roadmap workbook sits in `docs/ROADMAP/`
  (`Infi-G_Windows_Roadmap.xlsx`, currently untracked; ask the owner before
  committing it). Its read-only sheet agrees with `docs/BUILD-PLAN.md`: D-items
  done, B1.1 in progress, B1.2 next.
- Docs audit 2026-12-08: `STATE.md`, `ARCHITECTURE.md`, `PROJECT.md`,
  `BUILD-PLAN.md`, `consult/README.md`, the root `README.md` and this handoff
  were refreshed against the code and the live issue list (four-group search
  live, Opus passing #4, #4/#12/#13 open awaiting REVIEW). No code changed.

## 2026-12-07 — Session 16: Opus speed measured, M1.5 closed (#4, #8, #10, #11)

Four commits, one per review item: `9dfa907` (§10 records the measured Opus
speed), `2dfd9a4` (the flaky test's root cause), `db44d23` (debt: seek past the
downloaded edge), `e05891a` (M2 search trail and ARCHITECTURE status).

**The headline: Opus is not usable at 10x.** Decode-only, release, three real
136 kbit/s streams: 1.84-1.97x in 30 s bursts, 0.53x on a sustained whole 213 s
file, 0.64-1.00x end-to-end in the engine (0-9.9 s of a 28 s playback delivered
no audio). Overflow checks cost nothing. Consultation **#12** asks whether to
hold Opus; the recommendation is to hold and ship the #2 candidate list AAC-only.

**The flake was the audio device, not the loader.** Instrumented runs put the
loader at 18-48 ms and `AudioOutput::open` at 0.75 s idle / 8-10 s under the
parallel suite, which is what overflowed the test's 10 s budget. A `#[cfg(test)]`
lock serialises device opens: 197/200 before, 200/200 after, and the lib suite
halved its runtime to 12 s.

Closed #8, #10 and #11 as completed; #4 stays open on #12's ruling.

## 2026-12-07 — Session 15: Opus on real streams fixed (#10)

- `1e64015` vendors `opus-decoder` 0.1.1 with one 3-line change in
  `src/celt/vq.rs` (mask in `u32`, stored as `u8`), `[patch.crates-io]`, the
  `=0.1.1` pin and release `overflow-checks` for the crate. `PATCHES.md` and
  `docs/upstream/opus-decoder-vq-mask.md` explain it; nothing filed upstream.
- Panic guard in `core/src/playback/opus.rs`: `catch_unwind` returns
  `opus decoder fault: <detail>`; unit test plus an engine test that corrupts
  Opus frames and asserts `Failed`.
- New 6 s transient fixture: unpatched crate panics, patched matches at
  -94.6 dBFS. Three real streams inside 20 ms / -60 / -50 dBFS. Dense noise
  bursts are not a usable reference (ffmpeg-native vs libopus differ by
  -40.4 dBFS), documented instead of tuning the bound.
- Release decode of real music: 0.90-1.10x realtime, recorded as risk (debt
  3a), not tuned.
- #4 criterion 7 and #8 re-run reports posted; #9 closed as completed.

## 2026-12-06 — Session 14: local FTS wired into the search chain (M2)

- New `core/src/streaming/search_service.rs`: `SearchService` wraps a
  `SearchBackend` (normally `MusicSearch`) and a `Database`.
  - `all()` / `songs()` try the network; when it fails and the local FTS index
    has matches, they answer from the library and set `local: true` on
    `SearchResults` / `SearchPage` so the UI can label the screen offline.
  - An empty library keeps the **network** error: the fallback never turns a
    real failure into a silent empty screen. A failed local query is best
    effort and also keeps the network error.
  - `local()` is the 0–2 ms first paint the spec asks for; it never touches the
    network.
  - Suggestions and full results are cached per normalised, lowercased query
    (64 entries, 5 min results / 10 min suggestions). `cached_suggestions()` /
    `cached_results()` return the **prefix** that answered, so the UI can mark
    a shortened answer stale; when the network fails, the longest cached prefix
    answers suggestions instead of a spinner. A prefix never matches an
    unrelated query.
- `SearchResults` and `SearchPage` gained `#[serde(default)] local: bool`.
  `normalise_query` is now `pub(crate)` so the cache shares its key rules.
- `core/examples/search.rs` uses `SearchService::from_session` and prints the
  local first paint plus the `local` flag, so the wiring is exercised live.
- Live: `cargo run --example search -- arijit singh` → `local paint: 0`,
  6 suggestions, `hits: 20 (continuation: true)`, groups `20/20/10/20`,
  `local: false`.
- Gate: **115** tests (110 lib incl. 8 new search-service tests, 1 loader
  cancel, 3 Opus conformance, 1 throughput), clippy `-D warnings` clean.
- One flake seen: `a_refused_stream_is_refreshed_and_loads` failed once under
  the full parallel suite (`Loaded must arrive after a refresh: [State(Loading)]`)
  and passed alone and on the next full run; it opens a real audio device, so
  parallel device contention is the likely cause.
- **Not verified live:** the offline fallback itself (it needs a real network
  failure); covered by unit tests with a switched-off backend.

## 2026-12-06 — Session 13: progressive spooling (M1.5 complete)

- The loader now hands the stream over once `FIRST_AUDIO_BYTES` (128 KiB) is
  on disk and keeps downloading; the decoder reads a `GrowingFile` that blocks
  at the written edge instead of reading it as end of stream.
- Shape (owner-approved directly, no consultation round-trip):
  - The MP4 probe runs against a source that reports `is_seekable() == false`,
    so symphonia stops at the first `moof`/`mdat` (a YouTube DASH m4a has
    `ftyp`+`moov` 699 B at the front, then fragmented pairs). The flag flips
    after the probe, when reads can seek into what has arrived.
  - `Progress` (Mutex + Condvar + the loader's `Cancel` and a `Player`-set
    `wake` flag) is the only shared state. `next_packet` returns
    `Decoded::Wait` when a read hits the edge; `seek` returns
    `Seeked::Deferred` when the target is past the edge and a command woke it.
    Neither is an error, so `Stop`/`Seek` do not kill the track.
  - `SpoolDownload` (`start`/`step`/`finish`) replaced the inline loop; one
    ranged response contributes at most `STEP_BYTES` (256 KiB), because the
    CDN otherwise ignores the range end and streams the whole track in one
    response, defeating the handover.
  - `Spool` is now `Arc<Spool>` shared by loader and stream; the temp file is
    deleted by whichever drops last (Windows cannot delete an open file).
- Live: `cargo run --example play -- dQw4w9WgXcQ 12 90000` →
  `loaded after 1.33 s` (262 144 bytes spooled of 3.45 MB), `playing`, then
  `seek -> 90.0 s` and position advances to 100.8 s. Full spool on this link
  still takes ~3.2 s, so the gain is real.
- Tests added: `a_partial_spool_decodes_before_the_download_finishes`,
  `a_read_at_the_written_edge_waits_and_resumes`,
  `a_seek_past_the_downloaded_edge_is_deferred_not_fatal`. `test_support::http`
  now repeats its last scripted step, so one `Send` serves a multi-request
  ranged download.
- Gate: 107 tests (102 lib, 1 loader cancel, 3 Opus conformance, 1 throughput),
  clippy `-D warnings` clean. Debt 1 repaid in `STATE.md`/`ARCHITECTURE.md`.
- **Not verified:** a cancelled seek that is re-issued mid-download, and the
  partial-probe fallback for containers whose index is at the end (the full
  spool path still covers those). #4/#9/#10 still await rulings.

## 2026-12-06 — Session 12: orphan spool sweep (M1.5, debt 3 repaid)

- `decoder::sweep_orphan_spools` deletes `infi-g-stream-*.m4a` files in the
  temp dir that are older than 24 h (the M1.5 threshold). It runs once at the
  top of `Engine::run`, before the command loop, so it never delays
  `Player::start` and never sees the spool of a live instance.
- The sweep skips everything that is not both prefixed and suffixed correctly,
  skips directories, and treats a failed delete as expected (Windows cannot
  remove a file another process still holds open).
- Split into `sweep_spools_in(dir, min_age)` so the tests use a throwaway
  directory and an explicit age instead of the real temp dir: one test proves
  only spool-shaped files go, one proves a fresh spool survives the production
  threshold.
- Gate: 104 tests (99 lib, 1 loader cancel, 3 Opus conformance, 1 throughput),
  clippy and check clean; live `play` still reaches `playing` and advances.
- Debt 3 marked repaid in `STATE.md` and `ARCHITECTURE.md` §11; BUILD-PLAN
  M1.5 item ticked. Progressive spooling is now the only M1.5 code item left.

## 2026-12-06 — Session 11: #11 fixed — the play intent survives the load

The owner approved option 1 directly (a chat call for a one-command bug, not a
new architectural decision), so this landed without a second consultation.

- `Engine` gained `play_when_ready`. `Play` arriving while the state is
  `Loading` sets it instead of returning early; `Pause`, `Stop`, `Load` and
  `fail` clear it; `start_stream` starts the output active and emits `Playing`
  when it is set. No public API change, no new thread, no dependency.
- New test `play_before_the_load_finishes_starts_playback` does exactly what the
  example does — `load(); play()` — and asserts a `Playing` state and an
  advancing position. It fails on `1223caa` and passes here.
- Live proof: `cargo run --example play -- dQw4w9WgXcQ 10 90000` now prints
  `state: playing`, advances 90.0 → 95.0 s after the seek, and ends
  `final: playing at 95.0 s`. Before the fix the same run ended `paused`.
- Gate: 102 tests (97 lib, 1 loader cancel, 3 Opus conformance, 1 throughput),
  clippy clean.

## 2026-12-06 — Session 10: deepseek-opencode takeover — #8 verified live, play-during-load escalated

Takeover at the usage-limit handover (`ACTIVE AGENT` already named this agent).

- Gate on Windows MSVC (rustc/cargo 1.99.1), HEAD `06b72e4`, tree clean:
  `cargo check --all-targets` clean; `cargo test` **101** (96 lib, 1 loader
  cancel, 3 Opus conformance, 1 Opus throughput); clippy clean;
  `INFI_REQUIRE_FFMPEG=1 ... opus_conformance` 3 passed with ffmpeg 9.0.2.
- Live `play` through the loader: `loaded: 213.1 s at 48000 Hz, 2 ch`,
  `seek -> 90.0 s` reported exactly. But the state sequence was
  `loading → paused`: `play()` issued before the load finished is dropped by
  `set_paused` (no stream yet), and `start_stream` then sets `Paused`. Before
  `1223caa` the load was synchronous, so this is a regression from the async
  loader and no test covered the ordering.
- Posted the `## IMPLEMENTATION REPORT` on #8: every M1.5 criterion evidenced,
  live load and seek evidenced, and the playback-start defect stated plainly.
  Filed **#11** (`consultation-needed`) with four options; recommended
  remembering the play intent across `Loading`. Engine behaviour unchanged
  pending a ruling.
- E-012 added: a CRLF checkout reports every file modified while every blob is
  identical after CR removal; fixed locally with `core.autocrlf true` and
  documented in ONBOARDING §5.
- This commit is docs-only and goes straight to `main` on the owner's
  instruction; the reason is in the subject and the `Agent:` trailer is set.

## 2026-12-06 — Session 9: the loader thread (M1.5, DECISION #8)

`1223caa`. Stream acquisition left the engine thread. New `playback/loader.rs`:
one loader per `Load`, owning spool, refresh, probe and decoder construction,
answering with a single generation-tagged `LoadOutcome`; the engine drops any
outcome that is not current, and that drop deletes the spool file. The
refresher is wrapped (`CancellableRefresher`) so its blocking call can be
abandoned in 50 ms slices, the spool reads the same flag between range requests,
and `DecodedStream: Send` is asserted at compile time instead of `unsafe impl
Send`.

Tests 98 → **101**: `stop_is_answered_within_250_ms_during_a_refresh_wait`,
`a_stale_load_never_becomes_the_loaded_track`, and
`core/tests/loader_cancel.rs` (its own process, because the spool filename
contains the pid, so a shared process would count other tests' files).

Debt 2 and 3c repaid in `STATE.md` and `ARCHITECTURE.md` §11; §2's `loader` row
now names `playback::loader::spawn`.

**Not yet done:** the live `play` example has not been re-run through the loader;
the #8 report is not posted; progressive spooling and the orphan-spool sweep are
still open in M1.5.

## 2026-12-06 — Session 8: the consultant's rulings applied

Four commits, one per item, in the order the owner gave.

- `4560ede` — #4 review items. The `INFI_REQUIRE_FFMPEG` gate works both ways
  (verified with `ffmpeg` filtered out of `PATH`), the 42 µs lag is recorded in
  `API_DECISIONS`, and the real-stream probe **failed**: a real itag 251 Opus
  stream resolves, spools and reports the exact duration, then panics inside
  `opus-decoder` at 0.153 s (`E-011`). Escalated as **#10**; criterion 7 stays
  open and the probe example was deleted, uncommitted.
- `c6563d1` — #9. Four seek targets, all 96 frames (2.00 ms) early with the
  first 80 ms within -72.2 to -73.2 dBFS; a new engine test proves the reported
  position is the target exactly; criterion 5 amended in `DECISIONS-GIVEN`.
- `5da0104` — #8 documentation items: M1.5 list, STATE 3c, §11 row 12, a planned
  `loader` row in §2, and the Stop-after-deadline comment. No loader code.
- `bfe345f` — #2's two corrections, plus the same sentence fixed in the GitHub
  report itself.

Closed #1, #2, #3, #5, #6 and #7 as completed. Test count 97 → **98**.

## 2026-12-06 — Session 7: Task 0, the two-implementer handoff

One docs commit, no code. It exists because a second implementer
(`deepseek-opencode`) takes over whenever `deepseek-main` hits a usage limit,
and the repository is the only shared memory.

- `consult/IMPLEMENTER.md` — the role prompt (role, channel, session start,
  implementing a decision, reporting, escalating) plus the shift rules: agent
  names, `Agent:` trailer, `wip/<agent>-issue-<N>` branches, the dirty-tree
  recovery rule, and "never trust another agent's chat".
- `docs/ONBOARDING.md` — cold start: directory map, exact toolchain (rustc and
  cargo 1.99.1, MSVC target, ffmpeg 9.0.2 CLI; libclang and the Android SDK
  deliberately absent), every command including the live examples, nine
  E-numbered traps, what never to touch, and where each kind of information
  lives.
- `consult/spec/README.md` — the owner's original notes are read-only and will
  be added by the owner; commit them verbatim.
- `AGENTS.md` cut to the 13-line entry point; `consult/README.md` links the new
  files and now lists #8 and #9 as the open consultations.
- `docs/HANDOFF.md` gained `ACTIVE AGENT` and the `Current task` table, which
  every commit must update.
- Design references are now indexed with their platform (both files are
  Dribbble mockups; the page URL was never recorded, and the rule is not to
  guess one). `API_DECISIONS.md` no longer calls `refs/` untracked.

## 2026-12-05 — Session 6: issue-queue follow-ups (#6, #2) and #7

Session start now means: read the `consult/` docs, then read every open
`consultation-needed` issue and its comments oldest to newest, and work only
where the latest consultant comment is a DECISION or REVIEW: CHANGES REQUESTED.

### #6 / #2 — follow-up evidence

- Adapter-level reference test: a still-valid **dead** cache row plus a source
  that returns a new URL ⇒ `ChainRefresher` returns the new URL, calls the
  chain exactly once, and the cache row is replaced. Its negative control
  calls `resolve` on the same row and gets the dead URL back with zero source
  calls — the reason the adapter must call `refresh`.
- Deadline is pinned: `REFRESH_TIMEOUT == 20 s`, and `core/examples/play.rs` is
  read at compile time (`include_str!`) to prove it builds the production
  adapter and never calls `with_timeout`.
- Engine evidence: `the_engine_still_answers_stop_after_a_refresh_timeout` — a
  403 forces a refresh that burns its deadline and fails, then `Stop` is
  answered and the state returns to `Idle`.
- #2's message-text rule is now anchored to the crate: a test calls
  `innertube_rs::endpoints::player::select_format` on an Opus-only
  `streamingData` and classifies the error the crate really raises, so a
  vendored-crate bump that rewords it fails loudly. The crate's other
  `NotFound` (no `streamingData`) is asserted to stay a removal.
- Stale status lines corrected in `consult/ARCHITECTURE.md` §7, `PROJECT.md`
  §7/§9 and `BUILD-PLAN.md`: #5 and #6 are answered, the 403 refresh is
  implemented, and `STATE.md` no longer calls the MPL/MP4 questions open.

### #7 — terminal classification (DECISION implemented)

- The terminal block now classifies from **all** recorded failures, each kept
  with its client, instead of the last failure. Every client lacking AAC stays
  the Permanent "no AAC format" error; every other exhausted chain is
  **Transient** with the stable `all N sources failed for <track id>` prefix,
  then one line per client and its reason.
- Permanent errors still return from the loop immediately, so a removal or
  geo-block never reaches the terminal block. No retry inside `resolve` or
  `ChainRefresher`.
- Tests: all-transient (three clients, each called once, cache empty), the two
  mixed orders (timeout + no-AAC both ways), and an exhausted chain reaching the
  engine through `ChainRefresher` with `Failed` carrying the same Transient
  error. `all_transient_failures_become_a_permanent_error` was replaced.
- Docs: `ARCHITECTURE.md` §3/§4.1, the `resolve.rs` module diagram, and
  `DECISIONS-GIVEN.md` §7 with the owner's 2026-12-05 sign-off for overriding
  the spec's "All sources failed is Permanent" rule.

### #4 — Opus in WebM (DECISION implemented)

- `opus-decoder = "=0.1.1"` (MIT OR Apache-2.0, pure Rust) decodes the packets
  symphonia's Matroska demuxer produces; symphonia still demuxes and still
  decodes AAC/FLAC/MP3. No FFmpeg, no libclang, no build change.
- `core/src/playback/opus.rs`: `OpusHead` pre-skip, 80 ms seek preroll, exact
  trim from packet timestamps relative to the stream's first block, and the
  end-of-stream padding dropped by the announced duration.
- Gate (`core/tests/opus_conformance.rs`, `core/tests/opus_throughput.rs`):
  100 s fixture 180 KB; count 4,800,024 vs 4,800,000; **-67.4 dBFS** full track;
  seek first 80 ms **-73.2 dBFS**; **14.3× realtime** (debug).
- Seek placement is 2 ms early, not sample-exact (Matroska timestamps are
  milliseconds). Escalated as issue #9.
- Fidelity comparison needs an alignment window: the pure-Rust decoder runs
  2 frames (42 µs) behind libopus, constant across the track. On a
  multi-harmonic fixture ffmpeg's own two Opus decoders differ by -40.7 dBFS, so
  the gate uses the single-tone fixture the decision specifies.
- Not verified: a real YouTube Opus stream, because the resolvers still ask for
  MP4/AAC only (#2).

### New debt

- **Debt 3c / issue #8:** an in-flight refresh blocks the engine thread for up
  to the 20 s deadline, so `Stop` is queued rather than answered during it.
  Escalated rather than fixed: fixing it changes the engine's threading model.

## 2026-12-04 — Session 5: the consultant's five DECISIONs

Five rulings arrived in chat (issues #1–#6). #4 is not started; everything
else is implemented, recorded in `consult/DECISIONS-GIVEN.md`, and pushed.

### #1 — licence (+5)

- `LICENSES/MPL-2.0.txt` (official text) and `LICENSES/NOTICE`, built from
  `Cargo.lock`: the 14 `symphonia*` crates, all resolved at **0.5.5**, each
  with its declared source URL.
- Allow-list amended: Unicode-3.0, Zlib, CDLA-Permissive-2.0 added; MPL-2.0 for
  unmodified dependencies only. Audit record (method, date, counts, MIT/Apache
  election) in `API_DECISIONS.md`; no `symphonia*` crate is vendored or patched.
- `consult/README.md` opens with the bare-name mapping and the same-commit rule;
  HANDOFF, README and AGENTS each link it once. `PLAYBOOK.md` untouched.

### #2 — format chain

- Proved by probe before coding: an unmatchable container answers
  `NotFound("No streaming format matching the specified filter was found")`,
  **not** `Format` — so a missing AAC used to become a permanent 404 and stop
  the chain before `ANDROID_VR` was asked.
- A format-mismatch `NotFound` is now transient with the `no AAC format`
  marker, so the chain advances; when every client lacks AAC the chain returns
  a permanent error naming the format and the track id. Geo-blocks, removals
  and every other status are unchanged.
- `missing_audio_format_is_permanent` was replaced (assertion had to change) and
  the change is stated in the commit; new tests keep 404 permanent.

### #3 — spool record

The engine logs `loaded in X ms, N bytes spooled` (target `playback`), a test
proves `Loading` precedes the download, and M1.5 exists in `BUILD-PLAN.md` with
its five exit criteria. Three debt rows carry "M1.5, before M4".

### #6 — refresher

- `playback::refresh::StreamRefresher` (sync, Send + Sync, URL only).
  `Player::start` takes it as a mandatory `Arc`; `Command::Load` carries the
  track id.
- The spool refreshes on 403/410 only, resumes at the next unwritten byte, and
  restarts at byte 0 when the fresh stream's total length differs. Cap: 2
  refreshes per load, then a transient "refused after 2 refreshes".
- `streaming::refresher::ChainRefresher` calls `ResolveChain::refresh`, never
  `resolve`, with a 20 s deadline turned into a transient timeout.
- Tests use a real local HTTP server (`test_support::http`, no dev-dependency)
  plus a generated WAV for the engine's `Loaded` test.

### Verified

- `cargo test` **81/81**, `cargo clippy --all-targets -- -D warnings` clean,
  `cargo check --all-targets` clean.
- Live: `loaded: 213.1 s at 48000 Hz, 2 ch`, `seek -> 90.0 s`, `final: playing
  at 98.5 s`. A real URL expiry cannot be forced, so that path is unverified.
- `core/src/playback` imports nothing from `crate::streaming`.

### Open

- **#4 (Opus) is not started.** It needs the `opus-decoder` wrapper, a
  generated fixture, and an RMS/sample-count conformance gate against the
  `ffmpeg` CLI — the next task, and the one that repays the #2 narrowing.
- New issue **#7**: `resolve` reports "all N sources failed" as Permanent even
  when every source failed transiently; filed, not changed (DECISION #6 note 14).
- Commits: `ce96aea` (#1/#5), `ddc4a43` (#3), `eb4495e` (#2), `923bd38` (#6).

---

## 2026-12-04 — Session 4: queue state machine + search (M2, network half)

### Built

- `core/src/playback/queue.rs` — pure queue state machine: `Queue`,
  `QueueItem`, `RepeatMode` (off/all/one), `Advance`, `Previous`. Encodes
  repeat-one replays on `Ended` but not on a manual skip, repeat-all wraps,
  shuffle keeps the current track and is reproducible from a seed, and
  "previous" within 3 s goes back while later it restarts
  (`PREVIOUS_WINDOW_MS`). No I/O, no player handle: the caller decides how to
  load the track it is handed.
- `core/src/streaming/search.rs` — `MusicSearch` on the shared InnerTube
  session: `suggestions` (music context), `songs` (first page), `more`
  (continuation). Results map onto `SearchHit` with the same `yt:<video_id>`
  id the library stores. Songs and music videos are merged (some tracks exist
  only under "videos") and deduped by video id. Durations come from
  `duration_ms`, falling back to parsing `h:mm:ss`.
- `MusicSearch::all` — songs, albums, artists and playlists fetched as four
  concurrent tasks and merged into `SearchResults`. Measured: an unfiltered
  music search returns songs only, so the four groups are four requests.
  Songs are primary (their failure fails the call); a secondary group degrades
  to empty. Live: 20 songs / 20 albums / 15 artists / 20 playlists.
- `core/src/db/search.rs` — `search_local`: FTS5 `MATCH` over `tracks_fts`
  joined back to `tracks`, ranked by `bm25`, returning the same `SearchHit`
  shape as the network search. Tokens are quoted before they reach FTS5, so a
  query containing `"`, `*`, `OR`, `NEAR` or `-` is data, not syntax; only the
  final token is a prefix match, which is what makes as-you-type search cheap.
- `core/examples/search.rs` — live probe: suggestions, first ten hits,
  missing-duration count, page 2.

### Verified

- `cargo test` **61/61**, `cargo clippy --all-targets -- -D warnings` clean,
  `cargo check --all-targets` clean.
- **Live:** `cargo run --example search -- arijit singh` → 6 suggestions,
  20 hits, 0 missing durations, continuation `true`, page 2 returns another
  20 hits. First hit: `Tu Hain Toh Main Hoon (From "Sky Force") — Tanishk
  Bagchi, Arijit Singh, ... [yt:oyr9_tu_F2U] 04:08`.
- Queue is covered by 12 unit tests, including the 3 s boundary (2 999 ms goes
  back, 3 000 ms restarts), full shuffle coverage with no repeats, and
  shuffle-off restoring list order.

### Bugs found and fixed

- `with_seed(seed | 1)` mapped seeds 42 and 43 onto the same state, so the
  "different seeds give different orders" test could never pass. Now
  `seed.max(1)` — only the unusable all-zero state is remapped.
- `innertube-rs`'s `MusicAlbumRef` exposes `title`, not `name`.
- The duration parser rejected `1:02:03` because the component guard ran after
  the counter advanced; caught by its own test, fixed before commit.
- `tokio::join!` over four search parsers overflowed the 1 MB stack
  (`ERRORS.md` E-010). Each group now runs in its own task.
- Assumed one unfiltered request would return all four groups; live it returns
  songs only. The four filters are now four requests.

### Decisions

- The 80 ms debounce stays in the UI layer: this module answers, the UI decides
  when to ask, so the throttle cannot drift between desktop and Android.
- A query shorter than two characters is answered locally with no results
  rather than spent on a request.
- Search failures classify as transient (retry / fall back to local FTS), auth
  for a bot wall, permanent for a refused entity.

### Next

1. Wire the local FTS query into the search chain (it exists and is tested;
   nothing calls it on a network failure yet), then the album / artist /
   playlist *pages* behind the browse ids `all()` now returns.
2. M3 home feed (`browse("FEmusic_home")`).

Still waiting on the Senior Consultant: issues #1–#6. Repo is now public.

---

## 2026-12-03 — Session 3: Windows playback engine (M1, part 2)

### Built

- `core/src/playback/decoder.rs` — `DecodedStream`: spools a resolved URL to a
  temp file with sequential ranged requests (reopening whenever the CDN ends a
  body, until the `Content-Range` total is reached), then demuxes/decodes it
  with symphonia. Temp file deletes itself on drop. Public
  `sample_rate` / `channels` / `duration_ms` / `spooled_bytes`.
- `core/src/playback/convert.rs` — `ChannelFormat` + `to_stereo` (mono, stereo,
  surround → front pair) and `RateConverter` (rubato FFT resampler, bypassed
  when the rates match).
- `core/src/playback/output.rs` — `AudioOutput`: cpal/WASAPI shared-mode
  stream, 2 s sample queue, `set_active` for pause without stopping the
  stream, atomic frames-played counter, volume. F32-only, documented.
- `core/src/playback/engine.rs` — `Player` handle + engine thread: `Command`
  (load/play/pause/seek/stop/volume) in, `PlayerEvent`
  (loaded/state/progress/ended/failed) out, `PlaybackState` and a
  lock-free `Shared` block (state, position, duration, rate). 20 ms pump,
  250 ms progress ticks, 2 s buffer, exact seeks (buffer cleared while the
  output is silenced, then the decoder seeks).
- `core/src/streaming/innertube.rs` — both clients now request **MP4/AAC**
  (`container = "mp4"`, `format = "mp4"`): Opus resolves fine but the current
  decoder cannot play it.
- `core/examples/play.rs` — live smoke test: resolve → play → optional seek.

### Verified

- `cargo check --all-targets`, `cargo test` **42/42**, `cargo clippy
  --all-targets -- -D warnings` clean.
- **Live:** `cargo run --example play -- dQw4w9WgXcQ 14` → `loaded: 213.1 s at
  48000 Hz, 2 ch`, position advancing in realtime 1.0 → 10.0 s.
- **Live seek:** `... -- dQw4w9WgXcQ 12 90000` → `seek -> 90.0 s`, position
  resumes at 90.0 s and keeps time. Local decode is 81× realtime, seek 0 ms
  (latency; the reported position after a mid-track seek is corrected in #14).
- Output clock measured at 1.00–1.01× realtime; resampler test converts 400 ms
  of 44.1 kHz to ~19 200 frames.
- Three real bugs found and fixed in the process: `ERRORS.md` E-007 (FFmpeg
  needs libclang → symphonia), E-008 (cpal does not let Windows resample),
  E-009 (CDN truncates bodies, demuxer seeks cost a round trip → spool).

### Decisions

- Decode with **symphonia** now; the LGPL FFmpeg shared build sits in
  gitignored `vendor/ffmpeg` for the Opus/WebM backend and M6 transcoding
  (`API_DECISIONS.md` session 3 table). **symphonia is MPL-2.0 — flagged for
  the user to confirm**, since the spec's allow-list does not name MPL.
- Audio output is **cpal 0.15** (WASAPI shared mode), not hand-written COM.
- Tracks are **spooled then decoded from disk**, not streamed randomly: the
  demuxer needs the index and network seeks are ~200 ms each.

### Next

1. Queue state machine (shuffle, prev 3 s rule, `Ended` → scrobble) on top of
   `PlayerEvent::Ended`.
2. Progressive spooling (play while downloading) so the first note does not
   wait for the whole file.
3. yt-dlp fallback source, then M2 search.

---

## 2026-12-03 — Session 2: stream resolve chain + URL cache (M1, part 1)

### Built

- `core/src/streaming/cache.rs` — `stream_cache` backed by the existing dual
  pools: `get` (expired = miss, unknown `client_used` = miss), `put` (always
  `now + 4 h`, within the 6 h spec ceiling), `invalidate`, `prune_expired`.
  Clock is passed in, so expiry is testable without sleeping.
- `core/src/streaming/resolve.rs` — `Client` (`web_remix` / `android_vr` /
  `ytdlp`, `Client::CHAIN` order), `StreamSource` trait (object safe, boxed
  futures, no `async-trait`), `ResolveChain::resolve_at` implementing the
  pipeline: cache → WEB_REMIX → ANDROID_VR → yt-dlp; transient moves on,
  permanent stops; all-transient becomes permanent "all N sources failed".
  `refresh` = the 403-mid-playback path (invalidate, then re-resolve).
  Helpers `geo_blocked` (403) and `unavailable` (empty `streamingData`).
- `core/src/test_support.rs` — shared temp database helper for tests.
- 8 new tests: cache round-trip/TTL edge, invalidate + prune, fallback order,
  permanent short-circuit, cache hit skipping sources, expired row re-resolve,
  refresh after 403, all-sources-failed, client name round-trip.

### Verified

- `cargo check`, `cargo test` **29/29**, `cargo clippy --all-targets -- -D warnings`.
- **Live, end to end:** the session bootstraps, `web_remix` resolves
  `dQw4w9WgXcQ` to a `rr3---...googlevideo.com` URL with a 14 400 s TTL, the
  row appears in `stream_cache`, and a range request on that URL answers
  `206 Partial Content`. Two real bugs were found and fixed doing this:
  `ERRORS.md` E-005 (HTTP/2 resets → vendored `.http1_only()`) and E-006
  (`client_name` without a matching version → per-request client override).
- Run with `cargo run --example resolve -- <video_id>`; `--example probe` prints
  the raw session error chain.

### Decisions

- Network clients are **not** wired yet: `ResolveChain` takes injected
  `StreamSource`s. This keeps M1's chain logic testable offline and defers the
  `reqwest`/`innertube-rs` dependency until the concrete clients land.
- yt-dlp stays a fallback *source* behind the same trait (sidecar process), not
  a separate path in playback.

### Next

1. `innertube-rs` WEB_REMIX + ANDROID_VR clients behind `StreamSource`, with
   `.http1_only()`/`native-tls` mitigation from the spec.
2. yt-dlp sidecar source (`player_client=android_vr`), 2–3 concurrency cap.
3. Windows playback engine, then position/duration events to the UI.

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
