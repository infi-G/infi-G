# infi-G — UI/UX specification

Status: **vision/spec written 2026-12-15 (owner-directed), before any
UI code.** Implementation order is governed by the roadmap: U1 stack
spike first (binding choice), then M7.1 → M7.9. This document is the
target the spike and M7 builds are judged against. It consolidates
what the backend already provides (B1–B7, frozen facade) with the
interaction patterns studied from Riff and Melodify
(`docs/melodify borrow list.md`, `docs/riff borrow list.md`) — adopted,
adapted, or explicitly rejected there.

## 1. Principles

1. **Windows-first desktop shell**, Compose Multiplatform (pending U1
   spike confirmation), Rust core behind the frozen facade. No UI
   logic in the core; the core owns policy (quality, chains,
   thresholds), the UI renders and asks.
2. **Guest mode is the product.** Everything works logged-out and
   offline-capable: library, playlists, liked, history, downloads.
   Login/imports/scrobbling are additive.
3. **Music first, chrome second.** Album art is the visual
   foundation: surfaces tint from extracted artwork colours (the
   frozen `QualityConfig` image-size policy drives which artwork
   rendition is requested: 250/500/1000 px).
4. **Honest states.** Loading shows shimmer/skeletons, never spinners
   on empty screens. Offline answers are labelled ("Local library"),
   stale cache is invisible to the user but never silently presented
   as fresh network data. Errors use the core's classification:
   transient → calm "Retrying…/buffering", permanent → plain message,
   nothing → empty state with a face-saving action.
5. **Keyboard-first power path.** Every primary action reachable
   without a mouse; media keys and SMTC/taskbar controls always live.
6. **Privacy by posture.** No telemetry. Scrobbling off by default;
   online lookups (lyrics/metadata/sources) individually switchable
   in Settings. Tokens are entered by the user, masked, never logged.

## 2. App shell

- Custom title bar (drag region, window controls, search field
  centred/right — see §4) per roadmap M7.8.
- Left navigation rail: **Home, Search, Library, Downloads** (+
  Settings gear at the bottom). Collapses to icons; labels at
  expanded width. Mini-player docked above the rail bottom on
  narrow widths.
- **Mini player** (always visible when a track is loaded): artwork
  thumb, title/artist, prev/play-pause/next, progress hairline,
  queue + expand buttons, volume slider.
- **Now Playing takeover**: full-window view (click mini-player or
  artwork) with artwork-blurred glass background, big artwork card,
  transport cluster, and the side actions in §5. Back returns to
  previous screen with scroll/state preserved.
- System tray icon with play/pause/next/quit; taskbar (SMTC)
  metadata + transport; media keys bound globally in-app.

## 3. Home

Composition top-to-bottom (all shelves horizontal-scroll rows unless
noted):

1. **Greeting header** — time-aware greeting + date, search shortcut.
2. **Listen again** — first shelf *only when play history exists*
   (backend: local shelf injected from `play_history`, newest per
   track). This is personal, local, and works offline.
3. **Editorial shelves from YouTube Music browse** — the real
   `FEmusic_home` shelves (Made for You, New releases, charts
   previews…), 9 shelves measured live. Region follows the stored
   setting, else system locale for that request only.
4. **Charts shelf** and **Moods & genres grid** as their own
   destinations/sections (backend kinds already exist).
5. **Recommended shelf** — future backend (seed + exclusions +
   dedupe logic designed in the borrow lists); placeholder styling
   identical to other shelves when it lands. Not faked before then.

Behaviour: stale-while-revalidate underneath (instant paint from
`browse_cache`, background refresh; home fresh 15 min / usable 7 d).
Manual refresh (button or Ctrl+R) = force-revalidate once, skipping
the fresh window. Offline: cached shelves with a subtle "Offline"
chip; with no cache, Listen-again (local) still shows. Shimmer
skeletons mirror shelf shapes while first-loading.

## 4. Search

- Field in the title bar (Ctrl+K / Ctrl+F focuses). **300 ms
  debounce** after the last keystroke (adopted; replaces the earlier
  80 ms pencil note — our backend fan-out is four network calls).
- **Empty field → history panel** (Riff pattern): recent tracks
  (playable directly), artists (open profile), queries (re-run),
  each with thumbnail; Clear-all; filtered live by typed prefix.
  Stored locally only.
- **First paint (0–2 ms):** local FTS results labelled "In your
  library" while the network answer is in flight.
- **Results, sectioned** (our backend is sectioned; Riff's flat list
  was not copied): Top result strip (best single match), Songs,
  Albums, Artists, Playlists. Chips on top: **All / Songs / Albums /
  Artists / Playlists** — All is the composite; switching chips
  re-slices already-fetched data where possible.
- **Stale guard:** generation counter per query; late responses for
  superseded queries are dropped, never rendered.
- Fallback transparency: when the answer came from general YouTube
  search or iTunes hydration, sections carry a small source note
  ("More results from YouTube"); local-library answers keep the
  "In your library" label. The preserved network error still shows
  when everything failed and the library is empty.
- Pagination: infinite scroll via continuation tokens (songs);
  album/artist/playlist pages likewise. End-of-list is quiet, not
  an error.
- Row anatomy: artwork (rounded, size by tier), title, artist •
  album, duration, explicit badge, downloaded/cached indicator
  (from the download/cache state), context actions on hover/right-
  click: Play next, Add to queue, Add to playlist, Like, Download,
  Go to artist/album.
- Typing a supported link (YouTube/Spotify/Apple/Deezer/SoundCloud/
  Yandex) offers **Import link** instead of text search.

## 5. Now Playing + presets

- Artwork card with dynamic colour extraction (palette from the
  500 px rendition), glass transport cluster, scrubber with
  buffered/spool indicator (progressive download edge — honest
  buffering, not fake), time labels (current / duration, tap to
  toggle remaining).
