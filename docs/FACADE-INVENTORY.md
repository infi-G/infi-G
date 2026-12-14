# Core facade inventory (B7 preparation, 2026-12-14)

Status: **preparation only — not the freeze.** The freeze itself is
B7.1 (one-way door at the first UI binding) and waits for B6's public
surface to settle; B6's downloads/settings/scrobble types landed the
same day as this inventory, so a freeze now would break immediately.
This document records what the audit found so the freeze is a review,
not a discovery exercise.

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
| `streaming` | `SearchHit`/`AlbumHit`/`ArtistHit`/`PlaylistHit`, `ShelfFeed`/`Shelf`/`ShelfItem`, `CachedStream`, `StreamUrl`, health report types | yes | **`GroupPage<T>` is the one generic public struct** (`streaming/search.rs`, re-exported at the crate root) | **fix at freeze**: concrete page types or exclude from the facade |
| `lyrics` | `Lyrics` tree, `LyricsCacheEntry`, `ScoreBreakdown`, `LyricsQuery`/`LyricsCandidate` | yes | lifetime only in helper fns (`select_anchor`/`contributors` are `pub` for cross-module use; `pick_track` in health) | ready; demote helpers to `pub(crate)` at freeze |
| `metadata` | `MetadataRecord` + provenance, `ProviderRecord`, `ArtworkEntry` | yes | none in types | ready |
| `library` | `LibraryTrack`, `Playlist`, `PlaylistEntry`, `RecentPlay`, `ScrobbleEvent`, `AccountRecord`, `QueueSnapshot` reuse | yes except `AccountRecord` (storage row, no derive) | none | ready; derive serde on `AccountRecord` at freeze if the UI needs it |
| `downloads` | `DownloadJob`, `DownloadStatus`, `DownloadFormat` | yes | none | ready |
| `settings` | `Settings`, `AudioQuality`, `CrashReport` | yes | none | ready |
| `scrobble` | `ScrobbleReport` | derives PartialEq only | none | ready; add serde at freeze if displayed |

## Command-side objects (not plain data, by design)

These stay behind the facade as commands, never as data crossing it:
`Player`, `Queue`, `ResolveChain`, `SearchService`, `BrowseService`,
`LyricsService`, `MetadataService`, `LibraryService`,
`DownloadService`, `ListenBrainzClient`, and every `*Provider` trait
object (`StreamSource`, `LyricsProvider`, `MetadataProvider`,
`ImportSource`). Their inputs and outputs are the plain types above.
`BoxFuture<'a, T>` (`streaming::resolve`) is internal plumbing and
must not be re-exported as facade surface at the freeze.

## Open freeze questions (for the B7 DECISION)

1. `GroupPage<T>`: concrete `SongPage`/`AlbumPage`/… types, or keep
   the generic inside the core and expose only concrete pages?
2. Should `Player` commands (`load/play/seek/stop/set_volume`) be the
   frozen command set verbatim, or wrapped in a facade struct first?
3. Serde on `AccountRecord`/`ScrobbleReport`: add derives, or keep
   them core-side storage shapes?
4. Helper visibility: demote `select_anchor`, `contributors`,
   `pick_track` to `pub(crate)` at the freeze commit.

## Headless harness

`core/examples/harness.rs` drives the whole backend with no UI
(resolve → play → queue persistence → library → lyrics → metadata →
downloads list → scrobble drain → settings print). It consumes only
the public surface, so it doubles as the freeze smoke test: if the
harness compiles and runs after the freeze, the facade is sufficient.
