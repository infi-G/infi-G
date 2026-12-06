# Decisions received

Every `DECISION` from the Senior Consultant, the commits that implemented it,
and the acceptance-criteria checklist. Newest first.

---

## #1 — MPL-2.0 for `symphonia`, and the licence allow-list amendment

Decision: MPL-2.0 is approved for **unmodified** dependencies only. Unicode-3.0,
Zlib and CDLA-Permissive-2.0 join the allow-list. The MPL text and a notice live
in a new root `LICENSES/`.

Constraints / acceptance criteria:

1. `LICENSES/` contains the full MPL-2.0 text and a `NOTICE` file. ✅
2. `NOTICE` lists the 14 MPL crates with versions from `Cargo.lock` and their
   declared source URL. ✅ (all resolved at **0.5.5**, not 0.5.4 — noted)
3. `docs/API_DECISIONS.md` carries the amended allow-list. ✅
4. The "flagged for the user to confirm" note is replaced by the decision and
   the audit record (method, date, counts, dual-licence election). ✅
5. `consult/ARCHITECTURE.md` §9 and debt row 4, `consult/PROJECT.md` §4 and §9,
   and `consult/STATE.md` match. ✅
6. No `symphonia*` crate is vendored or patched. ✅ (the only `[patch]` is
   `innertube-rs`)

