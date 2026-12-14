# Riff borrow list — research for the senior

**Purpose:** record what is worth borrowing from
[quietdom/riff](https://github.com/quietdom/riff) (MIT, studied
2026-12-14 at `8c6491d`, v44.1.1; cloned locally and **kept** per
owner instruction until research is declared over). Companion to
`melodify borrow list.md`. Licence: MIT — copying is permitted with
notice in `LICENSES/`; as with Melodify most value is patterns and
API shapes (facts), not the JS itself.

**Evidence basis:** static study of the cloned tree only — no live
endpoint probes were run in this pass. Where behaviour is inferred
from code, it says so.

---

## 1. What Riff is

An Electron desktop player (Windows/macOS/Linux) for **YouTube
Music, YouTube, SoundCloud and local files**. Architecture:

- **Electron main** (`src/main/main.js`, 2,369 lines) spawns a local
  Node HTTP server (`src/server/server.js`, 8,947 lines) and talks
  to it over `http://127.0.0.1:<port>/api/*`.
- **Renderer** (`src/renderer/app.js`, ~27,944 lines) — all UI,
  queue, search, imports UI. Playback decode is Chromium's
  `<audio>` element; `src/renderer/audio.js` is a WebAudio DSP graph
  (10-band EQ, reverb convolver, distortion, normalizer) hung off
  the element — presentation-layer DSP, not portable to cpal.
- **YouTube Data API v3** (`src/main/youtube-data.js`) is used only
  for the signed-in user's own liked videos/playlists (OAuth), not
  for streaming. Streaming resolution lives in `server.js`.

## 2. Providers and fallback paths

Stream resolution (`/api/stream-info`) tries, in order, each falling
through on failure:

1. **Direct InnerTube player API** (`fetchDirectYoutubeStreamServer`):
   races **IOS 20.10.4** and **ANDROID_MUSIC 7.27.52** clients with
   `Promise.any` (TVHTML5 unshifted when the user has YT auth
   cookie headers), 2.2 s timeout, IPv4 keep-alive agent. Picks
   URL-only audio formats (rejects `signatureCipher`/`cipher`),
   sorts by bitrate per quality (low ↑ / high·max ↓ / medium prefers
   m4a → webm), itag-18 muxed fallback. Playability ≠ OK rejects.
2. **SoundCloud search fallback**: search SoundCloud by
   `artist - title` and stream that instead — a genuine
   cross-platform rescue path when YouTube fails.
3. **yt-dlp** `-g bestaudio/best` (15 s SIGKILL timeout, socket 10 s,
   2 retries). Age/bot/login error text sets a `needYtAuth` flag.

Format strings by quality (direct path): default
`ba[ext=m4a]/ba[ext=webm]/ba/18/b/best`, low `wa[ext=m4a]/wa/ba/…`,
high/max `ba/18/b/best`. SoundCloud/share path prefers non-DASH http
MP3-128 then m4a.

**SoundCloud** (`fetchDirectSoundCloudStreamServer`,
`resolveScTranscodingServer`): scrapes `client_id` from
soundcloud.com JS bundles (seeded fallback id hardcoded, 30-min
cache, refresh + retry once on 401/403), picks transcoding
progressive → non-encrypted HLS → first non-snipped, appends
`track_authorization`, rejects `/preview/` and `cf-preview-media`
URLs. Search also available via yt-dlp `scsearchN:` dump-json.

**Serving:** resolved URLs are proxied through the local server
(`/api/audio-proxy`, HLS direct), cached in memory and on disk
(`cacheResolvedStreamToDisk`, HLS excluded), with in-flight promise
de-duplication (`streamInfoInflight`) and a first-result prefetch
(`prefetchTrack`, max 2 concurrent).

## 3. Download pipeline (deep dive)

Two download paths share one endpoint (`/api/download`, formats
`mp3|m4a|flac|opus|wav|ogg`, quality `0|2|4|5` → bitrate map
`320k|256k|192k|128k`, optional trim start/end, optional custom dir):

