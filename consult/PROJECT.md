# INFI-G — Project Definition

Companion to `consult/ARCHITECTURE.md`. This file says **what** the product is
and what counts as done; the architecture file says **how** it is built.

Status: 2026-12-08 (session 18). Windows desktop first; no UI layer yet.

---

## 1. What it is

A free, open-source music player. Rust core, Compose Multiplatform UI, MIT
licence, no GPL/AGPL code. Playback and library work without an account;
signing in adds playlist import and scrobbling.

Working names: repository `infi-G/infi-G`, display name **Infi-G**, identifier
`infi-G` (crate, log file `infi-g.log`).

## 2. Who it is for

- People who want a fast, local-first player for YouTube Music content without
  a browser tab.
- People with an existing library scattered across Spotify / YTM / Apple /
  Tidal / Subsonic / Jellyfin who want one place to keep it.
- Low-end machines: the quality tiers exist so a 4 GB laptop still gets a
  60 fps UI.

## 3. Non-goals

- No server, no accounts of our own, no telemetry.
- No audio streaming service; we resolve and play, we do not host.
- No social features, no recommendations beyond the platform's own home feed.
- No DRM circumvention; unavailable or region-blocked tracks are reported, not
  worked around.

## 4. Constraints

| Constraint | Meaning |
| --- | --- |
| Licence | MIT project; MIT/Apache/ISC/BSD-2/BSD-3/Unlicense/Unicode-3.0/Zlib/CDLA-Permissive-2.0 dependencies; MPL-2.0 only unmodified with a notice; LGPL only dynamically with a notice; GPL/AGPL study-only |
| Local-first | SQLite on disk, caches with explicit TTL, nothing leaves the machine except API calls the feature needs |
| Guest mode | 100 % functional without login |
| Platforms | Windows first, Android second (no Android SDK on the build machine today) |
| UI budgets | 60 fps, 8 dp grid, 300 ms standard transition, Reduce Motion honoured |
| Degradation | every failure path must leave the user somewhere usable |

## 5. Scope by milestone

| Milestone | Contents | State |
| --- | --- | --- |
| M0 | workspace, error model, quality tiers, logging, database schema | done |
| M1 | resolve chain + cache, Windows playback engine, position/duration events | complete (see §7) |
| M2 | search: suggestions, 80 ms debounce, parallel search, local FTS fallback | **backend half built**: suggestion endpoint, four-group parallel search with pagination, the local FTS query and its wiring through `SearchService` (fallback, first paint, prefix cache) are done (`41c0358`, `b74ab04`, `3def7d6`); UI-side debounce, cancellation and play-from-dropdown moved to M7 |
| M3 | home feed: `browse("FEmusic_home")`, charts, moods/genres, paging | not started |
| M4 | library, playlists, queue state machine, import from other services | queue state machine done; library and playlists not started |
| M5 | lyrics chain and metadata chain, line/word-level rendering, caching | not started |
| M6 | downloads (FFmpeg CLI), scrobbling (ListenBrainz → Last.fm), settings | not started |
| M7 | Compose desktop shell: sidebar, mini player, now playing, WCO, tray | not started |
| M8 | Android: MediaSessionService, permissions, onboarding, deep links | blocked (no SDK) |

**Work order:** the backend track B1–B7 comes first (see
`docs/BUILD-PLAN.md`); UI implementation starts after B7, while design work
(brief, references, design system, mockups) may run in parallel.

## 6. Quality bars

- **Correct before fast.** A playback path that reports the right position and
  the right error beats one that starts 200 ms sooner.
- **Degrade, never dead-end.** Every network failure maps to a transient retry,
  a fallback source, or a calm empty state.
- **No silent state.** Playback state, position, duration and failure are
  observable from the UI without polling the engine internals.
- **The trail is the truth.** Every real failure is written to `docs/ERRORS.md`
  with its cause and fix; every dependency decision to
  `docs/API_DECISIONS.md`.

## 7. What "done" means right now (M1 and M1.5)

M1 and M1.5 are complete. B1 is complete: the format half is done (#16,
AAC-first) and the yt-dlp last-resort source is implemented (#15, optional and
user-installed).

Done:

- Resolve through `WEB_REMIX` → `ANDROID_VR`, cache for 4 h, permanent vs
  transient classification, exhausted chain classified from all failures (#7).
- Format-aware resolve (DECISION #16): every client is asked for MP4/AAC first;
  only when no client has AAC are the same clients asked for WebM/Opus, in
  client order, and the first Opus URL wins. AAC from any client beats Opus
  from any client; one stream is returned, so the cache schema and
  `StreamSource` carry no format tag.
- Play a resolved stream: progressive spool, decode, resample, output, pause,
  seek, volume; first audio ~1.4 s live on the measured link (M1.5).
- Position/duration events; `Ended` for queue advance.
- A 403/410 during playback refreshes through the mandatory `StreamRefresher`
  (DECISION #6): 403/410 only, at most two refreshes, resuming at the next
  unwritten byte. A real URL expiry cannot be forced, so the live path is
  unverified; synthetic 403/410 tests cover it.
- The optional yt-dlp last resort (DECISION #15): discovered from
  `INFI_G_YTDLP`, then `tools\yt-dlp.exe`, then `PATH`; never bundled,
  downloaded or updated. It runs as a short-lived child with no shell, a 15 s
  deadline (tree-killed), a 1 MiB stdout cap, and its URL is accepted only when
  it is `https` on `.googlevideo.com`. When absent, the chain and its source
  count are exactly `cache → WEB_REMIX → ANDROID_VR`.
- Opus/WebM decodes through `rusty-opus` 1.2.1 at 175–263× realtime, so the #4
  speed criterion passes (#12); the seek pre-roll is 320 ms.

Still owed:

- No UI, so nothing is verified through Compose.

## 8. Decisions already made (and where they live)

| Decision | Record |
| --- | --- |
| Windows first, Android second | `docs/API_DECISIONS.md` |
| `innertube-rs` 0.12.0, vendored with `.http1_only()` | `docs/API_DECISIONS.md`, `docs/ERRORS.md` E-005 |
| Pure-Rust decode (symphonia) for now, FFmpeg later | `docs/API_DECISIONS.md`, issues #1/#4 |
| cpal/WASAPI output, in-house resampling | `docs/API_DECISIONS.md`, E-008 |
| Spool to a temp file, decode from disk | `docs/API_DECISIONS.md`, E-009 |
| AAC/MP4 first, Opus/WebM second, one stream returned | DECISION #16, issue #2 |
| Opus via `rusty-opus` 1.2.1, no FFmpeg | `docs/API_DECISIONS.md`, DECISION #12 |

## 9. Open consultations

| Issue | Question | Blocking |
| --- | --- | --- |
| #1 | **Answered 2026-12-04:** MPL-2.0 approved for unmodified dependencies; allow-list extended; `LICENSES/` ships the text and notice | closed |
| #2 | **Answered 2026-12-04, repaid by #16:** the chain must not fail on "no AAC" from one client; the format-aware candidate list now asks AAC first and Opus second across the same clients | closed |
| #3 | **Answered 2026-12-04:** spool-then-play approved for M1; M1.5 (progressive spooling) due before M4 | closed; M1 waits on #2 and #6 |
| #4 | **Answered 2026-12-05, revised by #12:** pure-Rust Opus, no FFmpeg and no libclang. `rusty-opus` 1.2.1 replaced the vendored `opus-decoder`; the 10× gate now passes (262.9×/208.3×/175.1×). Awaiting `REVIEW: ACCEPTED` on #4 and #12 | format fallback repaid by #16; yt-dlp source repaid by #15 |
| #5 | **Answered 2026-12-05:** `consult/ARCHITECTURE.md` and `consult/PROJECT.md` are the only authoritative copies; `docs/` is the session trail | closed |
| #6 | **Answered 2026-12-05 and implemented:** the engine owns the refresh through a mandatory `StreamRefresher`; it returns a URL only, 403/410 only, cap 2 | closed |
| #7 | **Answered 2026-12-05 and implemented:** an exhausted chain is Transient unless every client lacked AAC; classified from all failures, no retry inside the chain | closed |
| #8 | **Answered and implemented (M1.5):** acquisition runs on a cancellable loader thread, so `Stop`/`Pause`/`Load` are answered within 250 ms | closed |
| #9–#11 | Closed as completed on 2026-12-07: seek placement within one packet accepted, the Opus panic retired by #12, commands during a load remembered | — |
| #12 | Implemented (`34222ea`, manifest fix `61619e7`); all conformance, probe, seek and hardening gates green | awaits `REVIEW: ACCEPTED` |
| #13 | Roadmap v1 recorded in `1c3cde8`: backend B1–B7 first, UI only after B7, parallel lyrics rule | awaits `REVIEW: ACCEPTED` |

**Work order (#13, owner-approved 2026-12-07):** Roadmap v1 is the plan of
record. The backend track B1–B7 runs in order; **UI implementation starts after B7**.
UI design work may run in parallel and needs no agent code.

## 10. How work is done

The Primary Developer playbook (`consult/PLAYBOOK.md`) governs process:

- Implementation details inside a clear requirement → decided and recorded.
- Requirements, scope, schemas, public APIs, dependencies, licence
  implications, and **any weakening of a fallback chain** → escalated as a
  `consultation-needed` issue, and work waits for a `DECISION`.
- Every session ends with commits, updated `docs/HANDOFF.md`, and a report of
  task → commits → fallback impact → tools used → next task.

## 11. Success criteria (product level)

1. A user can search, play, queue, and keep a library without logging in.
2. Playback survives an expired URL, a geo-blocked track, and a slow network
   without dead-ending.
3. The UI holds 60 fps on a Balanced-tier machine.
4. Every failure the user sees is reproducible from `errors.log` alone.
5. The application ships under MIT with a complete, honest dependency notice.
