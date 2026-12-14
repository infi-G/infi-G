# Melodify borrow list — research for the senior

**Purpose:** record everything worth borrowing from
[Melodify-Android](https://github.com/UranophileLab/Melodify-Android)
(MIT, studied 2026-12-14 at `3241c84`, v5.5.1), structured so the
senior can DECIDE from this one document. The open discussion at the
end — **should JioSaavn become the first-priority stream source,
ahead of InnerTube and yt-dlp?** — is the main question this file
exists to frame. Licence note: the repo is MIT; copying code/patterns
is permitted with notice in `LICENSES/`. Most transfers below are
patterns and API shapes (facts), not Kotlin code, which would not
port line-by-line to the Rust core anyway.

---

## 1. What Melodify's backend is

An Android app (Kotlin, Media3 ExoPlayer 1.9.3, OkHttp 5.3.2) whose
entire catalogue comes from the **unofficial JioSaavn API**, reached
two ways:

| Route | Used for | Notes |
| --- | --- | --- |
| Their Cloudflare worker `jiosaavn-api.uranophilelab.workers.dev/api/` (wraps the saavn.dev API) | search (songs/albums/artists/playlists), song/album/artist/playlist detail, suggestions, lyrics, `POST /lossless/stream-url` | Primary API. Returns decrypted `downloadUrl` quality ladder directly. |
| Direct `www.jiosaavn.com/api.php?__call=…&ctx=web6dot0&api_version=4` | song search (first try), playlist-by-link → id extraction | Search results are re-shaped client-side into the worker's JSON shape (`parseJioSaavnSearchResults`); **no media URLs** (direct `more_info` carries `encrypted_media_url`, which the app never decrypts). |

Verified live 2026-12-14: worker search and direct `api.php` search
both answer 200. Worker song detail contains **no ISRC field**
(search or detail) — matching a Saavn song to a known track must be
fuzzy (title/artist/duration), never ISRC-exact.

## 2. Provider fallback paths

**Playback resolution** (`MusicPlayerManager.resolveStreamAndPlay` →
`fallbackStreamResolution` → `fetchSongDetailsAndPlay` →
`searchAndPlayByTitle`), every step falling through on error *or*
blank result:

1. Locally downloaded file, if present.
2. If quality preference is `lossless`: worker `POST /lossless/stream-url`
   `{quality, song:{id,title,subtitle,duration,source}}` → FLAC/hi-res URL.
3. `song.downloadUrl` already carried by the song object.
4. Re-fetch song by id → its `downloadUrl`.
5. Search `title + artist`, take the first result's `downloadUrl`.
6. Give up silently (prepare with empty URL).

Quality selection (`getDownloadUrl`): exact bitrate match (https
preferred; http upgraded to https), else the last (highest) entry.
Ladder offered by the worker: **12/48/96/160/320 kbps AAC-in-MP4** on
direct CDN URLs (`aac.saavncdn.com`) — no signed/expiring URLs, no
deciphering. **Lossless reality check (probed 2026-12-14):**
`POST /lossless/stream-url` on their own worker returns **404
`route not found`** — the lossless branch currently always falls
back to the 320 kbps ladder in-app. `saavn.dev` did not resolve from
this machine. Treat lossless as *unavailable until someone proves an
endpoint*, not as a reason to sequence the chain.

**Search:** chips — All = one `globalSearch` call returning
topQuery + songs/albums/playlists/artists sections; per-category
chips fetch 50/page lazily. Song search tries direct `api.php`
first, then the worker.

**Decoders:** ExoPlayer/Media3 decodes everything natively
(AAC/MP3/OGG/Opus/FLAC) over `DefaultHttpDataSource` (15 s
connect/read, cross-protocol redirects) + `SimpleCache`
(`FLAG_IGNORE_CACHE_ON_ERROR`). FFmpegKit exists **only for downloads**
(MP3 `libmp3lame -qscale:a 0`, OGG vorbis), jaudiotagger for tags.
Nothing here transfers to our decoder stack (symphonia + rusty-opus
already covers AAC/Opus; FFmpeg CLI covers transcode, B6.1).

**Downloads/tagging** (`TrackDownloader`): best `downloadUrl` →
optional transcode → jaudiotagger embed (incl. synced lyrics fetched
from LRCLIB, which they also bundle as a module — the same endpoint
we use). Equivalent to our B6.1 except tag-library vs ffmpeg-metadata.

## 3. Home, recommendations, search — comparison with infi-G

| Area | Melodify | infi-G (today) | Verdict |
| --- | --- | --- | --- |
| Home feed | **Random search seeds**: songs/artists/albums/playlists from randomly picked text queries (`2026 …`, `Billboard new`, artist names); new-releases = 12 text searches interleaved + deduped. Cached in SharedPreferences **with no TTL**. | Real YouTube Music editorial shelves (`FEmusic_home` 9 shelves/93 items, charts, moods/genres), region-aware, `browse_cache` stale-while-revalidate (home 15 m fresh/7 d usable). | **Ours is better.** Keep YTM home; do not adopt seeded search. |
| Home refresh | Pull-to-refresh = shimmer + full refetch with *new random seeds* (content reshuffles every pull); 7-request counter stops the spinner; reconnect auto-refetches only if a section is empty; offline = prefs cache. | SWR: stale instantly, background refresh inside TTL windows; offline = cached/empty, never error. | Ours better; one borrow: pull-to-refresh as force-revalidate-once (skip fresh window). |
| Personalized recommendations | Seed = latest history/favourite → suggestions API → search fallbacks. Strong repetition guards: exclude seed/current/queue/last-30 history/100-id session cache; dedupe by normalized `title\|artist` (kills remasters). | None yet ("Listen again" pending; `play_history` + liked now exist from B5). | **Borrow the logic** as a backend `Recommended` shelf (see §5). |
| Search-as-you-type | **300 ms debounce**; chips All/Songs/Albums/Playlists/Artists; stale responses dropped via `query != currentQuery` guard (no request cancellation); per-query SharedPrefs cache, no TTL/eviction; empty query → history panel. | Backend already stronger: 4-group parallel search, suggestions, local FTS fallback, 0 ms prefix cache, network-wins tests. UI contract deferred to M7 (notes say 80 ms debounce). | Adopt their UX contract at M7 with our storage: 300 ms debounce, chips, generation stale-guard, TTL'd per-query cache. |
| Error handling | OkHttp 15 s/25 s timeouts, no retry; `onPlayerError` toasts only. Premature-ended guard (ignore auto-skip if position ≪ duration) is good. | Classified `AppError`, refresh-on-403 ×2, bounded probes, health check. | Ours is stronger; borrow only the premature-ended guard idea + http→https media upgrade. |

## 4. The open discussion: JioSaavn as first-priority source?

Current infi-G chain: `cache → WEB_REMIX → ANDROID_VR → yt-dlp`.
Proposal under discussion: **JioSaavn first, InnerTube second,
yt-dlp last** — motivated by (a) 320 kbps direct CDN streams with no
decipher/expiry fragility, (b) a claimed lossless tier usable for
both streaming and downloads, (c) one API for search+stream+lyrics.

Evidence gathered for this discussion:

- **Lossless is not real today.** Their endpoint 404s on their own
  worker (probed above); the app silently falls back to 320 kbps.
  The verified ceiling is **320 kbps AAC**, same tier InnerTube
  already gives us without a third party. A lossless option must be
  *proven* (endpoint + actual FLAC bit-depth/sample-rate on probe)
  before it justifies sequencing.
- **Catalogue fit is partial.** JioSaavn is a licensed Indian-music
  catalogue. Probe: searching a western evergreen returned cover
  versions (8-Bit Arcade, The Piano Guys) as top hits. Arbitrary
  YouTube content (live videos, remixes, uploads without a Saavn
  song entry) has no Saavn counterpart. No ISRC is exposed, so
  match confidence must come from fuzzy gates (title ≥0.85, artist
  ≥0.70, duration ≤3 s — the metadata-chain thresholds) or stricter
  for first-position use; covers/remasters are the false-match risk.
- **Stability cuts both ways.** Saavn CDN URLs don't expire like
  googlevideo's — genuinely more stable per-stream. But the
  *endpoint* is an unofficial API behind a third-party worker
  (Melodify's). Direct `api.php` + in-tree DES decrypt of
  `encrypted_media_url` removes the worker dependency at the cost
  of implementing DES (no crate allowed; ~150 lines + RFC vectors,
  same pattern as our in-tree MD5 for Subsonic).
- **Downloads parity:** their ladder feeds B6.1 unchanged — a
  downloaded 320 kbps AAC is the same file whichever source resolved
  it. Lossless downloads inherit the same “unproven” caveat.

**Implementer's recommendation:** Option A with guards — JioSaavn
**first-when-confidently-matched** (strict fuzzy gates, stricter
duration for first position), InnerTube and yt-dlp untouched behind
it, base URL configurable (`INFI_G_JIOSAAVN_BASE`, default theirs),
a settings kill-switch, and a health-check line. Never remove
InnerTube: it remains the long-tail catalogue. If the senior prefers
conservatism, Option B (Saavn last, after yt-dlp) still captures the
stability win for catalogue tracks YouTube-botches, at lower
false-match risk.

Options for the senior:
- **A. Saavn first-when-matched** (above). Best stability/quality
  where catalogue matches; needs strict gates + worker/DES call.
- **B. Saavn last fallback** (after yt-dlp). Minimal risk; least benefit.
- **C. Status quo** (no Saavn). InnerTube breakage risk stays as-is.

Questions needing a ruling: chain position (A/B/C); worker-base
dependency vs mandated direct-API+DES; match strictness for
first-position; quality mapping (tier → 320/160/96); whether a
lossless probe spike is wanted before any sequencing decision.

## 5. Borrow list (everything else)

**Adopt (patterns, small):**
1. Search UX contract for M7: 300 ms debounce, category chips,
   generation stale-guard, TTL'd per-query cache (our caches already
   TTL — keep that part ours).
2. Recommendation shelf logic: history/favourite seed → suggestions →
   exclusion set (seed/current/queue/history-30/session-100) +
   normalized `title|artist` dedupe. New small backend module;
   `play_history` from B5 is the input. Lands as a browse shelf.
3. http→https upgrade for media URLs at resolve-validation time.
4. Premature-ended guard shape (position ≪ duration ⇒ don't auto-skip).
5. Pull-to-refresh = force-revalidate browse once.

**Adapt (needs own implementation, MIT notice if code is copied):**
6. JioSaavn source client (see §4) — search + song-detail parsers,
   quality ladder pick, `saavn:<id>` namespace, health line.
7. Saavn plain-lyrics provider candidate (their `hasLyrics`/lyrics
   endpoints) — only if LRCLIB-chain coverage gaps justify it.
8. Download format choice: add OGG/Vorbis option to B6.1's ladder
   (ffmpeg CLI already supports it; their `-strict -2` is obsolete).

**Do not adopt:**
9. Random-seed home + no-TTL SharedPreferences caches (ours superior).
10. Toast-only playback errors (ours superior: classified + refresh).
11. Android-only pieces: ExoPlayer/Media3, FFmpegKit, jaudiotagger,
    Room, worker-as-hard-dependency for home/search.

## 6. Suggested phasing if approved

- **P0** (this doc + `API_DECISIONS.md` research record; lossless
  endpoint spike: find/prove a working hi-res route or record it dead).
- **P1** Saavn source behind the existing `StreamSource` trait, not
  yet in the default chain; scripted tests; health-check line.
- **P2** Chain flip per the senior's A/B ruling, with match gates,
  kill-switch setting, and live-probe evidence (10 tracks incl.
  western catalogue + a known cover-collision case).
- **P3** Search-contract + recommendation shelf (independent of P1/P2).

## Appendix — evidence base

- Melodify files studied at `3241c84`: `network/ApiManager.kt`
  (worker base, direct+fallback search, playlist direct→worker,
  lossless POST), `utils/MusicPlayerManager.kt` (resolution chain,
  `getDownloadUrl`, cache datasource, premature-ended guard, error
  toast), `utils/TrackDownloader.kt` (formats, FFmpegKit, tagger,
  LRCLIB embed), `utils/RecommendationManager.kt` (seed/exclusion/
  dedupe/personalized home), `activities/MainActivity.kt` (seeded
  home, pull-refresh, prefs caching), `activities/SearchActivity.kt`
  (300 ms debounce, chips, stale guard, prefs search cache),
  `network/utility/RequestNetworkController.kt` (OkHttp timeouts,
  no retry), `lrclib/…/LrcLib.kt` (same LRCLIB `/api/search` we use),
  `gradle/libs.versions.toml` (media3 1.9.3, ffmpeg-kit 8.1.9).
- Live probes 2026-12-14: worker search 200 (320 kbps ladder on
  `aac.saavncdn.com`); direct `api.php` search 200
  (`encrypted_media_url` present, no ISRC); worker song detail 200
  (no ISRC); `POST /lossless/stream-url` **404** on their worker;
  `saavn.dev` DNS unresolved from this machine.
- infi-G counterparts: `streaming/resolve.rs` (chain + classification),
  `streaming/browse.rs` (SWR shelves), `streaming/search_service.rs`
  (4-group search + FTS + prefix cache), `playback/engine.rs`
  (refresh-on-403, events), `playback/queue.rs`, `downloads/`,
  `lyrics/providers.rs` (provider trait pattern to reuse).
