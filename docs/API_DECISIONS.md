# infi-G — Dependency & License Decisions

Rule from the spec: check the license **before** adding a dependency.

Amended allow-list (owner's DECISION on issue #1, 2026-12-04):

- Usable and copyable: MIT, Apache-2.0, ISC, BSD-2-Clause, BSD-3-Clause,
  Unlicense, Unicode-3.0, Zlib, CDLA-Permissive-2.0.
- MPL-2.0: **unmodified dependencies only** — full text and notice in
  `LICENSES/`. Modifying or vendoring an MPL crate starts new MPL obligations
  and needs a fresh DECISION.
- LGPL: dynamic link only, with a notice.
- GPL / AGPL: study only, never copy code.

Every new registry crate added after 2026-12-04 has its declared licence
checked against this list **in the same commit** that adds it.

---

## Project

| Item | Decision |
| --- | --- |
| Project name | infi-G (spec codename: "Nanobeats") |
| Licence | MIT |
| Repo | `infi-G/infi-G` (public since 2026-12-04) |
| Core language | Rust (stable, MSVC toolchain on Windows) |
| UI | Compose Multiplatform (desktop + Android) |
| Bridge plan | UniFFI for calls, local event channel for playback events |

## Accepted (current)

| Crate / library | Licence | Why |
| --- | --- | --- |
| `tokio` | MIT | async runtime; the `process`, `io-util` and `time` features are enabled for the yt-dlp sidecar (DECISION #15). Feature-only change: no new crate, no version bump, `Cargo.lock` unchanged |
| `reqwest` 0.12 (blocking) | MIT/Apache-2.0 | ranged HTTP for spooling stream URLs; the blocking client runs on the engine thread |
| `sqlx` | MIT/Apache-2.0 | SQLite, embedded migrations |
| `moka` | MIT/Apache-2.0 | in-memory cache layer |
| `serde` / `serde_json` | MIT/Apache-2.0 | FFI/DB payloads |
| `chrono` | MIT/Apache-2.0 | log timestamps |
| `thiserror` | MIT/Apache-2.0 | error display |
| `tracing` | MIT | structured logging for libraries |
| `innertube-rs` 0.12.0 (**vendored**, `vendor/innertube-rs`) | MIT | spec pin; one local patch adds `.http1_only()` to its reqwest builder (E-005). License file kept in the vendor dir |
| `symphonia` 0.5.5 (lock) | **MPL-2.0**, approved unmodified | decode AAC/ALAC/FLAC/MP3/Vorbis/PCM from MP4, ADTS, Ogg, MKV, WAV. File-level copyleft: used unmodified, no code copied; notice + full text in `LICENSES/` |
| `rusty-opus` =1.2.1 | BSD-3-Clause | pure-Rust Opus decoder for the WebM fallback (DECISION #4, #12). Pinned exactly; wrapped in-house; no dependencies and no build script. Licence text in `LICENSES/BSD-3-Clause.txt`, upstream notices in `LICENSES/rusty-opus-NOTICE.txt`. Risk and removal triggers below |
| `cpal` 0.15.3 | Apache-2.0 | output stream; WASAPI on Windows without hand-written COM |
| `rubato` 0.15 | MIT | sample-rate conversion to the device mix rate (E-008) |

## Rejected / not used

| Item | Reason |
| --- | --- |
| `tracing-appender` | replaced by hand-rolled rotation: exact size/file-count/error-mirror rules from the spec |
| single SQLite pool | 23× worse P99; spec requires 1 writer + N readers |
| `sysinfo` | detection takes RAM/cores/GPU as plain parameters instead |

## Planned, not linked yet

| Crate | Licence | Why later |
| --- | --- | --- |
| `ffmpeg-next` | LGPL-2.1+ (dynamic link) | second decoder backend for Opus/WebM and the M6 transcode step. Blocked by bindgen/libclang, not by licensing (E-007). The LGPL shared build already sits in gitignored `vendor/ffmpeg` |

## Decided 2026-12-03 (session 3, playback engine)

| Question | Decision | Why |
| --- | --- | --- |
| Decode engine for M1 | **symphonia (pure Rust)** | `ffmpeg-sys-next` runs bindgen at build time and needs libclang, which is not installed; a ~700 MB LLVM download is not worth blocking the player. Pure Rust also means no DLLs to ship, so the build works on a clean machine |
| Audio output | **cpal 0.15 (WASAPI backend)** | MIT/Apache, plays through the Windows mixer in shared mode, and needs no unsafe COM code from us |
| Stream input | **spool the track to a temp file, then decode from disk** | the MP4 demuxer needs the whole index before it can name a track, and each demuxer seek cost an HTTP round trip; spooling turns opening into one sequential pass and makes every later seek local (E-009) |
| Container preference | **AAC/MP4 first, Opus/WebM second** (`FormatFilter.container`, then the Opus pass) | AAC is the safe, fast first pass; when no client has AAC the same clients are asked for Opus/WebM, decoded by `rusty-opus` (DECISION #12). The old MP4-only narrowing was repaid by the candidate list (#16, 2026-12-11). See the container note below |

## Decided 2026-12-03

| Question | Decision | Why |
| --- | --- | --- |
| Platform order | **Windows first**, Android after the desktop player works | no Android SDK on this machine; desktop is verifiable today |
| Windows audio engine | **FFmpeg (`ffmpeg-next`) for decode + WASAPI for output** | FFmpeg handles every codec and streams HTTP directly; WASAPI gives low-latency shared/exclusive output. LGPL: dynamic link only + notice in `LICENSES/` |
| UI name casing | **Infi-G** in window titles, tray tooltips and About; `infi-G` stays the project/crate/log-file name | user choice |
| `refs/` design images | **tracked** | inspiration only; index with platform in `docs/ONBOARDING.md` §8 |
| Streaming resolver crate | `innertube-rs` **0.12.0**, wrapped behind `StreamSource` | matches the spec's pin |

## Pending decisions

| Question | Options | Status |
| --- | --- | --- |
| Android audio engine | Media3/ExoPlayer (Apache-2.0) | open (blocked by SDK) |
| FFI | UniFFI vs JNA vs kotlinx.cinterop | planned: UniFFI |
| Scrobble transport | ListenBrainz first, Last.fm second | decided |

## Notes

## Container note (issue #2, repaid by #16 on 2026-12-11)

The chain is format-aware inside the existing client list: every client is
asked for AAC/MP4 first, and only when no client has AAC is the same list asked
for Opus/WebM. AAC from any client beats Opus from any client; one stream is
returned, not a list, so neither the cache schema nor `StreamSource` needed a
format field. Both codecs decode (`symphonia` for AAC, `rusty-opus` for Opus,
DECISION #12). No decode-time fallback between formats is implemented; that is
a recorded debt in `consult/ARCHITECTURE.md` §11 with its trigger.

## Optional external tool: yt-dlp (DECISION #15, 2026-12-11)

**Unlicense, invoked as a process, never linked.** The tool is a user-installed
sidecar: the app does not bundle it, download it or update it, and adds nothing
to `vendor/`. When it is not found, the source is skipped, the chain is exactly
`cache → WEB_REMIX → ANDROID_VR`, and the skipped source is not counted in
`all N sources failed`. Windows only, like the rest of the core.

Discovery, once per session, first match wins:

1. the executable path in the `INFI_G_YTDLP` environment variable;
2. `tools\yt-dlp.exe` next to the running executable;
3. `yt-dlp.exe` on `PATH`.

The tool is started **directly with separate arguments, never through a shell**.
Exact argument list, pinned by a test:

```text
--ignore-config  --no-playlist  --no-progress
-f  bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio
-j  --  https://www.youtube.com/watch?v=<id>
```

`--ignore-config` keeps user config files out, `--no-playlist` refuses lists,
`-f` prefers m4a (AAC) then WebM (Opus), `-j` asks for one JSON line with the
direct URL, `ext` and `duration`, and `--` ends option parsing so the video id
can never become a flag. No cookies and no extra network use: `--version` (also
with `--ignore-config`) is the only other call.

Limits: the video id must be exactly 11 characters from `A-Z a-z 0-9 _ -`
before the process starts. Each call has a **15 s deadline**; on expiry the
process tree is killed (`taskkill /F /T`, a system executable, not a shell) and
the direct child is killed too. stdout is capped at **1 MiB** and stderr at
64 KiB; a larger stdout is a Transient error. The child runs with
`CREATE_NO_WINDOW` and `kill_on_drop`.

Output is untrusted: the URL must be `https`, with no userinfo, on a host that
ends with `.googlevideo.com`; anything else is Transient. The `--version` string
is logged, and a warning is logged when the version date is more than 60 days
old (the app never updates the tool itself).

Failure table (fixed; scripts in tests replay it):

| Class | Matched text (lower-cased substrings) |
| --- | --- |
| Permanent | `video unavailable`, `this video is unavailable`, `private video`, `has been removed`, `removed by the uploader`, `not made this video available in your country`, `not available in your country`, `not available in your region`, `blocked it in your country` |
| Transient | `429`, `too many requests`, `rate limit`, `sign in`, `not a bot`, `confirm you`, `network`, `timed out`, `timeout`, `connection`, `temporary failure`, `http error 5`, `unable to download`, `unable to connect` |
| Transient (catch-all) | every unrecognised stderr and every parse failure |

Matching the tool's message text is fragile in the same way as the
`innertube-rs` message match: it is recorded as debt 18, with debt 19 for the
absent updater (both in `consult/ARCHITECTURE.md` §11).

## Search group pagination and local fallback (DECISION #21, B3.1, 2026-12-13)

`MusicSearch` now exposes first pages and continuation pages for albums,
artists and playlists through the same filter-specific `innertube-rs` search
calls songs use (`search_music` / `search_music_continuation` with the matching
`MusicSearchFilter`). `SearchService` mirrors songs for first pages: the
network answer wins; on failure it derives albums/artists from the local FTS
index and `tracks` columns, marks the page `local`, and preserves the network
error when the library has no matching album/artist. Continuation pages are
network-only because the library answers one ranked page, not a continuation
chain.

Local derivations, with no schema change:

- **Albums:** matching tracks grouped by album title (case-insensitive);
  artist is the first artist alphabetically, year is the earliest
  `release_year`, track count is the matched-row count, and artwork prefers
  the largest available stored image by the existing column order.
- **Artists:** matching tracks grouped by artist name (case-insensitive);
  subscribers are unknown locally.
- **Playlists:** empty page with `local: true` until the library/playlists
  exist in M4.

`tracks` has no YouTube album/artist browse-id columns, so local hits use
synthetic namespaced ids (`local:album:<title>`,
`local:artist:<name>`). They identify the local group for display/search
results; they are not openable YouTube browse pages. Recorded as architecture
debt 21 with repayment at M4.

Live probe (2026-12-13, `cargo run --example search`): `arijit singh` gave
albums 20 hits with page 2 (20), artists 10 hits with no continuation token
(a terminal page for that query), and playlists 20 with page 2 (20). A broader
`love` probe gave 20 hits and a second page of 20 for all three groups,
including artists, proving artist continuation works when more results exist.

## Browse shelf model (DECISION #21, B3.2, 2026-12-13)

`streaming::browse` returns one plain serde model for home
(`FEmusic_home`), charts (`FEmusic_charts`) and moods/genres
(`FEmusic_moods_and_genres`): `ShelfFeed { kind, shelves, continuation,
unknown_shelves }`, `Shelf { id, title, kind, items }`, and
`ShelfItem { id, kind, title, subtitle, thumbnail, duration_ms }` — no
lifetimes, no generics. Playable tracks carry `yt:<video_id>` ids; albums,
artists, playlists, charts and moods carry their browse ids verbatim.
`MusicBrowse::feed` follows continuations for at most
`MAX_PAGES_PER_CALL` (5) native pages per call and returns the next token
for resumption via `MusicBrowse::page`.

The parser works on the raw browse response in core rather than the vendored
parsed models: the vendored explore parser discards shelf grouping and never
populates moods/genres, and neither vendored parser exposes an unknown-shelf
count. Here, known renderers (`musicCarouselShelfRenderer`,
`musicShelfRenderer`, `gridRenderer`) parse into shelves; any other section
renderer is skipped, counted in `unknown_shelves`, and logged under
`browse`, so one unrecognised shelf cannot discard the feed. Unknown
*items* inside a known shelf are skipped silently.

Requests use the vendored session's per-request `YTMUSIC` selector, which the
vendor maps to the `WEB_REMIX` client context on a cloned context per
request; the literal string `WEB_REMIX` is rejected by the vendor client
whitelist, and the shared session is never mutated either way. Display text
is collected only from `text`/`simpleText` run fields — endpoint params and
tracking strings nearby are never harvested (regression-tested).

Live probe (2026-12-13, `cargo run --example browse`): home 9 shelves
(93 items, 1 unknown shelf — the tastebuilder prompt — logged as WARN),
charts 3 shelves (50 items), moods/genres 2 shelves (50 items).

## Browse region handling and cache (DECISION #21, B3.3, 2026-12-13)

`BrowseService` resolves region and language per request: the stored
`region` / `language` settings win; otherwise the system locale is used for
that request only. When neither yields a region, **no region override is
sent** (the service default applies), the cache key is `-`
(`UNKNOWN_REGION`), and `region unknown (service default)` is logged —
the region is never defaulted to `US` (#21 review follow-up, 2026-12-13).
Resolution is read-only — neither `gl` nor
`formData.selectedValues` (nor any derived region/language) is ever written
back to `settings` (test: a stored row stays the only row, and a derived
locale creates none). Region/language ride in a dedicated guest session per
`(region, language)` key (the shared app session is reused untouched when it
already matches, and never mutated), selected per request as in B3.2. The
system-locale source is injectable; production reads
`LC_ALL`/`LANG`/`LANGUAGE` because no OS locale API is in the dependency set
and B3.3 may not add one (debt 23, repayment at M7). If a browse response
echoes a `gl`/`countryCode` that differs from the request region, the
mismatch is logged under `browse`; live home/charts responses carry no such
echo (probed 2026-12-13), so the log fires only when a response does echo.

Cache (`0002_browse_cache.sql`, idempotent): `browse_cache(kind, region,
language, feed_json, fetched_at, fresh_until, stale_until)`, expiry decided
on read. Windows: home 15 min fresh / 7 days usable, charts 1 h / 7 days,
moods/genres 24 h / 30 days. A usable entry returns immediately (`stale`
past `fresh_until`) and refreshes in the background; a failed or empty
refresh never replaces it. A miss fetches (≤5 pages) and writes in the
background, so the write never blocks the returned answer (background work
is joinable via `await_background` for tests/shutdown). No usable cache +
network failure returns an empty feed flagged `offline`, never an error.

Live probe (2026-12-13, `cargo run --example browse`): cold run fetched
home 9 shelves/85 items, charts 3/50, moods 2/50 (all `cache: false`); the
immediate warm run answered all three from `browse_cache`
(`cache: true`, still fresh, same counts).

## Streaming health check tracks (DECISION #19, 2026-12-13)

`streaming::health` asks every production source for one fixed track once a day
and resolves one canary through the full chain. The set rotates by UTC day, so
removing one track cannot blind the check. These are YouTube **video ids**, the
only form the resolve chain takes; they are official label uploads, available
worldwide, and have been stable for years:

| Use | Video id | Track |
| --- | --- | --- |
| Track, day 0 | `dQw4w9WgXcQ` | Rick Astley — "Never Gonna Give You Up" |
| Track, day 1 | `kJQP7kiw5Fk` | Luis Fonsi — "Despacito" |
| Track, day 2 | `9bZkp7q19f0` | PSY — "Gangnam Style" |
| Canary | `aaaaaaaaaaa` | no such video: must classify as `Permanent` |

The canary id has the exact 11-character video-id shape on purpose. A malformed
id would be rejected by the clients as a bad request (or, worse, by yt-dlp
before any request), so it would not test the unavailable-track classification
that the health check watches. Any canary result other than `Permanent` is
logged as `classification drift` under the `health` category.

## Opus decoder risk note (DECISION #12, 2026-12-08)

`rusty-opus` 1.2.1 replaced the vendored `opus-decoder` 0.1.1, so no local
patch is carried and `vendor/opus-decoder` is gone.

- **Licence:** BSD-3-Clause. `LICENSES/BSD-3-Clause.txt` is the crate licence;
  `LICENSES/rusty-opus-NOTICE.txt` carries the derived-code attributions and
  the Opus patent pointers that upstream requires.
- **Memory safety:** 113 `unsafe` blocks and 74 `unsafe fn` in 42,412 lines.
  This decoder consumes network bytes, so the surface is real even though the
  wrapper catches panics.
- **Maintenance:** effectively a single-author crate. There is no second
  implementation or organisation behind it to inherit fixes.
- **Exposure rule:** Opus is only reached for tracks that have **no AAC
  format**. The resolve filter still asks for MP4/AAC first; the candidate list
  (AAC first, Opus second) is B1.2 and has its own decision. Opus is never
  offered before AAC.
- **Removal triggers**, any one of: a published memory-safety advisory; no
  upstream release for 12 months; an unexplained crash or caught decoder fault
  in the field; or the owner asking for process isolation. Removal means going
  back to the FFmpeg fallback or a new decoder decision, not relaxing the
  tests.
- **Pin:** `=1.2.1`. A version bump is a reviewed change with the conformance,
  seek and hardening gates rerun, never a `cargo update` side effect.

## Licence audit (2026-12-04)

- **Method:** licences declared on crates.io, read per crate/version, for the
  registry crates in `Cargo.lock` (417 packages, 14 of them `symphonia*`).
- **Counts outside the original allow-list:** MPL-2.0 14, Unicode-3.0 21,
  Zlib 3, CDLA-Permissive-2.0 1.
- **Dual-licensed crates:** the MIT/Apache-2.0 option is elected (including
  `r-efi`).
- **MPL-2.0 crates:** `symphonia`, `symphonia-bundle-flac`,
  `symphonia-bundle-mp3`, `symphonia-codec-aac`, `symphonia-codec-alac`,
  `symphonia-codec-pcm`, `symphonia-codec-vorbis`, `symphonia-core`,
  `symphonia-format-isomp4`, `symphonia-format-mkv`, `symphonia-format-ogg`,
  `symphonia-format-riff`, `symphonia-metadata`, `symphonia-utils-xiph` — all
  resolved at **0.5.5** by `Cargo.lock`, all used unmodified. `LICENSES/NOTICE`
  lists each with its source URL.
- No `symphonia*` crate is vendored and none appears in a `[patch]` section;
  the only patched crate is `innertube-rs`.

## Opus decoder (issue #4, DECISION #4; swapped by #12)

`rusty-opus = "=1.2.1"` (workspace and `core`), pinned exactly so a version
bump is a reviewed change rather than a silent `cargo update`. The old
`opus-decoder 0.1.1` vendored copy and its `[patch.crates-io]` entry are gone.

- **Licence:** `BSD-3-Clause`, already allow-listed. `LICENSES/BSD-3-Clause.txt`
  holds the text; `LICENSES/rusty-opus-NOTICE.txt` holds the derived-code
  attributions and patent pointers upstream requires. No dependencies, no build
  script, no native toolchain.
- **Role:** decode Opus packets that symphonia's Matroska demuxer hands over.
  Symphonia stays the demuxer and the AAC/FLAC/MP3 decoder; the wrapper lives in
  `core/src/playback/opus.rs` and returns interleaved `f32`.
- **Conformance:** `core/tests/opus_conformance.rs` (committed 100 s fixture,
  180 KB, generated with the `ffmpeg` CLI, plus a 6 s transient-rich tone-burst
  fixture, 152 KB, that reaches a short-block count above 8),
  `core/tests/opus_throughput.rs`, and `core/tests/opus_mutation.rs` (the small
  deterministic hardening guard, fixed seed, 2,000 packets). `ffmpeg` is a
  development tool for the reference decode, never a build dependency. The gate
  run sets `INFI_REQUIRE_FFMPEG=1`, which turns a missing `ffmpeg` into a
  failure instead of a silent skip.
- **Seek pre-roll:** `OPUS_PREROLL_MS = 320`. RFC 7845 §4.6 asks for at least
  80 ms; the #12 measurements showed 80 ms leaves the first 80 ms after a seek
  at -44.9/-36.0/-76.4 dBFS, while 320 ms reaches -116.4/-107.5/-149.8 dBFS on
  the three real streams.
- **Vendored patch retired (DECISION #10, E-011):** there is nothing to patch.
  The release profile still enables `overflow-checks` for this crate
  (`.release.package.rusty-opus`), so a wrapping shift cannot pass silently.
  `vendor/opus-decoder/PATCHES.md` is removed with the directory; the upstream
  report stays in `docs/upstream/opus-decoder-vq-mask.md` for the historical
  record only.
- **Removal triggers:** see the risk note above.
- **Reference limits:** anti-collapse fills collapsed bands with
  implementation-defined noise. On dense broadband transient content, ffmpeg's
  native Opus decoder and libopus themselves differ by −40.4 dBFS, so a
  sample-RMS gate on noise bursts is not meaningful; real music and tone bursts
  are stable references (−101 to −76 dBFS and −94.6 dBFS whole-file).
- **Known property — 2-frame (42 µs) lag behind libopus:** the pure-Rust
  decoder emits samples 2 frames (42 µs at 48 kHz) behind libopus for the same
  bitstream. It is a constant offset, not drift (identical at 10 s, 50 s and
  95 s), and at that alignment the difference is -67.4 dBFS. It is smaller than
  one Opus packet (20 ms) and the seek path already trims to the sample, so it
  is accepted, not compensated. A crate bump that changes the number is a
  behaviour change and must be re-measured by `opus_conformance`.

## Notes

- FFmpeg must be dynamically linked (LGPL) and shipped with a notice; see
  spec `27d. The LGPL Compliance Notice`. Nothing links FFmpeg today.
- `LICENSES/` holds the full MPL-2.0 text and `NOTICE`.
- No dependency is added without an entry in this file.

## Lyrics model and cache (DECISION #28, B4.2, 2026-12-14)

No provider is contacted in B4.2 and no dependency is added. The model
(`core/src/lyrics/model.rs`) is plain serde data at four timing levels
(syllable, word, line, static) with provenance and an optional five-signal
score breakdown; the cache (`0003_lyrics_cache.sql`, replacing the unused
0001 placeholder) stores parsed winner/runner-up payloads — no full
provider URLs, no credentials. Provider endpoints, response fields and
rate limits are recorded here in #27 before each adapter is written.

## Lyrics providers research (DECISION #27, B4.1, recorded before any adapter)

Probed live 2026-12-14. Only keyless, publicly reachable providers are
built. One request per provider per track; a descriptive User-Agent
naming the project and its repository is sent to every provider.

| Provider (chain order) | Endpoint / method | Response fields used | Stated duration? | Timing offered | Rate limit / terms | Verdict |
| --- | --- | --- | --- | --- | --- | --- |
| YTM (`ytm`) | vendored innertube-rs `Innertube::get_music_lyrics(video_id)`: InnerTube `POST /next` then `POST /browse` on the existing session (same basis as the resolver) | `MusicLyrics { lyrics_text, footer, title, is_synced }` from the description shelf | no | plain text (`is_synced` is always false in the vendored parser) | no key; unofficial InnerTube API, already relied on for resolve/search | **build** (needs a `yt:` track id; live sample confirmed by the #27 probe) |
| lrc.red (`lrcred`) | `GET https://lrc.red/search.json?q=...` then `GET /s/{isrc}.lrc` or `.ttml` | search hits: `isrc, title, artist, album, year, duration`; detail adds `sync`, `language`, `files` | yes (seconds, float) | word (TTML/LRC files) | keyless; terms require a descriptive User-Agent or `X-Client-ID` and credit/linkback where shown | **recorded unavailable, skipped**: search returns metadata only, so lyrics need a second request — over the one-request-per-provider-per-track rule as written |
| Unison (`unison`) | `GET https://unison.betterlyrics.org/lyrics?v=<video_id>` | `data { song, artist, album, isrc, lyrics (TTML), format, syncType, submitter }` | no (TTML body carries `dur`) | word/syllable (richsync TTML) | keyless reads; use is for people, non-profits and open-source projects whose lyrics are free to every user (infi-G qualifies); attribution required: credit Unison and the submitter where lyrics are shown — carried in our provenance attribution | **build** (needs a `yt:` track id) |
| LRCLIB (`lrclib`) | `GET /api/search` with `track_name`, `artist_name`, `album_name`, `duration` (seconds) | `trackName, artistName, albumName, duration, instrumental, plainLyrics, syncedLyrics` (LRC; enhanced `<mm:ss.xx>` word tags when `hasWordSync`), `id` | yes (seconds) | line, word when enhanced | no key for anonymous access; generous rate limiting, `429` + `Retry-After` when exceeded; descriptive User-Agent requested (higher limits for registered apps) | **build** |
| lrcmux (`lrcmux`) | `GET https://api.lrcmux.dev/get` with `artist`, `title`, `album`, `duration` (seconds) | `track { title, artist, album, duration, isrc, cover }`, `meta { source, level }`, `lines [{ text, start, end, words [{ text, start, end }] }]` (ms) | yes (via `track.duration`) | word (its own fan-out picks a source; `meta.level` says which) | free public instance, no key (OpenAPI at `api.lrcmux.dev/openapi.json`); no published numeric limit | **build** |
| plain (`plain`) | `GET https://api.lyrics.ovh/v1/{artist}/{title}` | `{ lyrics }` plain text only; 404 `{ error }` when absent | no | static text | keyless public API; no published numeric limit | **build** as the plain-text provider |

Live samples (2026-12-14, one-off probes, not committed):

- LRCLIB `/api/search` for "Never Gonna Give You Up" / Rick Astley returned
  records with `duration: 212.0`, `plainLyrics` and word-sync-capable
  `syncedLyrics`; `/api/get` with `duration=212` matched the same track.
- lrcmux `/get?artist=Rick Astley&title=Never Gonna Give You Up&duration=213`
  returned word-level JSON lines (`meta.level = word`, source KuGou) with
  `track.duration = 213` and an ISRC.
- Unison `/lyrics?v=Ugr4KKK_SqY` (Justice, "Explorer") returned richsync
  TTML with per-word spans; `/lyrics?v=dQw4w9WgXcQ` returned a clean
  `404 NOT_FOUND` (no entry), which the adapter treats as no candidates.
- lyrics.ovh `/v1/Rick Astley/Never Gonna Give You Up` returned the plain
  text of the song.
- lrc.red `/search.json?q=Never Gonna Give You Up Rick Astley` returned
  metadata hits only (first hit ISRC `GBARL9300135`, `duration: 214.72`);
  lyrics require the follow-up `/s/{isrc}.lrc` request (see verdict above).

## Metadata providers research (DECISION #29, B4.3, recorded before any adapter)

Probed live 2026-12-14. Only keyless providers are built. Stage 1 asks
Deezer, iTunes and MusicBrainz at the same time (one request per provider
per track, 4 s each, 6 s stage deadline); stage 2 asks the Cover Art
Archive only when a MusicBrainz release id exists (3 s). Per-provider
request limiter: MusicBrainz ≥1.1 s between requests, iTunes ≥3 s,
Deezer ≥0.1 s. A descriptive User-Agent naming the project and its
repository is sent everywhere (MusicBrainz requires it). Privacy: each
lookup sends the track title, artist and duration to these services;
the settings model (B6) must offer a switch for online metadata/lyrics.

| Provider | Endpoint / method | Response fields used | Rate limit / terms | Live sample (2026-12-14) |
| --- | --- | --- | --- | --- |
| Deezer | `GET /search/track?q=artist:"…" track:"…"&limit=5` | `title, artist.name, album.title, album.cover_medium/cover_big/cover_xl, duration (s), isrc, explicit_lyrics, track_position, release_date` when present | no key; documented quota ≈50 requests/5 s per IP (hence the 0.1 s limiter) | **search currently returns `total > 0` with `data: []`** for every query tried (plain, fielded, browser UA): the anonymous search rows appear withheld upstream, while `GET /track/{id}` still answers fully (isrc, release_date, covers). The adapter parses search responses and simply contributes no candidates today; recorded, not silently dropped |
| iTunes | `GET /search?term=…&media=music&entity=song&limit=5` | `trackName, artistName, collectionName, trackTimeMillis, releaseDate, primaryGenreName, trackNumber, trackExplicitness, artworkUrl100` | no key; no published numeric limit (observed IP throttling around 20/min unauthenticated) — the 3 s limiter is our own conservative spacing | "Never Gonna Give You Up": duration 213573 ms, genre Pop, track 1, notExplicit, 100px artwork URL — all fields as expected |
| MusicBrainz | `GET /ws/2/recording?query=recording:"…" AND artist:"…"&fmt=json&limit=5` | `id` (recording MBID), `title`, `artist-credit[{name, artist.id}]`, `length` (ms), `releases[0]{id,title,date}`, `isrcs`/`genres` when present | no key; identifying User-Agent required; at most 1 request/second (hence 1.1 s) | search hits carry recording id, artist id and a release id, but lengths were excerpt-like (91 s/176 s) and `isrcs`/`genres` came back empty in search (a lookup with `inc=isrcs+genres` also returned empty isrcs for that recording) — MB ids are the reliable contribution, matching the decision that MusicBrainz is their only source |
| Cover Art Archive | `GET https://coverartarchive.org/release/{mbid}` | `images[{image, thumbnails{small,large}, types, front}]` | no key; same operator etiquette as MusicBrainz (one request per lookup) | release `281ee905-…` returned Front (250/500 thumbs + full image) and Back entries with per-size thumbnail URLs — exactly the size classes the merge keeps |

**Built:** all four, with the Deezer caveat above. No image bytes are
downloaded or cached in this issue; artwork is URLs only, one per size
class (250/500/1200) when offered, with the quality policy's 250 px
fallback applying to the URL choice.

## Import providers research (B5, #30, recorded before any adapter)

No live accounts were available to probe (no credentials exist on this
machine and none may be invented); shapes below are from the official
API documents, pinned by scripted-server tests instead of live samples.
Every import sits behind its own account status (`accounts` table);
a missing or failed account never writes to the library.

| Provider | Endpoint / auth | Fields used | Verdict |
| --- | --- | --- | --- |
| Spotify | `POST https://accounts.spotify.com/api/token` (client-credentials, HTTP Basic) → `GET /v1/playlists/{id}/tracks`, `GET /v1/search?type=track` with Bearer token | track `id, name, artists[].name, album.name/images, duration_ms, external_ids.isrc, explicit` | **build** behind supplied client id/secret; without them the account status is `not_configured` (no infi-G developer app credentials exist) |
| YTM | vendored innertube `get_music_playlist_page` on the existing session (public playlists need no login) | playlist items `video_id, title, artists, album, duration` | **build** (playlist target only) |
| Apple Music | MusicKit developer token (JWT signed with a paid Apple developer key) is required for the catalogue API | — | **recorded unavailable**: no key exists and none can be invented; adapter exists behind the trait and reports `not_configured` |
| Tidal | OAuth 2.0 device/user flow tied to a registered app | — | **recorded unavailable** in this slice for the same reason; reports `not_configured` |
| Subsonic | `GET /rest/search3.view`, `/rest/getPlaylist.view` with `u/t/s/v/c/f=json` params; token auth `t=md5(password+salt)` | song `id, title, artist, album, duration, isrc, coverArt` | **build** (MD5 implemented in-tree, RFC 1321 vectors tested; no new crate) |
| Jellyfin | `POST /Users/AuthenticateByName` → `GET /Users/{id}/Items?IncludeItemTypes=Audio` (+ `ParentId` for playlists) with `X-Emby-Authorization` | item `Id, Name, Artists, Album, RunTimeTicks` | **build** |

Credential storage: this slice never persists secrets. Credentials are
passed per import call; the `accounts` row records kind, status,
capabilities and last-sync only (the `auth_json_encrypted` column holds
`{}` — no secret material). A keyring/encrypted-store decision belongs
to the settings phase (B6); adding a crate for it here would need its
own consultation.

## Downloads and scrobbling research (B6, #31, recorded before adapters)

**Download pipeline (B6.1).** The FFmpeg CLI already installed on the
machine (WinGet `ffmpeg-N-…-gpl`, also used by the Opus conformance
tests) is invoked as a process, never linked: transcode to AAC/M4A
(native `aac` encoder) or MP3 (`libmp3lame` in the GPL build) with
`-metadata title/artist/album`, then verify the result decodes
(`ffprobe` duration within tolerance of the track, else a null-decode
fallback) before the job is marked done. Discovery mirrors yt-dlp:
`INFI_G_FFMPEG` env, then `ffmpeg` on PATH; `INFI_G_FFPROBE` likewise.
No new crate and no linked FFmpeg (LGPL/GPL build rules unchanged).

**ListenBrainz (B6.2, primary).** `POST /1/submit-listens` with
`Authorization: Token <user token>` and JSON
`{"listen_type":"single","payload":[{"listened_at":<unix>,
"track_metadata":{"track_name":…,"artist_name":…,"release_name":…,
"additional_info":{"duration_ms":…,"listening_from":"infi-G"}}}]}`.
The token is the user's own from their ListenBrainz profile — no app
registration or OAuth flow is needed to submit. Live probing from
this machine was bot-checked (browser-verification interstitial), so
the payload shape is pinned by scripted-server tests; the token is
passed per call, never stored or logged (B5 credential policy).

**Last.fm (B6.2, secondary) — deferred, recorded.** Submitting needs
a registered API key/secret pair and a session key per user; no such
app credentials exist for infi-G and none can be invented. The B5
`scrobble_events` outbox is provider-neutral, so Last.fm delivery can
be added behind the same drain later without schema change.

**Settings/log export/crash model (B6.3).** Typed keys over the
existing `settings` table (unknown keys preserved); log export is a
minimal stored-ZIP writer written in-tree (no zip crate); the
crash-report dialog is a plain-data model + JSON file only (no UI
before B7, per the work order).

## Riff audio presets — licence record (DECISION #32 preset condition)

The six playback presets (Default, Speed Up (orig pitch), Speed Up,
Slowed + Reverb, Nightcore, Distortion) and their numeric values were
researched from the Riff codebase (local study clone, not shipped).
Riff is MIT-licensed (Copyright (c) 2026 rootscripts; `LICENSE` in
its tree, `"license": "MIT"` in its `package.json`).

No Riff code was copied: the values (speed/pitch factors, reverb and
echo amounts, distortion drive/volume, position-scale semantics) were
reimplemented in-tree (`core/src/playback/presets.rs`) — OLA
time-stretch, Schroeder reverb, feedback echo and waveshaper
distortion are our own implementations of the same numeric recipes.
Because nothing was copied, no LICENSES entry or attribution file is
required; this record is the provenance note. Preset names are Riff's
user-facing labels, reused as descriptive UI copy.

Seek exactness under presets is covered by
`seek_is_exact_under_every_preset` (engine) and
`position_scale_matches_riff_semantics` (all six presets).

## Desktop owner-directed round: local tags, history, region and local playback (2026-12-20)

- Local file inspection uses the existing symphonia stack (`core/src/library/local.rs`)
  to read ID3v2/MP4/Vorbis/FLAC tags, duration and average bitrate; no new crate.
  Untagged files fall back to a cleaned file stem, and the filename prefix
  (`02 - `) is stripped without being treated as an artist.
- History is written on playback start through `library_record_play`, a
  history-only insert kept separate from scrobbling so a play does not require
  a scrobble target. `library_clear_history` clears the history table.
- Local track rows are persisted through `library_local_tracks`; the desktop
  model re-inspects stored paths at startup to repair older metadata.
- `browse_set_region` stores an uppercase 2-letter `region` in the typed
  `settings` table (blank/null deletes it, meaning service default/Auto) and
  clears `browse_cache` so the next Home/charts fetch uses the new region.
  The desktop UI persists the selection separately as `recommendationCountry`.
- Local/downloaded playback resolves the file path before the stream resolver
  and skips network lyrics and high-resolution cover fetches for local files.
  Song info, Open in folder and Delete download are desktop-side file/system
  actions on the downloaded path.

## Desktop owner-directed round: cover and audio disk cache (2026-12-23)

- Cover images are cached on disk by the desktop `Artwork` loader under
  `~/.infi-g/data/cache/covers`, keyed by the SHA-256 hash of the URL (JDK
  `MessageDigest`, no new dependency). The store is capped at 1500 files and
  512 MB, evicts the oldest files, and writes via a temp file before rename.
- Streamed audio is cached on disk by Core `playback::cache::AudioCache` under
  `<data_dir>/cache/audio`, keyed by a stable FNV-1a hash of the track id.
  Completed spool copies are written atomically and capped at 1 GiB with
  least-recently-used eviction. No schema, resolve-chain, candidate-list or
  dependency change.