- **Cached-file path:** if the track is already in the disk cache,
  re-encode from cache with ffmpeg: optional `-ss/-to` trim, second
  input = downloaded cover, `-map 0:a:0 -map 1:v:0 -c:v mjpeg`
  (`attached_pic`; MP3 adds `-id3v2_version 3` + cover title/comment
  metadata), `-b:a` by quality for lossy formats, title/artist
  metadata. Client disconnect SIGKILLs ffmpeg and deletes the
  partial output.
- **Download path:** yt-dlp `-x --audio-format <ext> --audio-quality
  <q> --embed-metadata [--embed-thumbnail --convert-thumbnails jpg]`
  with trim as `--postprocessor-args ffmpeg:-ss … -to …`, 60 s
  timeout, in-flight de-duplication by
  `(id, artist, title, ext, quality, trim)`, partial-file cleanup on
  close/failure (only files created during this run), then a
  **finalize pass**: second ffmpeg run embedding the *fetched* cover
  (yt-dlp's embedded thumbnail is replaced/normalised) before
  rename-in. Retry once on 403/bot/DRM-flavoured errors. Unsafe or
  deezer.com target URLs are replaced with a `ytsearch1:` query
  (`"<artist> <title> official audio"`).
- **Background cache:** `downloadTrackToDisk` (queue prefetch) uses
  yt-dlp `-x --audio-format best` into the cache dir, keeps the file
  only if > 60 KB, writes a metadata sidecar, de-dupes via a
  `downloadingSet`.
- **Encode/render path** (`/api/encode`): the built-in audio editor
  renders trimmed/effected audio to WAV then encodes with the same
  cover-embed ffmpeg args (`raw` downloads land as temp WAVs for the
  editor).

Versus our B6.1: same skeleton (stage → transcode → embed → verify),
differing in (a) no duration verification step (yt-dlp exit code is
the only gate), (b) cover-art embed is a *second* ffmpeg pass with
format-specific tag dialects (ours: single-pass `-metadata`, no
cover), (c) trim/download-range is a product feature (ringtone-style
clips + editor), (d) six output formats vs our two.

## 4. Search dropdown and search page (deep dive)

**Dropdown:** there is **no live-suggestion dropdown and no
search-as-you-type**. Typing only toggles the clear button (empty →
restore home). What exists is a **history panel**: localStorage
search history (tracks, artists with verified flags, raw queries),
filtered live by the typed prefix (`normalizeMatchText` includes),
click track → play, click artist → artist profile, click query →
run search. Search fires on **Enter or the search button only**.

**Search page:** platform segmented control (YouTube Music /
YouTube (hidden behind a settings toggle) / SoundCloud) re-runs the
current query on switch. Server-side (`handleSearch`):

- YTMusic: InnerTube `ytmusicSearch` (songs params, 2 retries,
  10 s) → `directYoutubeSearch` (yt-dlp `ytsearch`, 40) → metadata
  fallback (below), then `cleanSearchResults` (title/artist-aware
  cleaning/dedupe).
- YouTube: `directYoutubeSearch` → metadata fallback.
- SoundCloud: api-v2 direct search (40).
- Results held as a **pool**: first page fetches up to 40, cached
  5 min (`pool:<platform>:<query>`), pagination slices the pool by
  `offset` — no re-query per page turn. Each sliced result gets an
  `isCached` flag (disk-cache presence) via parallel stat calls, and
  the **first result is prefetched** (stream resolved into cache).
- **Metadata fallback** (`fetchMetadataSearchFallback`): when YouTube
  search is empty, Deezer search → iTunes search, mapped to
  `dz_<id>` / `it_<id>` pseudo-tracks with `searchQuery`
  ("Artist - Title") that resolve to a real stream *at play time*
  via the candidate-matching path (see §5). Artwork upgraded
  (iTunes 100→600, Deezer cover_xl).

Contrast with Melodify (300 ms debounce + live sections) and infi-G
(backend 4-group parallel + FTS + prefix cache; UI contract is M7):
Riff's search *page* plumbing (pool cache, offset slicing, prefetch,
isCached badges, metadata-fallback candidates) is backend-shaped and
portable; its *dropdown* (history-only, Enter-to-search) is weaker
than both Melodify's live dropdown and our planned M7 contract.

