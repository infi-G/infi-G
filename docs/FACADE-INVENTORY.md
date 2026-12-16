# Core facade inventory (B7 preparation, 2026-12-14) — FROZEN 2026-12-15

Status: **FROZEN pending senior REVIEW (DECISION #32 steps landed
2026-12-16; this document is the authority for the remaining public
surface).** The earlier implementer-declared freeze (`ab92cb1`) is
superseded by DECISION #32: `Core` is the only entry point, frozen
data types ride its serde forms over the JSON C-ABI, and every other
item is `pub(crate)`. The status becomes FROZEN only after the
senior's REVIEW of #32; that REVIEW remains the acceptance gate
before any UI binding (U1/M7) wires the real backend. Below: the
original audit findings (historical), then the DECISION #32
resolution and the remaining public surface.

Rule being audited (`docs/BUILD-PLAN.md` §B7): the facade exposes
plain data types (no lifetimes, no generics, serde-able) and commands,
plus the error envelope; FFI concerns stay outside the core.

## Method

`core/src/lib.rs` re-exports were enumerated, then the tree was searched
for `pub` generic structs and `pub` lifetime signatures.

## Findings

| Area | Plain-data types | Serde | Lifetimes/generics in public surface | Freeze verdict |
| --- | --- | --- | --- | --- |
| `error` | `AppError`, `ErrorSource`, `AuthAction` (+ `with_retry`) | yes | none | **ready** — this is the error envelope |
| `quality` | `QualityConfig`, `QualityTier`, `ImageQuality`, `AnimationLevel` | yes | none | ready |
| `logging` | `LogLevel`, `LogWriter` (handle) | level yes | none | ready (handle stays core-side) |
| `db` | `Database` handle, cache rows | rows yes | none | handle stays core-side; rows ready |
| `playback` | `QueueItem`, `QueueSnapshot`, `Advance`, `Previous`, `RepeatMode`, `PlaybackState`, `PlayerEvent` | yes (events via serde on payloads) | none in data types | ready; `Player`/`Queue` are command objects, not data |
| `streaming` | `SearchHit`/`AlbumHit`/`ArtistHit`/`PlaylistHit`, `ShelfFeed`/`Shelf`/`ShelfItem`, `CachedStream`, `StreamUrl`, health report types | yes | ~~`GroupPage<T>` generic~~ **resolved**: concrete `AlbumPage`/`ArtistPage`/`PlaylistPage` structs (same JSON shape) | **frozen** |
| `lyrics` | `Lyrics` tree, `LyricsCacheEntry`, `ScoreBreakdown`, `LyricsQuery`/`LyricsCandidate` | yes | lifetime only in helper fns — **resolved**: `select_anchor`/`contributors` (metadata) and `pick_track` (health) demoted to `pub(crate)` at the freeze | **frozen** |
| `metadata` | `MetadataRecord` + provenance, `ProviderRecord`, `ArtworkEntry` | yes | none in types | ready |
| `library` | `LibraryTrack`, `Playlist`, `PlaylistEntry`, `RecentPlay`, `ScrobbleEvent`, `AccountRecord`, `QueueSnapshot` reuse | yes (serde derive added to `AccountRecord` at the freeze) | none | **frozen** |
| `downloads` | `DownloadJob`, `DownloadStatus`, `DownloadFormat` | yes | none | ready |
| `settings` | `Settings`, `AudioQuality`, `CrashReport` | yes | none | ready |
| `scrobble` | `ScrobbleReport` (+ Last.fm client types) | yes (serde derive added at the freeze) | none in data types | **frozen** |

## Command-side objects (not plain data, by design)

These stay behind the facade as commands, never as data crossing it:
`Player`, `Queue`, `ResolveChain`, `SearchService`, `BrowseService`,
`LyricsService`, `MetadataService`, `LibraryService`,
`DownloadService`, `ListenBrainzClient`, and every `*Provider` trait
object (`StreamSource`, `LyricsProvider`, `MetadataProvider`,
`ImportSource`). Their inputs and outputs are the plain types above.
`BoxFuture<'a, T>` (`streaming::resolve`) is internal plumbing and
must not be re-exported as facade surface at the freeze.

## Freeze resolutions (2026-12-15)

1. `GroupPage<T>` → concrete `AlbumPage`/`ArtistPage`/`PlaylistPage`
   (identical serde shape); the generic no longer exists anywhere.
