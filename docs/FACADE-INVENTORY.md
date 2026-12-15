# Core facade inventory (B7 preparation, 2026-12-14) — FROZEN 2026-12-15

Status: **FROZEN (implementer declaration, senior REVIEW pending).**
The freeze lands in the `#32:` commit: the four findings below are
resolved in code (concrete page types, helper demotions, serde
derives). From this commit, public-surface changes need a new
DECISION. The senior's REVIEW of #32 is the acceptance gate before
any UI binding (U1/M7) starts. This document records what the audit
found and how each finding was resolved.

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