- Transport: shuffle (toggle), previous (3 s rule visible in
  behaviour: <3 s goes back, ≥3 s restarts), play/pause, next,
  repeat cycle (off → all → one) with state icons matching core
  semantics exactly.
- Side actions row: **Lyrics**, **Queue**, **Presets**, **Download**,
  **Like**, overflow (Go to artist/album, Add to playlist, Copy link).
- **Presets sheet** (replaces Riff's panel, values identical):
  Default · Speed up (orig pitch) · Speed up · Slowed + reverb ·
  Nightcore · Distortion — one-tap rows with the active preset
  highlighted; below, advanced sliders (speed, pitch, reverb, echo,
  distortion, volume) stored as `AudioSettings`. Changing preset
  mid-track applies from the next audio block (documented tiny gap).
  The sheet footer shows current source quality (client + format +
  bitrate when known) so "better audio" claims are inspectable.

## 6. Lyrics view

- Full-screen takeover from Now Playing (or queue row action).
- Line-level default; **word-level karaoke highlight** when the
  winning lyrics carry word timing; syllable-level if present.
  Auto-scroll with manual scroll pause (resume button appears).
- Explicit-content masking stays the backend's job (explicit flag
  already carried); UI renders what it receives.
- States: instrumental (shown as such, never fake lines), no-lyrics
  (calm empty state + "Try another source" if a runner-up exists —
  backend returns winner + runner-up), custom local `.lrc` override
  (badge "Your lyrics file").
- Attribution line at the end (required for Unison-sourced lyrics:
  provider + submitter credit) and a small source label (provider
  name) — never a full URL.

## 7. Queue

- Right-side panel over Now Playing (or Library tab): ordered list
  with current-track highlight, drag-to-reorder *(backend gap:
  queue reorder/remove API — see §11)*, remove per row, clear all.
- Shuffle/repeat toggles mirror Now Playing state (single source of
  truth in core). "Play next" insertions land after current.
- Queue persists across restarts (backend snapshot) — opening the
  app restores the exact queue/order/cursor; empty-state copy
  explains that.

## 8. Library

Tabs/sections, all guest-mode:
- **Playlists**: local playlists first, then imported (badged by
  source: Spotify/YouTube/Apple/Subsonic/Jellyfin/Deezer/Yandex/
  SoundCloud by import path), Liked Songs pinned at top. Create/
  rename/delete, add via context menus everywhere, artwork from
  first track or stored cover.
- **Liked Songs**: ordered list, unlike inline.
- **History**: recent plays grouped by day, from `play_history`;
  clear-history action.
- **Downloads**: job list from §9.
- **Artists / Albums**: derived from the local index (grouped local
  tracks), artwork-forward grids; empty states teach the path
  ("Play something and it will live here").

## 9. Downloads

- Per-track Download action opens a small sheet: format
  (M4A / MP3 / FLAC / Opus / OGG), destination (settings default or
  per-download), explicit note when cover embedding applies
  (all but Opus/Ogg).
- Downloads screen: active jobs with progress (backend progress
  events are a gap — §11), completed files with
  play/reveal/delete, failed jobs with the *reason* from the job row
  and Retry. Downloads never block playback; a failed job never
  touches the library.

## 10. Settings

Grouped sections, persisted via the typed settings model:
- **Playback**: audio quality tier + overrides (existing
  `QualityConfig` surface), default volume.
- **Online**: Lyrics lookups on/off, Metadata on/off, provider
  toggles matching backend gates (SoundCloud source, IOS client,
  JioSaavn incl. first/last position note) — each with one-line
  effect text; changes apply without restart where the backend
  supports it, else "restart to apply" stated honestly.
- **Scrobbling**: ListenBrainz only — token field (masked, paste
  from listenbrainz.org profile), enable toggle (default off),
  "Send test listen" button, pending-count display. Last.fm is not
  offered (rejected by senior decision).
- **Downloads**: format default, folder picker.
- **Appearance**: follow-artwork tint on/off, theme, reduce-motion
  (maps to `AnimationLevel`), density.
- **Data & diagnostics**: log export (ZIP button → file picker),
  crash reports list (from the crash model files), resolver health
  summary (per-source ok/fail from the daily check, read-only),
  cache sizes + clear, library backup export/import (JSON —
  Riff/Melodify both ship this; ours is a follow-up backend item).
- **About**: version, licences (incl. MIT notices for borrowed-code
  components and the Unison attribution text), third-party credits.

## 11. Backend gaps this UI needs (tracked, not blocking the spike)

1. Queue reorder/remove API (`playback::queue` additions; freeze
   exception to file with senior).
2. Download progress + cancel events (job row → event stream).
3. Provider toggles: env gates → persisted settings plumbing.
4. Library backup export/import (JSON) — both studied apps ship it.
5. Recommended shelf backend (seed/exclusions/dedupe designed in
   the borrow lists).
6. Metadata-aware resolve (title/artist into sources) — makes
   JioSaavn-first effective for YouTube ids (debt 33).

## 12. States, accessibility, motion

- Every async surface has loading (shimmer), empty, offline and
  error variants designed *before* build; error copy comes from the
  classified core error (transient vs permanent tone differs).
- Focus rings visible everywhere; full keyboard path:
  Ctrl+K search, Space play/pause (when not typing), ←/→ seek,
  ↑/↓ volume, Ctrl+↑/↓ next/prev, L lyrics, Q queue, P presets,
  Esc back/close.
- Respect `AnimationLevel` (Instant = no animated transitions),
  text contrast over artwork checked against the extracted palette
  (scrim ensures ≥4.5:1 for primary text), font scaling follows OS.