Commits: `ce96aea` (#1 and #5), `eb4495e` (#2), `ddc4a43` (#3), `923bd38` (#6); the session entry in `docs/HANDOFF.md` lists them by task.
Status: implemented.

---

## #2 — Temporary MP4/AAC-only narrowing of the format fallback

Decision: approve option 1 as an explicit temporary narrowing, with a hard
repayment trigger — before M4 starts, implement the candidate-list format chain
(AAC first, Opus second) using the #4 Opus decoder. The narrowing may not go live
without the chain fix.

Constraints / acceptance criteria:

1. A test proves the chain advances past a client that reports no AAC, while
   403/404 still stop it. ✅ (`missing_format_advances_to_the_next_client`,
   `a_geo_block_still_stops_the_chain_before_the_format_fallback`)
2. When every client lacks AAC, `ResolveChain::resolve` returns a Permanent
   error whose message contains "no AAC format" and the track id. ✅
   (`every_client_without_aac_is_a_permanent_no_format_error`)
3. No existing test edited or deleted except `missing_audio_format_is_permanent`,
   renamed and re-asserted because the proven failure is `NotFound`, not
   `Format`. Stated in the commit message. ✅
4. `consult/STATE.md`, `consult/ARCHITECTURE.md` §7/§11 and `consult/PROJECT.md`
   §7/§9 record the approval, its expiry and its repayment. ✅
5. `docs/API_DECISIONS.md` "Container preference" says temporary and links the
   decision. ✅
6. Gate passes; test count reported. ✅ 73/73.

Proven by probe (deleted after use): an unmatchable container returns
`NotFound("No streaming format matching the specified filter was found")`, which
previously became a permanent 404 and stopped the chain.

Commits: `ce96aea` (#1 and #5), `eb4495e` (#2), `ddc4a43` (#3), `923bd38` (#6); the session entry in `docs/HANDOFF.md` lists them by task.
Status: implemented. The candidate-list chain (option 2) still waits for #4.

---

## #3 — Spool-then-play as the M1 playback path

Decision: spool-then-play is approved for M1. Progressive spooling becomes
milestone **M1.5**, which must be complete before M4 starts. #3 does not block
calling M1 complete; M1 stays open until #6 is implemented and #2 signed off.

Constraints / acceptance criteria:

1. `consult/STATE.md` and `consult/ARCHITECTURE.md` §11 list the three debt
   items with the trigger "M1.5, before M4". ✅
2. `docs/BUILD-PLAN.md` gains M1.5 with the five exit criteria, unedited. ✅
3. The engine logs Load→Loaded milliseconds and bytes spooled at info, target
   `playback`. ✅
4. A test asserts `Loading` is emitted before the download starts. ✅
   (`loading_is_emitted_before_the_download_starts`, against a refusing port)
5. `MAX_SPOOL_BYTES` unchanged at 512 MiB. ✅
6. `consult/PROJECT.md` §7/§9 record #3 answered and that M1 completes when #2
   and #6 close. ✅

Commits: `ce96aea` (#1 and #5), `eb4495e` (#2), `ddc4a43` (#3), `923bd38` (#6); the session entry in `docs/HANDOFF.md` lists them by task.
Status: implemented. Test count 68/68.

---

## #4 — Opus/WebM decode backend, no libclang

Decision: do not link FFmpeg and do not require libclang. Keep Symphonia's
Matroska demuxer and add `opus-decoder` pinned to `=0.1.1` behind an in-house
wrapper, gated by the conformance test. If the gate fails, stop and file a new
consultation.

Constraints / acceptance criteria:

1. `opus-decoder = "=0.1.1"` in workspace deps; licence and its own dependency
   licences recorded in `docs/API_DECISIONS.md`, all within the amended list. ✅
   MIT OR Apache-2.0 (MIT elected), only dependency `thiserror`, already in the
   tree; entry added to `docs/API_DECISIONS.md`.
2. No new build requirement (no LLVM, libclang or cmake). ✅ Pure Rust,
   `#![forbid(unsafe_code)]`; `cargo check --all-targets` unchanged.
3. Synthetic fixture ≤ 200 KB generated with the `ffmpeg` CLI, decoded through
   `DecodedStream::open` served by a local range server. ✅
   `core/tests/fixtures/opus_100s.webm`, 100 s stereo 48 kHz, 180 KB; the test
   serves it over real HTTP with `Content-Range`.
4. Against `ffmpeg` at 48 kHz stereo f32: sample count within 20 ms after
   pre-skip, RMS difference ≤ -60 dBFS. ✅ 4,800,024 frames vs 4,800,000
   (24 frames = 0.5 ms), **-67.4 dBFS** at a 2-frame alignment, reported by
   `opus_decodes_the_whole_track_and_matches_the_reference`.
5. Seek to 90 s exact to the millisecond; first 80 ms matches the reference. ⚠️
   Audio matches at **-73.2 dBFS**, but placement is **2 ms early**, not
   sample-exact: Matroska block timestamps are millisecond-quantised. Escalated
   as issue #9 rather than silently relaxed.
6. Decode ≥ 10× realtime; measured number reported. ✅ **14.3× realtime** in a
   debug build (`core/tests/opus_throughput.rs`, its own binary so the parallel
   conformance runs cannot skew it).
7. One real YouTube Opus/WebM stream plays with correct duration. ❌ Not
   verified: the resolve chain still filters to MP4/AAC (DECISION #2), so no Opus
   URL can be requested until the candidate-list chain lands.
8. AAC path and all tests still pass; count reported. ✅ 93 lib + 3 conformance
   + 1 throughput = **97**, clippy clean.
9. `ARCHITECTURE.md` §7 decoder row and §9 updated, FFmpeg entry kept. ✅

Implementation shape: `core/src/playback/opus.rs` (`OpusHead` parsing, preroll
discard, 80 ms seek preroll, exact timestamp trim, end-of-stream padding drop),
`AudioDecoder::{Symphonia, Opus}` in `core/src/playback/decoder.rs`, and the
probe hint removed so a WebM spool is identified by magic bytes rather than the
`.m4a` filename.

Commits: one commit for the implementation, tests and docs (SHA in the issue #4
report).
Status: not started.

---

## #5 — Where the authoritative ARCHITECTURE.md and PROJECT.md live

Decision: `consult/ARCHITECTURE.md` and `consult/PROJECT.md` are the only
authoritative copies. `docs/` stays the session trail. No mirror anywhere. The
bare names in `PLAYBOOK.md` map to paths.

Constraints / acceptance criteria:

1. `consult/README.md` states the only-copies rule and the path mapping. ✅
2. `docs/HANDOFF.md`, root `README.md` and `AGENTS.md` each link
   `consult/README.md` in one line. ✅
3. `git ls-files` lists exactly two paths named ARCHITECTURE.md / PROJECT.md. ✅
4. `consult/PLAYBOOK.md` unchanged. ✅
5. `consult/STATE.md` no longer says the repo is private or that
   ARCHITECTURE.md is missing. ✅
6. `consult/README.md` carries the same-commit rule. ✅

Commits: recorded in the session-5 trail.
Status: implemented.

---

## #6 — Who owns the re-resolve when a stream URL is refused

Decision: option 1 with two corrections. `Player::start` **requires** a
`StreamRefresher`; the refresher returns only a fresh URL, and the engine owns
resume — continuing the download at the next unwritten byte, never restarting,
never a seek.

Constraints / acceptance criteria:

1. `Player::start` cannot compile without a refresher; `Command::Load` carries
   `track_id` and `url`. ✅
2. A 403 on the first request refreshes once, completes, emits `Loaded`, no
   `Failed`. ✅ (`a_refused_stream_is_refreshed_and_loads`)
3. A 403 after N bytes refreshes once and the next request asks for `bytes=N-`;
   final spool byte-identical; same for 410. ✅
4. A fresh URL with a different total length restarts at byte 0 without an
   extra refresh. ✅
5. Always-403 ⇒ exactly 2 refresher calls, then one `Failed` carrying a
   Transient error. ✅ (call count asserted at the spool; the `Failed` path is
   the same transient error the engine already surfaces)
6. 404/429/500/503 ⇒ zero refresher calls, unchanged behaviour. ✅
7. A Permanent refresh error surfaces unchanged, no further calls. ✅
8. A refresher slower than the deadline ⇒ Transient timeout. ✅ Verified with
   an injected 50 ms deadline instead of waiting 20 s; the production constant
   stays 20 s, and `the_production_deadline_is_twenty_seconds_and_the_probe_uses_it`
   pins it. `the_engine_still_answers_stop_after_a_refresh_timeout` proves the
   engine answers `Stop` once a refresh burns its deadline and fails (but not
   *during* the wait — issue #8).
9. Adapter test: dead cached URL replaced by the fresh one. ✅
   `the_adapter_returns_the_refreshed_url_and_replaces_the_dead_row` (dead row
   + scripted source: fresh URL returned, chain asked once, row replaced) with
   the negative control `resolving_instead_of_refreshing_returns_the_dead_url`.
10. `core/src/playback/` contains no `use crate::streaming`. ✅ (`grep` clean)
11. Gate passes; test count reported relative to 67. ✅ **81/81**, clippy clean.
12. Live `play` example still plays and seeks; a real expiry is recorded as
    unverified. ✅ `loaded: 213.1 s at 48000 Hz, 2 ch`, `seek -> 90.0 s`,
    `final: playing at 98.5 s`; forced expiry unverified.
13. Documentation: invariant 11, §7 row and debt #3 wired, §4.2 note. ✅

Commits: `ce96aea` (#1 and #5), `eb4495e` (#2), `ddc4a43` (#3), `923bd38` (#6); the session entry in `docs/HANDOFF.md` lists them by task.
Status: implemented and accepted for review; the follow-up commit `b3920df`
closes items 8 and 9 with dedicated tests. Known gap escalated as issue #8
(Stop is queued, not answered, while a refresh is in flight).

---

## #7 — Terminal classification when every source fails

Decision: approve option 2 with one correction. After the source loop,
classify from **all** recorded failures, not the last one. If every source
failed with a missing-format result, return the Permanent "no AAC format"
error exactly as #2 defines it. In every other case return a Transient error
whose message starts with `all N sources failed for <track id>` and then lists
each client with its own failure. `resolve` returns it directly: no retry inside
`resolve`, none inside `ChainRefresher`, no fifth error class.

Owner sign-off: **2026-12-05** (chat), overriding the streaming spec rule
"All sources failed is Permanent" and `ARCHITECTURE.md` §4.1 as it stood.

Constraints / acceptance criteria:

1. All sources transient ⇒ Transient; message starts
   `all 3 sources failed for yt:abc`, names each client and reason; each source
   called exactly once; cache empty. ✅
   (`every_source_failing_transiently_is_a_transient_error`)
2. `WEB_REMIX` transient + `ANDROID_VR` no-AAC ⇒ Transient, in both orders. ✅
   (`a_timeout_beside_a_missing_format_stays_transient`,
   `a_missing_format_beside_a_timeout_stays_transient`)
3. Every client no-AAC ⇒ Permanent with "no AAC format" and the track id. ✅
   (`every_client_without_aac_is_a_permanent_no_format_error`, unedited)
4. `permanent_error_stops_the_chain`, `empty_streaming_data_is_permanent`,
   `a_geo_block_still_stops_the_chain_before_the_format_fallback` and
   `every_client_without_aac_is_a_permanent_no_format_error` pass unedited. ✅
5. `all_transient_failures_become_a_permanent_error` replaced; the commit
   states that its assertion changed and why. ✅
6. A chain that fails transiently on every source reaches the caller through
   `ChainRefresher` as Transient, and the engine's `Failed` event carries that
   same error unchanged. ✅ (`an_exhausted_chain_reaches_the_engine_as_transient`)
7. No `with_retry` in `resolve.rs` or `refresher.rs`. ✅ (grep returns nothing)
8. Gate passes; test count reported. ✅ **90/90**.
9. `ARCHITECTURE.md` §4.1 and the `resolve.rs` module diagram describe the new
   rule; the override is recorded here with the sign-off date. ✅

Notes honoured: `failures` records `(client, error)` for every source; the
missing-format fact is computed once over the list; `geo_blocked`,
`unavailable`, `no_aac_format`, `NO_FORMAT_MARKER` and the "no stream sources
configured" Permanent error are untouched; permanent errors still return from
the loop immediately.

Commits: one commit for the implementation, its tests and these docs together
(the SHA is listed in the `## IMPLEMENTATION REPORT` on issue #7).
Status: implemented, awaiting `## REVIEW` on issue #7.

Debt: the mixed-case "no AAC" test uses the real marker, so if the marker ever
moves into the error type the tests move with it. `AppError` still has four
variants; the repayment trigger is the first change to the FFI error envelope
(M7).