## 5. Imports pipeline — platforms supported

| Platform | Route(s) | Method | Auth needed |
| --- | --- | --- | --- |
| **Spotify** (public playlist) | `/api/spotify-import` | Web-API try → embed page `__NEXT_DATA__` scrape → session `accessToken` from page props → full playlist fetch; UA rotation retry on 403/429; typed error codes (404/403/429/private) | none for public playlists |
| **Spotify** (own library) | `/api/spotify-auth-start/callback/status/logout`, `/api/spotify-library` | OAuth **PKCE** (S256), token refresh (`grant_type=refresh_token`) | user OAuth; registered app client id |
| **Apple Music** | `/api/apple-import` | Album: iTunes lookup (keyless). Playlist: fetch page HTML → `serialized-server-data` JSON or `ld+json` walk (title/cover/trackCount extracted) | none (scrape; no MusicKit token) |
| **Deezer** | `/api/playlist-import` (deezer.com host) | Public API `/playlist/{id}` + pagination via `tracks.next` (≤100 pages) | none |
| **Yandex Music** | `/api/yandex-import` | Public API: playlist, album `with-tracks`, tracks-by-ids backfill for missing items | none observed |
| **SoundCloud** | `/api/playlist-import` | `api-v2/resolve` (short-link redirect following, `secret_token` for private), likes pagination via `__sc_hydration` user extraction | none (scraped client_id) |
| **YouTube / YTM** (own library) | `youtube-data.js` via Google OAuth | Data API v3: liked videos (`myRating=like`, pageToken loop with repeat-token guard, >1000-like warning), own playlists + items, durations batched 50/call | Google OAuth token |
| **YouTube / YTM** (public link) | `/api/playlist-import` | yt-dlp flat playlist dump | none |
| **Last.fm** | `/api/lastfm/*` | token → mobile-session (`auth.getMobileSession`, MD5 `api_sig`) → `track.scrobble` / `track.updateNowPlaying` | **hardcoded shared default key+secret in source** — do not copy |

**Candidate resolution (the unifying trick):** imported/metadata
tracks carry synthetic ids (`sp_`, `dz_`, `it_`, `ym_`, `cand_…`)
plus a cleaned `title/artist/searchQuery`
(`parseSmartArtistAndTitle` strips "(Official Music Video)", VEVO,
"- Topic" suffixes, splits "Artist - Title" uploader strings). At
play time a non-real-id track is re-resolved: search by
title+artist and take the best stream (§2 chain). Imports therefore
never need the source platform to be playable — only identifiable.

## 6. Error handling assessment

Strong: per-call timeouts everywhere (2.2 s direct clients, 10–18 s
yt-dlp/search, 30 s Data API, SIGKILL on expiry); in-flight promise
de-duplication for streams/search/lyrics/downloads; a stuck-request
watchdog (10 s ticker logging requests open > 8 s); binary
resolve-cache with one ENOENT re-resolve retry; yt-dlp child env
scrubbed of proxy vars; cookie-jar cleanup on every exit path;
typed HTTP errors on import routes (404/403/429/private distinct).

Weak: errors are strings, not classified (no transient/permanent
taxonomy like our `AppError`); several fallbacks swallow to `null`;
the hardcoded Last.fm secret; 27k-line renderer concentrating logic
that makes behaviour hard to reason about (our module split is
healthier).

## 7. Borrow list

**Adopt (patterns, small):**
1. **IOS + ANDROID_MUSIC InnerTube clients raced in parallel**
   (2.2 s fast-fail) as additional chain entries — needs a senior
   chain DECISION and health-check evidence before defaulting.