2. `Player` commands (`load/play/pause/seek/stop/set_volume`) freeze
   **verbatim** — no wrapper struct; UniFFI mapping is M7's problem.
3. Serde derives added to `AccountRecord` and `ScrobbleReport`.
4. `select_anchor`, `contributors`, `pick_track` demoted to
   `pub(crate)`; `BoxFuture` stays internal plumbing (not facade).

Later public-surface changes need a new DECISION.

## Headless harness

`core/examples/harness.rs` drives the whole backend with no UI
(resolve → play → queue persistence → library → lyrics → metadata →
downloads list → scrobble drain → settings print). It consumes only
the public surface, so it doubles as the freeze smoke test: if the
harness compiles and runs after the freeze, the facade is sufficient.

## DECISION #32 resolution (2026-12-16)

Implemented in two steps, each with its own report on #32:

1. **Composition root + harness** (`68dc3b2`): `Core::open` /
   `Core::open_async` build everything host-facing inside the core
   (DB, logger + tracing + panic hook, one owned tokio runtime,
   sources/refresher, player, search/browse, lyrics, metadata,
   downloads, settings, queue restore, `HealthSchedule`-driven
   health scheduler). Player commands are sync; I/O methods spawn
   onto the core runtime; events arrive on one bounded 4,096-slot
   stream with a `Dropped` counter event. The harness and all other
   examples use only `Core` (+ frozen plain types).
2. **C-ABI JSON adapter + demotion**: exactly five exports
   (`infi_g_open` / `infi_g_call` / `infi_g_poll` /
   `infi_g_free_string` / `infi_g_close`); `infi_g_version` removed.
   Commands mirror `Core` methods 1:1 and carry the same serde forms
   (fixtures round-tripped in `ffi` tests; a test-only
   `__test_panic` command proves panics are caught at the boundary).
   Every non-`Core`, non-frozen-type item is now `pub(crate)`.

Recorded exceptions for senior ruling:

- The `test-knob` feature (already existed for DECISION #16) also
  opens `playback`/`library` and three engine re-exports for the
  process-isolated integration tests (`loader_cancel`, Opus suites —
  separate test binaries by design) and the manual `youtube_login`
  example. Production builds never enable it; CI clippy runs both
  modes, CI tests run with it. Targets carry
  `required-features = ["test-knob"]`, so a plain `cargo test`
  skips them instead of failing to compile.
- `library::keyless` is unit-tested but not dispatched from
  `Core::imports_run` yet (module-level `dead_code` allow): wiring
  waits on the #30 follow-up (Spotify embed anonymous-token fetch
  revert). `library::google` (loopback OAuth) compiles only under
  `test-knob`, pending the credential-storage ruling (issue #33).
- Preset conditions: position stays in track time (engine rescales
  internally; `seek_is_exact_under_every_preset` +
  `position_scale_matches_riff_semantics` for all six presets);
  presets are gated off on the low (Performance-equivalent) tier in
  `Core::player_set_preset` unless forced; Riff licence (MIT)
  recorded in `docs/API_DECISIONS.md`, no code copied, no LICENSES
  entry needed.
- Search-fallback conditions: general-YouTube results are marked
  (`SearchPage.fallback` / `SearchResults.fallback`, serde-defaulted)
  and filtered to 60 s-15 min durations in `fallback_general`;
  they structurally never rank above YTM (stage order); iTunes
  hydration keeps its fuzzy gates and gained the shared
  version-marker guard (`lyrics::text::version_marker_mismatch`,
  also applied at lyrics G3 and metadata fuzzy matching).

## Remaining public surface (authority)

- `Core`, `CoreConfig`, `CoreEvent`, `EVENT_CAPACITY` (`facade`).
- Error envelope: `AppError`, `ErrorSource`, `AuthAction`, `with_retry`.
- Frozen plain-data types (root re-exports): lyrics model/query/
  outcome types; metadata record/query types; library tracks,
  playlists, accounts, import credentials/targets/reports;
  download job/request/source/format/status; `Settings`,
  `AudioQuality`, `CrashReport`; playback queue/preset/state/event
  types; quality tiers; streaming search/browse/health plain types.
- `APP_NAME`, `APP_DISPLAY_NAME`, `APP_VERSION`.
- C ABI exports (listed above) — the only symbols a host links.
- Test-only (`test-knob` feature, never shipped): `playback`
  module path, `library` module path, `Decoded`, `DecodedStream`,
  `StreamRefresher`, `force_opus_for_tests` root re-exports.