2. **Cross-platform search fallback**: YouTube fail → SoundCloud
   search by title/artist, gated by our fuzzy match thresholds.
3. **SoundCloud source**: client-id scrape (30-min cache, 401
   refresh-retry), transcoding pick (progressive → HLS-non-encrypted),
   preview/DRM rejection.
4. **Search pool pattern**: fetch-40 pool, 5-min TTL, offset slicing,
   first-result prefetch, `isCached` badges — complements our
   prefix cache; the metadata-fallback candidates (Deezer→iTunes,
   `dz_`/`it_` ids resolved at play) fill empty-result cases.
5. **Lyrics**: broken-text (mojibake) detection + eviction; custom
   local `.lrc` override takes priority over fetched lyrics.
6. **Downloads**: cover-art embed pass (`attached_pic`, ID3v2.3 for
   MP3) + format ladder incl. FLAC/Opus/OGG/WAV; trim-range downloads
   as a later option. Keep our verification step (theirs has none).

**Adapt (needs own implementation):**
7. **Keyless playlist imports that bypass developer apps**: Spotify
   embed-scrape → session-token full fetch; Apple album via iTunes
   lookup (already have) + playlist HTML scrape; Deezer public
   pagination (already have parser); Yandex public API. Each is
   fragile-by-nature (scrapes) — gate behind account status like
   B5's other imports, with typed private/404/429 outcomes.
8. **Candidate-id import model**: imported rows stay metadata-only
   (`sp_`/`dz_`/… + cleaned searchQuery) and resolve at play time —
   matches our B5 `imported_tracks.matched` flag; adopt the
   title-cleaning rules (`parseSmartArtistAndTitle` equivalents)
   into matching.
9. **Last.fm flow shape** (token→session→signed scrobble) — only
   with our own registered key; never a shared hardcoded secret.

**Do not adopt:**
10. Hardcoded Last.fm key/secret (credential leak pattern).
11. Enter-to-search-only UX and history-only dropdown (Melodify's
    live debounce model is better; see melodify doc).
12. Electron/local-server architecture, WebAudio DSP graph,
    yt-dlp-first resolution, stringly-typed errors.

## 8. Open questions for the senior

1. Add IOS/ANDROID_MUSIC to the vendored chain (with health-check
   evidence first), or keep WEB_REMIX/ANDROID_VR only?
2. SoundCloud as a first-class source (chain position + the
   cross-fallback when YouTube fails)?
3. Keyless scrape-based imports (Spotify embed, Apple HTML) —
   acceptable fragility behind account status, or official-API-only?
4. Yandex import worth including (public API, no auth) in B5.5's
   remaining slice alongside Apple/Tidal decisions?
5. Download ladder expansion (FLAC/Opus/OGG + cover embed) in B6.1
   follow-up, or keep AAC/MP3?

## Appendix — evidence base

- Files studied at `8c6491d`: `src/server/server.js` (resolution
  chain ~2845–3230, direct InnerTube 728–848, SoundCloud 850–985,
  downloadTrackToDisk 1960–2049, search pool 2430–2600, metadata
  fallback 2380–2428, handleDownload 4151–4420, encode 4527,
  lyrics 5449+, Spotify import 5873+, Apple 6061+, Yandex 6307+,
  playlist dispatcher 6575+, Last.fm 7915–8050, routes 8139–8895),
  `src/main/youtube-data.js` (Data API v3 library import),
  `src/main/main.js` (Electron shell), `src/renderer/app.js`
  (history panel ~10209, Enter-to-search ~14654, platform switch
  ~14694, candidate ids), `src/renderer/audio.js` (WebAudio DSP),
  `package.json` (deps: hls.js, tone, discord-rpc,
  electron-updater), `README.md` (feature claims).
- No live endpoint probes were run in this pass (static study).
  Melodify live-probe results are in `melodify borrow list.md`.
- Clone kept intact at `Documents/opus-eval/riff-study` per owner
  instruction (research not over).
