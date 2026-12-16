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

Review corrections (2026-12-06): the report's section 6 said no existing test's
assertion was changed, which contradicted criterion 3 above; the one assertion
that changed is `missing_audio_format_is_permanent` → renamed and re-asserted as
`missing_format_advances_to_the_next_client`, and the GitHub report was edited to
say so. `consult/STATE.md` dated this approval 2026-12-05 in "Decisions already
taken"; it now says 2026-12-04 throughout, the date in the decision.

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

Review corrections (2026-12-06): the report's section 6 said no existing test's
assertion was changed, which contradicted criterion 3 above; the one assertion
that changed is `missing_audio_format_is_permanent` → renamed and re-asserted as
`missing_format_advances_to_the_next_client`, and the GitHub report was edited to
say so. `consult/STATE.md` dated this approval 2026-12-05 in "Decisions already
taken"; it now says 2026-12-04 throughout, the date in the decision.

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

Review corrections (2026-12-06): the report's section 6 said no existing test's
assertion was changed, which contradicted criterion 3 above; the one assertion
that changed is `missing_audio_format_is_permanent` → renamed and re-asserted as
`missing_format_advances_to_the_next_client`, and the GitHub report was edited to
say so. `consult/STATE.md` dated this approval 2026-12-05 in "Decisions already
taken"; it now says 2026-12-04 throughout, the date in the decision.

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
5. Seek to 90 s exact to the millisecond; first 80 ms matches the reference.
   ⚠️ **Amended by DECISION #9 (2026-12-06):** the *reported position* must be
   exact to the millisecond, and the *decoded audio placement* must be within
   one Opus packet (20 ms) of the target, with the first 80 ms matching the
   continuous decode within -60 dBFS at the measured shift. Measured on the
   synthetic fixture: **-73.2 dBFS**, placement **96 frames (2.00 ms) early** —
   inside the packet. `seek_lands_within_one_packet_at_four_targets` measures
   10.0, 45.5, 90.0 and 99.0 s.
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

Commits: `30c5996` (implementation, tests, docs) and `4560ede` (gate,
42 µs note).
Status: implemented. Criterion 7 is open: a real YouTube Opus stream panics the
decoder at 0.153 s, escalated as issue #10.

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

---

## #8 — Answering Stop, Pause and Load while a stream is being acquired

Ruling (2026-12-06, Two-Way Door): stream acquisition (spool, refresh, probe,
decoder construction) moves onto a cancellable loader thread, and the engine
thread never waits on the network. It is built as the **first item of M1.5**,
not before; until then the 20 s Stop window stays recorded as debt 3c.

Why: repairing only the refresh wait leaves the download itself blocking, and
makes the spool a state machine that M1.5's progressive spooling replaces.
Option 2 is the shape M1.5 needs anyway (a download thread feeding a decoder),
and one cancellation mechanism closes #8 and debt 2 together.

Documentation items (this commit, documentation only):

1. `docs/BUILD-PLAN.md` M1.5 gains the loader-thread item and the 250 ms
   Stop/Pause/Load item. ✅
2. `STATE.md` debt 3c and `ARCHITECTURE.md` §11 name the trigger "M1.5 (loader
   thread), before M4" and link this decision. ✅ (STATE 3c, §11 row 12)
3. `ARCHITECTURE.md` §2 thread table gains a `loader` row marked "planned,
   M1.5"; invariants 5 and 9 are unchanged. ✅
4. `the_engine_still_answers_stop_after_a_refresh_timeout` keeps its name and
   says it proves Stop after the deadline only. ✅

Items for M1.5 (copied into the M1.5 report when it lands): Stop, Pause and Load
answered within 250 ms during a refresh wait; the stale-result test; the leak
test; the 20 s deadline, two-refresh cap and 403/410-only rule keep their tests
unedited.

Status: implemented. The loader thread landed with the M1.5 items: `loader.rs`
(spool, refresh, probe and decoder construction off the engine thread, one
generation-tagged answer, one cancellation flag), the stale-load test, the
cancellation test (`core/tests/loader_cancel.rs`, its own process so the spool
count is meaningful), Stop answered within 250 ms during a refresh wait, and a
compile-time `DecodedStream: Send` assertion instead of `unsafe impl Send`. The
20 s deadline, two-refresh cap and 403/410-only tests are unedited. Progressive
spooling (first audio within 2 s) is the remaining M1.5 item and is not part of
this decision.

Live verification (2026-12-06, deepseek-opencode): the live `play` example
reached `loaded: 213.1 s at 48000 Hz, 2 ch` and reported the 90.0 s seek
exactly, so the loader path is verified end to end. It also exposed a separate
regression: a `play()` issued while the loader is still running is dropped
(`set_paused` returns early with no stream) and the player then stays `Paused`.
That is outside this decision and is escalated as issue #11; no engine
behaviour was changed.

---

## #9 — What "exact to the millisecond" means for an Opus seek

Ruling (2026-12-06, Two-Way Door): the reported position must be exact to the
millisecond, and the decoded audio placement must be within one Opus packet
(20 ms) of the target. No packet index, no seek re-anchoring.

Why: the reported position is what lyrics sync, scrobbling and the progress bar
read, and it is exact by construction. Matroska block timestamps are
millisecond-quantised, so the container cannot express sample-exact placement;
an index would cost an extra pass at open and still not deliver it. A 2 ms
placement inside a 20 ms packet is inaudible.

Acceptance criteria:

1. The amended criterion 5 is stated in this file. ✅
2. `seek_lands_within_one_packet_at_four_targets` measures 10.0, 45.5, 90.0 and
   99.0 s, asserts |error| ≤ 20 ms at each, and prints all four. ✅ Measured:
   -2.00 ms at every target (-96 frames), first 80 ms within -72.2 / -73.0 /
   -73.2 / -72.3 dBFS.
3. The engine's reported position equals the requested target exactly after
   each seek — `seek_reports_the_requested_position_exactly` in
   `core/src/playback/engine.rs`. ✅ **Amended by DECISION #14 (2026-12-09):**
   this test paused the stream and sought from about 0 s, where the cumulative
   output counter is still 0, so it could not see the mid-track error. The
   exact-position criterion now includes a seek from a playing stream, covered
   by the #14 tests.
4. The first 80 ms after each seek match the continuous decode within -60 dBFS
   at the measured shift. ✅
5. `consult/STATE.md` and `ARCHITECTURE.md` §11 carry the debt row with triggers
   (a)–(c). ✅

Debt: Opus seek placement error of at most 20 ms (measured 2 ms on one synthetic
file). Repayment triggers, any one of: (a) a measured placement error above
10 ms on any real YouTube Opus stream; (b) a feature that needs sub-packet seek
alignment; (c) a lyrics or position lag traced to seek placement.

Status: implemented.

---

## #11 — Commands that arrive while a stream is `Loading`

Ruling (2026-12-06, Two-Way Door): intent is remembered, latest wins, and
`Stop` or a newer `Load` clears it. No command is dropped silently, and no
command queue is added.

- `Play` / `Pause`: one bit of intent. The last one wins; `start_stream` opens
  Playing or Paused accordingly.
- `Seek`: one remembered target, latest wins. It is applied in `start_stream`
  before the output is activated, so the first audible sample is at the target.
  It is not clamped until the new duration is known. If the target is past the
  progressive download edge, the seek waits silently and is retried; a command
  that interrupts the wait leaves the target remembered and the output silent.
- `SetVolume`: stored; applied when the output opens.
- `Load`: cancels the previous loader, clears the remembered Play/Pause and
  Seek, and starts a new load.
- `Stop`: cancels the loader, clears the intent, returns to `Idle`.

Status: implemented. Every variant is covered by a test in
`core/src/playback/engine.rs`; the per-command table is in the issue #11
implementation report.

The one case the rule cannot cover: `Seek` was previously dropped during
`Loading`; that gap is what this decision closes.

**Amended by DECISION #14 (2026-12-09):** the "reports exactly its target"
checks for the deferred seek ran from about 0 s, where the cumulative output
counter is still 0. They still pass, and #14 adds a deferred-seek test that
asserts the exact target with the corrected counter formula.

---

## #10 — A real YouTube Opus stream panics `opus-decoder` 0.1.1

Ruling (2026-12-06, Two-Way Door): option 1 — vendor `opus-decoder` 0.1.1 and
change only the collapse-mask computation in `src/celt/vq.rs`, computing it in
`u32` and storing it in a byte as libopus does. The `=0.1.1` pin stands. The
bulk of the issue text is the gate list; anything not measured on real music
would not count.

Acceptance criteria and measurements:

1. `vendor/opus-decoder` is the crates.io 0.1.1 archive (SHA-256
   `15ae32c275dabb0cd2c863460bf349e9abc3568ba2abf0f9eb7b7d2edeeed07e`); a
   recursive diff shows one file and three lines in `src/celt/vq.rs`. ✅
2. `[patch.crates-io]` points at it, the pin is unchanged, and `PATCHES.md`
   states the change. ✅
3. A committed transient-rich fixture fails before and passes after. ✅ The
   6 s tone-burst fixture (152 KB) panics on the unpatched crate at
   `vq.rs:118` (`attempt to shift left with overflow`) and matches `ffmpeg` at
   −94.6 dBFS with the patch (288 072 vs 288 000 frames). A literal broadband
   noise-burst fixture cannot serve as a reference: ffmpeg's native Opus decoder
   and libopus differ by −40.4 dBFS on it (anti-collapse noise is
   implementation-defined), so the fixture uses sharp tone-burst onsets, which
   reach the same `b = 16` parameter.
4. Three real streams decode through `DecodedStream::open` and match `ffmpeg`:
   - `dQw4w9WgXcQ` (213 s): 10 226 568 vs 10 226 069 frames (10.4 ms),
     whole-file −84.9 dBFS, worst second −69.3 dBFS.
   - `hTWKbfoikeg` (278 s, loud/percussive): 13 360 968 vs 13 360 762 frames,
     −76.4 dBFS, worst second −53.3 dBFS.
   - `WNcsUNKlAKw` (313 s, quiet): 15 066 888 vs 15 066 593 frames,
     −101.0 dBFS, worst second −99.4 dBFS.
   All are inside 20 ms / −60 dBFS whole-file / −50 dBFS worst second. ✅
5. #4 review items are reported on #4 (first 30 s, seek to 60 s, speed,
   container/codec). ✅
6. A decoder panic is caught: `opus decoder fault: …`; a unit test proves it,
   and the engine turns a decoder error into `State(Failed)` + `Failed`. ✅
7. Release enables `overflow-checks` for `opus-decoder`;
   `cargo test --release --test opus_conformance` passes. ✅
8. `LICENSES/NOTICE`, `docs/API_DECISIONS.md`, `docs/ERRORS.md` E-011,
   `consult/ARCHITECTURE.md` §9 and §11, `consult/STATE.md` and this file are
   updated. ✅
9. `docs/upstream/opus-decoder-vq-mask.md` is a ready-to-file upstream report;
   nothing is filed on another repository. ✅
10. `cargo check --all-targets`, `cargo test`, `cargo clippy --all-targets --
    -D warnings` pass; the conformance gate runs with `INFI_REQUIRE_FFMPEG=1`. ✅

Debt: the patched copy travels with the repo. Trigger: an upstream release with
the fix whose full gate passes unpatched; or any further decoder fault or
real-music divergence, which moves Opus to a hold through a new DECISION.

Commit: the DECISION #10 implementation commit on `main` (report on issue #10).
Status: implemented.

---

## M2 search — the `local` flag on the result types (recorded, no `DECISION` needed)

Not a ruling, a record: `SearchResults` and `SearchPage` in
`core/src/streaming/search.rs` carry `pub local: bool`. It is `true` only when
the page is the local-FTS fallback taken *after* the network search failed (or
when the query was answered locally with no request at all); a network answer is
always `local: false`. The UI uses it to label an offline answer instead of
presenting library hits as search hits.

It does not weaken the chain and does not change the degradation rule: the
network answer wins, the library answers only after a failure, and an empty
library keeps the network error — there is no "empty but local" state for the
UI to render. Recorded here because the field is part of the search contract the
UI will read, not an implementation detail.

Commit: `98269ac` (M2: answer search from the local library when the network
fails). Status: implemented.

---

## #12 — Swap the Opus decoder to `rusty-opus` 1.2.1 and raise the seek pre-roll

Ruling (2026-12-08, owner approval, Two-Way Door): swap the vendored
`opus-decoder` 0.1.1 for `rusty-opus` **1.2.1**, pinned exactly; remove the
vendor directory and its `[patch.crates-io]` entry; raise the Opus seek
pre-roll from 80 ms to **320 ms** in the wrapper. The seek gate stays literal:
the first 80 ms after a seek must be within −60 dBFS of the continuous decode,
and the incumbent's failure at 80 ms is not accepted as a reason to weaken it.
`opus-rs` is not adopted (same author and outputs, so it adds no independence).
Opus is never offered before AAC. Merge only after the hardening run passes.

Reasoning recorded on #12: the evaluation measured sustained 140–423× against
the 10× criterion, whole-file difference −84 to −124 dBFS against −60, and
320 ms of pre-roll reaches −116/−107/−150 dBFS, a margin of at least 47 dB. The
standing risks are `rusty-opus`'s 113 `unsafe` blocks, 74 `unsafe fn` and
single maintainer; exposure is limited to tracks with no AAC format, and the
removal triggers are recorded in `docs/API_DECISIONS.md` and
`consult/ARCHITECTURE.md` debt row 15.

Implemented on `main` (the #12 implementation commit; report on issue #12):
dependency and lock file swapped, wrapper and 320 ms constant updated,
conformance/seek/probe/hardening gates rerun in debug and release, licence and
docs updated, and the small deterministic mutation test committed. Status:
implemented pending the owner's review.

---

## #13 — Roadmap v1, backend-first order, and the lyrics selection rule

Ruling (owner-approved 2026-12-07, Two-Way Door): adopt the roadmap in issue
#13 as the plan of record. The backend track **B1–B7** runs in the stated
order; **UI implementation starts after B7**, while UI design work (brief,
references, design system, mockups) may run in parallel and needs no agent
code. The temporary MP4/AAC narrowing and the remaining M1 work sit in B1; the
M2 UI items (80 ms debounce, cancellation, play-from-dropdown) move to M7.

**Lyrics rule (M5), replacing the sequential chain:** cache first; on a miss
ask every provider at the same time under one deadline; score every candidate
with audio-length match first, timing detail second, and chain order only as
the tie-break; reject a candidate whose length differs beyond the limit; show
no lyrics rather than wrong lyrics; cache the winner and the next-best; use the
resolved stream duration when known, otherwise metadata duration. The numbers
(provider timeouts, overall deadline, length limit, grace window, early accept)
are fixed by the M5 DECISION, with tests. Politeness: a descriptive
User-Agent, at most one request per provider per track, no retries beyond the
transient rule, and any rate-limit signal is honoured.

**B7 design rule:** the facade consists of plain data types and commands only,
usable from any binding technology.

Recorded in `docs/BUILD-PLAN.md` (B1–B7 with exit criteria, M2 UI items moved
to M7, statuses matching `consult/STATE.md`), `consult/ARCHITECTURE.md` §7,
`consult/PROJECT.md` §5/§9 and `consult/STATE.md`. Documentation only: no code,
dependency or schema change. Commit: the #13 documentation commit; report on
issue #13. Status: implemented.

---

## #14 — A mid-track seek reports the target plus the pre-seek position

Ruling (2026-12-09, owner approval, Two-Way Door): approach 1. Record how many
frames the device had played at the moment a seek takes effect, and report
`base_frames + (frames_played − that snapshot)`. `frames_played()` stays
monotonic and is never reset or rebased. Approaches 2 and 3 are rejected. Fix
before #4 and #12 close, then repeat the end-to-end check.

The defect: `Engine::position_frames()` added the output's cumulative
`frames_played()` to the new `base_frames` without subtracting the frames
played before the seek, so a seek to 60 s from 10 s reported 70 480 ms. It is
codec-independent, so AAC/MP4 was affected too. The #9 and #11 tests only
sought while paused from about 0 s, where the counter is 0.

Implementation (on `main`, report on issue #14): the snapshot is taken after
the output is silenced and its queue cleared, and immediately before
reactivation; the callback counts no frames while inactive. All paths that set
`base_frames` set it too (live seek, two consecutive seeks, seek while paused,
deferred load seek, deferred seek retry). New tests cover a playing seek from
0 s / 3 s / 10 s, consecutive seeks, a paused seek, a seek to within 1 s of the
end, and the deferred load seek; no existing bound was changed. Status:
implemented pending review.


---

## #17 — Gate tiers, the heavy-job rule and `line-tables-only` test builds

Ruling (2026-12-11, Two-Way Door): adopt time reductions 1–6 as proposed and
reduction 7 as `debug = "line-tables-only"` in `[profile.dev]` (not
`debug = 0`), conditional on a measured saving of at least 25% in incremental
rebuilds. No test is removed, ignored or edited, and no test bound changes.

Tiers. Tier 1, before every push: `cargo clippy --all-targets -- -D warnings`,
the changed modules, and the path-triggered suites (Opus paths with
`INFI_REQUIRE_FFMPEG=1`; device paths run `playback::engine`; `core/src/streaming`
runs the streaming tests). Any manifest, profile or toolchain change goes
straight to Tier 2. Tier 2, before every report: clippy and the full `cargo test`
in the working tree, then the same two commands in a fresh clone at the pushed
SHA with its own `CARGO_TARGET_DIR`. Tier 3, at the end of a phase and on any
dependency version change: Tier 2 with an empty target directory. One cargo
invocation or probe at a time per target directory; a contaminated run is
repeated. Proof loops only when a DECISION asks for them.

Measurement (idle host, `cargo test --lib --no-run`, one touched file under
`core/src`, three runs each): default **29.9 / 27.5 / 31.2 s** (median 29.9);
`line-tables-only` **29.3 / 13.0 / 9.0 s** (median 13.0, 56.5% faster);
`debug = 0` **17.8 / 10.0 / 9.8 s** (median 10.0, 66.6% faster).
`line-tables-only` clears the 25% bar and keeps file:line: a throwaway panic
printed `core\tests\zz_panic_probe.rs:3:5`, and the file was deleted. The test
list is identical before and after: 130 tests, empty diff. `[profile.release]`
is unchanged.

Recorded in `consult/IMPLEMENTER.md` (GATE TIERS, reporting and recovery),
`docs/ONBOARDING.md` §4, `consult/README.md` and `consult/STATE.md`.
Status: implemented.


---

## #16 — AAC from any client beats Opus; Opus only when no client has AAC

Ruling (2026-12-11, Two-Way Door): make the existing client chain format-aware.
Every client is asked for AAC/MP4 first. Only when no client has AAC are the
same clients asked for Opus/WebM, in client order, and the first Opus URL wins.
One stream is returned, never a list; the cache schema and `StreamSource` carry
no format tag. No decode-time fallback between formats in this item; that is
recorded as debt (ARCHITECTURE §11 row 17) with its trigger.

Implementation (on `main`): `StreamSource::resolve_opus` is a defaulted method,
so existing sources and test doubles keep their shape; the default returns a
"no Opus format" transient. `ResolveChain` defers every client that answered
"no AAC" and runs the Opus pass only after the AAC pass exhausted. A failure is
permanent only when every failure was "no AAC"/"no Opus"; the message is now
`no AAC or Opus format for <track id> from any of N sources`. A mix with a real
transient failure stays transient, and a geo-block still stops the chain before
the format fallback (the #7 tests and the geo-block test are otherwise
unedited). `InnertubeSource` gained a container parameter (`mp4`, then `webm`
with the codec pinned to `opus` for ANDROID_VR) and a `classify_opus` that names
the Opus half correctly.

Live proof (2026-12-11, `dQw4w9WgXcQ`, 213.1 s, real network and device):

- Default run: `web_remix`, **MP4/AAC**, loaded in 1.87 s; position tracked
  wall clock (6.2 s played in an 8 s window), so AAC behaviour is unchanged.
- Forced Opus run: the test-only knob is the `test-knob` Cargo feature, which is
  off by default; `play` calls `force_opus_for_tests(true)` under
  `#[cfg(feature = "test-knob")]` when `INFI_G_TEST_OPUS_ONLY` is set. No
  production build enables the feature, so production cannot select Opus ahead
  of AAC. Result: `web_remix`, **WebM/Opus**, loaded in 1.97 s (a cold run took
  4.10 s), duration 213.1 s. Played against wall in the first 10 s: 10.0 s of
  audio in 9.9 s of wall (1.010). A seek to 60 s issued at 10.2 s reported
  60.0 s on the next progress event; the following 7.2 s of audio took 7.2 s of
  wall. The run ended playing at 78.0 s with no `Failed` event.

Tests: 134 total (127 lib). New: AAC on the second client beats Opus on the
first; Opus is returned only when no client has AAC; missing-Opus is named as
Opus; the two filters select MP4/AAC and WebM/Opus against a vendored selector.
The old `every_client_without_aac_is_a_permanent_no_format_error` became
`every_client_without_aac_or_opus_is_a_permanent_error` and its assertion reads
`no AAC or Opus format`; that is the only changed assertion. Status:
implemented.


---

## #15 — yt-dlp as an optional, user-installed last resort

Ruling (2026-12-11, Two-Way Door): implement yt-dlp as an optional sidecar at
the end of the chain. The app never bundles, downloads or updates it, never adds
it to the repository, and silently skips it when it is not found. It runs as a
short-lived child with separate arguments (no shell), a 15 s deadline, a 1 MiB
stdout cap and no console window; its output is untrusted (the URL must be
`https` on `.googlevideo.com`); failures are mapped by a fixed table.

Implementation (on `main`): `core/src/streaming/ytdlp.rs` adds `YtDlpSource`.
Discovery is once per session: `INFI_G_YTDLP`, then `tools\yt-dlp.exe` next to
the executable, then `PATH`; a miss logs one info line and the source is not
added, so the chain and its `all N sources failed` count are exactly today's.
`default_sources()` in `streaming/mod.rs` appends the sidecar only when found;
`resolve` and `play` use it. The arguments are
`--ignore-config --no-playlist --no-progress -f
bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio -j -- <url>`; the id must be 11
characters from `A-Z a-z 0-9 _ -` before the process starts. On the deadline the
process tree is killed (`taskkill /F /T`) so no child of the tool survives and
the pipes close, then the direct child is killed. Version is read with
`--ignore-config --version` and logged, with a warning after 60 days.

Classification (fixed): Permanent for `video unavailable`, `private video`,
`has been removed`, `removed by the uploader`, `not made this video available in
your country`, `not available in your country`, `not available in your region`,
`blocked it in your country`;
Transient for rate limiting, sign-in/bot checks, network and timeout text, HTTP
5xx, `unable to download/connect`; every unrecognised failure and every parse
failure is Transient. The message-text match is debt 18, the absent updater debt
19 (ARCHITECTURE §11).

Live proof (2026-12-11, installed yt-dlp 2026.08.19, real network and device,
`dQw4w9WgXcQ`, 213.1 s): the sidecar-only chain (`test-knob` +
`INFI_G_TEST_YTDLP_ONLY`) reported **1 source**, client `ytdlp`, itag 140 on
`rr3---sn-gwpa-a3ve7.googlevideo.com`. The production downloader played it
through the normal range spool: loaded in 2.10 s, **37.0 s played in 37.0 s of
wall** (1.000, criterion ≥ 0.98). The nonexistent id `aaaaaaaaaaa` returned
Permanent (`This video is unavailable`). The default chain reported 3 sources
and `web_remix` still won, so the sidecar never displaced an earlier client.

Tests: 148 total (141 lib). New `streaming::ytdlp` tests use a scripted fake
sidecar in a temp folder (cmd scripts through `cmd.exe /c`): argument list
pinned; success passes the id as one argument; bad ids never start a process;
every Permanent and every Transient class; nonzero exit uses the table; hostile
URLs (http, wrong host, suffix spoof, userinfo, bad port, empty host) rejected;
a good URL with a port accepted; malformed/missing-field JSON Transient;
oversized stdout Transient; missing tool is a Transient spawn failure; discovery
order env → tools → PATH; deadline kills the script and its `ping` child (no
orphan, no completion marker); version age parsing. No test was removed or
changed. `Cargo.lock` gains no crate: only the existing `tokio` gains `process`
and `io-util`. Status: implemented.

---

## #18 — Measure the case for an `AudioOutput` test double (no code change)

Ruling (2026-12-11, Two-Way Door): measure before deciding, record the result as
one comment on the issue, and keep real-device smoke tests whatever the outcome.
The rule was fixed in advance: recommend the double only if at least 10 of the
device-opening tests need only a sink **and** either their device time is at
least 20 % of the lib-suite wall or they flake at least 2 % of full runs. Issue
#22 later fixed the count at the measured 15.

Measurement (2026-12-11 to 2026-12-13; temporary, uncommitted instrumentation of
`AudioOutput::open`, reverted): the 15 tests in `playback::engine` are the only
callers. Isolated, 10 runs each: open median 0.83–0.93 s, all 150 runs passed.
Serial in-suite: 15 opens summed 39.9 s against a 73.4 s lib wall (**54.4 %**);
opens inside one long-lived process are ~3× slower than in a fresh process. 20
consecutive full `cargo test` runs, one at a time: lib suite **144/144 in all
20**, **0 device-test failures (0 %)**, one unrelated loader-cancel failure
(filed as #23). Classification by assertion: **7 need only a sink, 8 need the
device clock**.

Outcome: the first condition fails (7 < 10), so the recommendation is the real
device with serialisation — the gate already shipped in `9efb136` — and no test
double. No repository file changed; the `docs/ERRORS.md` flake log stayed
untouched because no new device recurrence occurred. Status: measured, no code.

---

## #20 — CI on GitHub Actions

Ruling (2026-12-11, Two-Way Door): one `windows-latest` job that mirrors the
local gates, with the device-opening tests excluded by a checked-in list of
names (no `cfg`, no feature change). Only first-party `actions/*` actions,
pinned by commit SHA. Informational until the owner sees 10 consecutive green
runs. #22 later fixed the list at the 15 measured tests and the executed count
at 151 − 15 = 136.

Implementation: `.github/workflows/ci.yml` runs on push to `main` and on pull
requests, `permissions: contents: read`, 45-minute timeout, concurrency that
cancels older runs on the same ref. Steps: `actions/checkout` v7.0.1, Rust
**1.99.1** installed with rustup (the version both agents use), `actions/cache`
v6.1.0 keyed on `Cargo.lock`, `choco install ffmpeg` with its version printed,
both clippy runs (`--all-targets -- -D warnings`, then with
`--features test-knob`), and `cargo test` with `INFI_REQUIRE_FFMPEG=1` and one
`--skip` per name read from `.github/ci-skip-device-tests.txt`; the log prints
the executed count and fails on a mismatch when the tests pass. The test log
uploads as an artifact on failure (7 days). No `cargo fmt`, no live-network
step, no secret. `.github/ci-skip-device-tests.txt` carries the 15 measured
names, the method and date in its header, the three watched tests as comments
(not skipped), and an empty "local-only timing" section. `IMPLEMENTER.md`,
`ONBOARDING.md`, `ARCHITECTURE.md` §12 and `STATE.md` record the after-push CI
check, the fix-forward rule and the known gap (device tests run locally only).
Commit: `3f171bea1e5a5788a1348c37b9eb976d3fd92b95`. Status: implemented.

---

## #22 — The measured 15 device tests replace the 18 in #18 and #20

Ruling (2026-12-11, Two-Way Door): use the measured **15**, not 18. The three
early-failing `Player::start` tests run in CI and are listed as "watch"; the
skip list covers exactly the 15; the executed count becomes total − 15 (136 at
151 tests). The reason is that the 18 came from reading code, while the
measurement counted real calls to `AudioOutput::open` in serial and parallel
runs, and the three tests never reach the device.

Applied in #18's table and in `.github/ci-skip-device-tests.txt`; no test or
code change. Status: implemented.

---

## #19 — Resolver health check and the `innertube-rs` upgrade routine

Ruling (2026-12-11, Two-Way Door): option 1 — a diagnostic that asks each
source for one fixed track at startup and daily, writes one structured line per
source plus a summary to the existing logs, never fails startup, and sends
nothing off the machine beyond the requests playback already makes; plus a
written upgrade routine at `docs/INNERTUBE-UPGRADE.md`. Options 2 (health
endpoint/indicator) and 3 (manual probe) rejected.

Implementation: `core/src/streaming/health.rs`. `run_once` probes each
production source directly with the same AAC-then-Opus pass the chain uses and
returns a serde plain-data `HealthReport`: per source `ok` / `transient` /
`permanent` / `skipped`, the #7 classification, latency and format; yt-dlp
presence, version and age; and `ok` / `degraded` / `down`. The canary
`aaaaaaaaaaa` goes through the full chain via the new
`ResolveChain::classify_without_cache`, which runs the same walk with no cache;
a result other than Permanent logs `classification drift`. The stream cache is
untouched by construction (no cache parameter anywhere on the path; a test
seeds a row and proves it survives). Tracks are `dQw4w9WgXcQ`, `kJQP7kiw5Fk`,
`9bZkp7q19f0`, rotating by UTC day, recorded in `docs/API_DECISIONS.md`.
`log_report` writes `[health] source ...`, `[health] summary ...` and a yt-dlp
line to the existing `LogWriter` files; failures, drift and a stale yt-dlp are
`WARN` so the release default level keeps them. The schedule (30–120 s first
run, daily jitter, offline skipped silently, one retry after an hour, cap three
attempts a day) is a pure value with an injected clock, jitter and online probe;
`spawn_scheduler` returns at once and catches a panicking run as a join error.
The `health` example runs it once live. No new dependency, no new error class.
`VERSION_DEADLINE` moved 5 s → 15 s: a cold PyInstaller `--version` exceeded
5 s and silently lost the version and its 60-day warning.

Live run (2026-12-13, `dQw4w9WgXcQ`): `overall=ok`; `web_remix` 616 ms,
`android_vr` 1004 ms, `ytdlp` 7002 ms, all MP4/AAC; canary Permanent, no drift;
yt-dlp 2026.08.19, 116 days old, `stale=true` with the warning line.

Tests: 19 health tests (all ok, one transient, one permanent, all down, canary
drift and no drift, empty source list, absent/present/stale yt-dlp, rotation,
first-run delay, offline skip, retry then next day, daily cap, new-day reset,
cache untouched, startup not blocked, panic caught, log lines and WARN levels)
plus `the_cacheless_walk_uses_the_same_clients_and_writes_nothing`. Total
**171** (164 lib). `consult/ARCHITECTURE.md` (module map, §11 debt 18/20, §12),
`consult/STATE.md`, `docs/API_DECISIONS.md`, `docs/ONBOARDING.md` and
`docs/HANDOFF.md` are updated. Commit: the `#19:` commit on `main`. Status:
implemented.

---

## #21 B3.1 — Search-group pagination and local fallback

Ruling (2026-12-11, Two-Way Door): option 1, phase B3.1 first — albums,
artists and playlists in `SearchService` get continuation-based pagination and
a local fallback with the same semantics as songs; local albums/artists derive
from the existing FTS index and `tracks` columns, local playlists are empty
with `local: true` until M4, and no schema change is made in this phase.

Implementation: `MusicSearch` gained filter-specific first/continuation page
methods for albums/artists/playlists (`GroupPage<T>` with `AlbumPage`,
`ArtistPage`, `PlaylistPage` aliases), using the vendored
`search_music`/`search_music_continuation` with the matching
`MusicSearchFilter`. `SearchBackend` gained the same six operations.
`SearchService` first pages prefer the network; on failure albums/artists fall
back to new `db::search_local_albums` / `search_local_artists` derivations
(grouped matched tracks, synthetic `local:album:<title>` /
`local:artist:<name>` browse ids because `tracks` stores no YouTube browse
ids), playlists fall back to an empty `local` page, and an empty local
albums/artists library preserves the network error. `SearchService::all`
fallback now includes local albums/artists too. Continuation pages are
network-only. No new dependency, error class, schema change, or resolve-chain
change.

Live probe (2026-12-13, `cargo run --example search`): `arijit singh` —
albums p1/p2 20/20, playlists p1/p2 20/20, artists p1 10 with no token
(terminal for that query); `love` — all three groups p1/p2 20/20, including
artists, so artist continuation works when more results exist.

Tests: 9 added (3 db derivation tests; 6 service tests for network-win,
continuation delegation, albums/artists fallback, empty-library error
preservation, playlist empty-local, and full-search local groups). Total
**180** (173 lib). `consult/ARCHITECTURE.md` (module map, §7, §11 debt 21,
§12), `consult/STATE.md`, `docs/API_DECISIONS.md`, `docs/BUILD-PLAN.md` and
`docs/HANDOFF.md` are updated. Commit: the `#21:` B3.1 commit on `main`.
Status: implemented, phase report to follow; B3.2 not started.

---

## #21 B3.2 — Shared shelf model for home, charts and moods/genres

Ruling (2026-12-11, Two-Way Door): option 1, phase B3.2 — `browse` for home,
charts and moods/genres returns one shared plain-serde shelf model with
paging capped at 5 pages per call; unknown shelf types are skipped and
counted; the browse request uses WEB_REMIX identity per request, never by
changing the session.

Implementation: new `core/src/streaming/browse.rs`. `MusicBrowse` posts to
`/browse` through the vendored session's per-request `YTMUSIC` selector
(which the vendor maps onto a cloned `WEB_REMIX` context per request; the
literal `"WEB_REMIX"` string is rejected by the vendor whitelist) and parses
the raw response in core, because the vendored explore parser discards shelf
grouping and never populates moods/genres. `ShelfFeed`/`Shelf`/`ShelfItem`
are plain serde data (no lifetimes/generics): playable items carry
`yt:<video_id>`, browse destinations carry their browse id. `feed` follows
at most 5 native pages per call and returns the next token. Unknown section
renderers are skipped, counted in `unknown_shelves`, and logged under
`browse` (failure mode 1: an unparseable shelf never discards good ones —
unit-tested with an unknown shelf first and good shelves after). Display
text is collected only from `text`/`simpleText` runs after a live run showed
endpoint params polluting titles (regression test added). No new dependency,
error class, schema or resolve-chain change; no cache yet (B3.3).

Live probe (2026-12-13, `cargo run --example browse`): home 9 shelves /
93 items, 1 unknown (tastebuilder prompt, WARN logged); charts 3 shelves /
50 items; moods/genres 2 shelves / 50 items.

Tests: 5 added (home parse + unknown counting, charts/moods shared model,
empty feed, 5-page cap aggregation, natural termination). Total **185**
(178 lib). `consult/ARCHITECTURE.md` (module map, §7 browse row, §11 debt 22,
§12), `consult/STATE.md`, `docs/API_DECISIONS.md`, `docs/BUILD-PLAN.md` and
`docs/HANDOFF.md` are updated. Commit: the `#21:` B3.2 commit on `main`.
Status: implemented, phase report to follow; B3.3 not started.

---

## #21 B3.3 — Region handling and the browse cache (stale-while-revalidate)

Ruling (2026-12-11, Two-Way Door): option 1, phase B3.3 — region from the
stored setting, else the system locale for that request only, with neither
`gl` nor `formData.selectedValues` written back and a differing response
region logged; one new migration `0002_browse_cache.sql` keyed by
`(kind, region, language)` with fetched/fresh/stale timestamps and expiry
on read; home 15 min/7 d, charts 1 h/7 d, moods-genres 24 h/30 d;
stale-while-revalidate returning cached entries immediately and never
overwriting them with a failed/empty refresh; no cache + no network returns
an empty model flagged `offline`.

Implementation: `BrowseService` in `streaming::browse` over a new
`db::browse` module. Region/language resolve stored-setting-first, then an
injected system locale (production: `LC_ALL`/`LANG`/`LANGUAGE` env, there
being no OS locale API in the dependency set — debt 23, M7), read-only:
settings are never written during resolution (tested by row count).
Region/language ride in a dedicated per-`(region, language)` guest session
(the shared session is reused untouched when it already matches; the vendor
per-request WEB_REMIX selection is unchanged). A response echoing a
different `gl`/`countryCode` is logged under `browse` (probed live: home/
charts responses carry no echo, so the log fires only when one is sent).
The cache stores the serialised `ShelfFeed`; fresh hits skip the network,
stale hits return at once with `stale: true` while a spawned refresh
rewrites the row (failed/empty refreshes keep the old row), and misses
fetch (≤5 pages) then write in the background via `await_background`-
joinable tasks, so writes never block answers. Network failure with no
usable cache returns an empty feed with `offline: true`, never an error.
Migration is `IF NOT EXISTS`-idempotent and tested (re-migrate keeps rows).
No new dependency, error class, or resolve-chain change.

Live probe (2026-12-13, `cargo run --example browse` through
`BrowseService`): cold run home 9 shelves/85 items, charts 3/50, moods
2/50, all `cache: false`; immediate warm run answered all three from
`browse_cache` (`cache: true`, same counts).

Tests: 13 added (3 db cache/migration/settings; freshness windows, locale
parsing, region echo, fresh-hit no-fetch, stale-before-refresh ordering
with a gated fetcher, failed/empty refresh retention, miss+background
write, offline-empty, expired+failure, stored-region/no-writeback). Total
**198** (191 lib). `consult/ARCHITECTURE.md` (module map, §5, §7 browse row,
§11 debt 23, §12), `consult/STATE.md`, `docs/API_DECISIONS.md`,
`docs/BUILD-PLAN.md` and `docs/HANDOFF.md` are updated. Commit: the `#21:`
B3.3 commit on `main`. Status: implemented, third phase report to follow;
#21 closes only after the senior's REVIEW of that report.

---

## #25 — The yt-dlp deadline-kill test flakes (consultation)

Filed 2026-12-13 from the #19 gate. The test asserts the fake sidecar never
writes its completion marker, but the #15 follow-up only promises that the
tree-kill helper is bounded at 10 s and the direct child kill still runs; when
`taskkill` is slow, a grandchild can reach the marker. The test also polls with
`powershell(Get-CimInstance ...)` calls that have no timeout, so one lib run
took 19 minutes. Questions: relax the test to the documented guarantee (or
change `kill_tree`), and bound the probe. A second symptom was added the same
day: `oversized_stdout_is_transient` fails at the 15 s `DEADLINE` when
`powershell.exe` itself takes 6.8-8.0 s on a loaded host (reproduced at
`3f171be`, so not a #19 regression), so the question of a separate test-only
deadline is open too. Not blocking #19; the gate reran 171/171 in the working
tree and in a fresh clone. Status: waiting for a DECISION.

---

## #26 — Connect `tracing` events to the log files (minimal subscriber)

Ruling (2026-12-14, Two-Way Door): a dependency-free variant of option 1 —
a minimal event-only `tracing` subscriber in `core/src/logging.rs` using
only the existing `tracing` crate (`Subscriber` trait +
`set_global_default`), handing events to one writer thread through a
bounded (1,024) non-blocking channel that feeds `LogWriter`; options 2–5
rejected. No `tracing-subscriber`/`tracing-log` or any other crate.

Implementation: `install_tracing(writer, level)` installs once per process
(second call no-op returning `false`, never panics) and `flush_tracing`
waits boundedly for the queue to drain at shutdown/examples exit. Mapping:
ERROR→both files, WARN→both files, INFO→`infi-g.log`, DEBUG/TRACE dropped
at the default INFO installation; category is the first segment after
`infi_g_core::`, explicit targets (`playback`, `health`) used as-is,
foreign targets use their crate name; fields append as `key=value` with
debug rendering for non-scalar types. Filter: project targets at the
installed level, foreign targets at WARN and above. Full channel drops and
counts; the count is written as one `[logging]` WARN line when next
possible. Direct `LogWriter` calls in health/browse are unchanged and do
not duplicate (their tracing fallbacks only fire with no writer).

Tests (scoped subscriber, temp dirs): level/category mapping incl.
explicit-target INFO, field rendering incl. debug-typed fields, full
channel non-blocking with drop count, failing writer swallowed, double
installation no-op. Audit: no `tracing` call in the audio data callback;
the output error-callback site is documented allowed (non-blocking
hand-off). Live check (`play` example): `[INFO] [playback] loaded in
766 ms` in `infi-g.log` once, provoked `[WARN] [playback] playback failed`
in both files once each.

`Cargo.toml`/`Cargo.lock` unchanged. `consult/ARCHITECTURE.md` (module map,
invariant 10), `consult/STATE.md`, `docs/ONBOARDING.md` and
`docs/HANDOFF.md` updated. Commit: the `#26:` commit on `main`. Status:
implemented, report to follow.

---

## #28 — The lyrics model and the `lyrics_cache` (B4.2)

Ruling (2026-12-14, Two-Way Door for the cache): option 1 — one typed,
serde-able model carrying four timing levels (syllable, word, line,
static) and one cache row per track holding the winner and runner-up
with source, score breakdown and timing level. Done before #27; #27
builds the fan-out on this model.

Implementation: `core/src/lyrics/model.rs` (`Lyrics`, `LyricsLine`,
`LyricsWord`, `LyricsSyllable`, `LyricsProvenance`, `ScoreBreakdown`,
`LyricsGranularity` with the highest level present computed and stored;
no lifetimes or generics) and `core/src/lyrics/cache.rs` over migration
`0003_lyrics_cache.sql`, which replaces the placeholder `lyrics_cache`
from `0001_initial.sql` (no code wrote to it). Freshness on read:
positive fresh 30 days, usable 365; negative respected 24 h; offline any
non-corrupt entry usable; audio-length drift over 3 s is a miss; corrupt
or wrong-version rows are misses logged once at WARN; the runner-up
stands in for an unreadable winner; row cap 5,000 with a background
prune to 4,500 (never on the read path); `last_used_at` stamped in the
background at most once a day. Revalidation replaces the winner only on
a score gain of at least 5 points (`lyrics_cache_replace_if_better`).
No provider, scoring or UI code in this issue.

Also in this commit: the Tier 2 process change from the REVIEW of #26 —
the local fresh-clone Tier 2 run is replaced by an empty
`git status --porcelain` (no untracked source files) at the pushed SHA
plus the green CI run for that SHA; the working-tree Tier 2 stays
mandatory and the cold clean-checkout build stays at Tier 3.

No new crate; `Cargo.lock` unchanged. Docs updated:
`consult/ARCHITECTURE.md` (module map, §5, §7), `consult/STATE.md`,
`docs/API_DECISIONS.md`, `docs/HANDOFF.md`, `consult/IMPLEMENTER.md`.
Status: implemented, report to follow.

---

## #27 — Parallel lyrics fetch with multi-signal scoring (B4.1)

Ruling (2026-12-14, Two-Way Door): option 1 with the fixed multi-signal
model — every provider asked at once, hard gates G1–G5, then five signals
(length 35, granularity 25, timing 15, metadata 15, consensus 10), best
passing candidate at 60+ wins, chain order breaks ties within 2 points;
done after #28. Provider research recorded in `docs/API_DECISIONS.md`
before any adapter (commit `b1aafa8`).

Implementation: `core/src/lyrics/text.rs` (shared normalisation/similarity,
also for #29), `parsers.rs` (LRC incl. enhanced word tags, plain, TTML),
`score.rs` (gates and weights as named constants pinned by tests),
`providers.rs` (ytm via the vendored session, unison TTML by video id,
lrclib `/api/search`, lrcmux `/get`, plain via lyrics.ovh; lrc.red
recorded unavailable — metadata-only search needs a second request,
over the one-request rule), and `service.rs` (cache-first `LyricsService`:
5 s per provider, 6 s deadline, 90+ early-accept with 300 ms grace,
cancellation discards without caching, rate-limit windows honoured in
memory, disabled-in-settings providers skipped, stale entries returned
immediately and revalidated in the background under the #28 5-point rule,
one INFO log line per fan-out with no lyric text or URLs).

Live probe (`cargo run --example lyrics`, 10 tracks): 8 winners, all
first lines correct (lrcmux/word 95 ×4, lrclib/line 88 ×3, unison runner-up
on Billie Jean); 2 no-lyrics where provider durations disagreed with the
probe-supplied lengths beyond G1 — including a live-version Nirvana
candidate from lrcmux correctly rejected. Zero wrong winners; the
stop-and-consult threshold (>2 of 10 wrong) was not triggered.
`Cargo.lock` unchanged. Docs updated: `consult/ARCHITECTURE.md` (module
map, §7, §11), `consult/STATE.md`, `docs/API_DECISIONS.md`,
`docs/HANDOFF.md`. Status: implemented, report to follow.

---

## #29 — The metadata chain: matching, precedence, provenance, artwork (B4.3)

Ruling (2026-12-14, Two-Way Door): option 1, two stages — Deezer/iTunes/
MusicBrainz asked at the same time (4 s each, 6 s stage deadline,
limiters Deezer 0.1 s / iTunes 3 s / MusicBrainz 1.1 s); the
best-matching record anchors; fields merge from anchor-matching records
by precedence Deezer → iTunes → MusicBrainz, each with provenance (and
a recorded differing alternative); stage 2 asks the Cover Art Archive
only with a MusicBrainz release id. Done after #27.

Implementation: `core/src/metadata/record.rs` (plain-data record —
`isrc`, `album`, `release_date`, `genres`, `track_number`, `explicit`,
`label`, MusicBrainz ids, artwork URLs — with per-field provenance;
title/artist/duration never written back), ISRC/fuzzy matching and the
anchor/merge logic (sharing #27's text helpers), `providers.rs`
(Deezer/iTunes/MusicBrainz search + CAA; research recorded first in
`docs/API_DECISIONS.md`, commit `3ddcefe`), `service.rs` (limiters,
stage timing, one INFO line with no URLs/values), and `cache.rs` over
migration `0004_metadata_cache.sql` (fresh 30 d / usable 365 d,
negative 24 h, offline usable, corrupt = miss, 20,000-row cap pruned
to 18,000 in the background). Artwork: one URL per size class
(250/500/1200) when offered; no image bytes downloaded or cached.

Live probe (`cargo run --example metadata`, 10 tracks): 8 clean matches
with correct album/genre/date/track and sources recorded (iTunes
carrying most fields today); Wiz Khalifa partial (MusicBrainz only);
Nirvana matched a bootleg-live MusicBrainz recording (1 questionable);
Despacito no match because the probe-supplied duration (282 s) differed
from every provider duration (~229 s) beyond the 3 s rule. 1 of 10
looks wrong — under the >2 stop-and-consult threshold; no threshold was
adjusted. Deezer search returned zero rows on every query (recorded in
`docs/API_DECISIONS.md`); its parser is built and tested. `Cargo.lock`
unchanged. Docs updated: `consult/ARCHITECTURE.md` (module map, §5, §7,
§11), `consult/STATE.md`, `docs/API_DECISIONS.md`, `docs/HANDOFF.md`.
Status: implemented, report to follow.

---

## #30 — Library, playlists, queue persistence and imports (B5)

Status note: implemented on the owner's direct instruction after the
B5 plan review, **ahead of a senior DECISION on #30** (none had been
posted). The policy choices the issue left open were taken as follows
and are the review surface: whole-queue JSON snapshot saved by the
caller on meaningful changes; per-source namespaced track ids with no
cross-source merging; track-ended persists `play_history` plus a
pending `scrobble_events` row that B6 drains; import credentials are
per-call only and never stored (keyring decision belongs to B6).

Implementation: `core/src/library/` (model/store/service) over the
`0001` tables plus migration `0005_library.sql` (`queue_persistence`,
`scrobble_events`); `Queue::snapshot`/`Queue::restore` in
`playback::queue` (corrupt indices rebuild, never panic); account
status per kind in `accounts` (secrets never persisted); adapters for
Spotify (client-credentials when supplied, else `not_configured`),
YTM (public playlist pages via the vendored session), Subsonic
(md5 token auth implemented in-tree against RFC 1321 vectors) and
Jellyfin (login + items); Apple Music and Tidal recorded unavailable
(developer app / MusicKit key needed) behind the same trait. Research
recorded first in `docs/API_DECISIONS.md` (commit `d88f589`); no live
accounts existed to probe, so scripted-server tests pin the shapes.

Guest mode: local playlists CRUD, liked songs and recently played
work with no login and no network. A failed/unconfigured import
writes only its account-status row. `Cargo.lock` unchanged. Docs
updated: `consult/ARCHITECTURE.md` (module map, §7, §11),
`consult/STATE.md`, `docs/API_DECISIONS.md`, `docs/HANDOFF.md`.
Status: implemented, report to follow.

---

## #31 — Downloads, scrobbling and settings (B6)

Status note: implemented on the owner's direct instruction after the
phase review (no senior DECISION on #31/#32 had been posted). Scope
taken from the "can start cleanly" list: B6.1 downloads, B6.3
settings/log-export/crash model, B6.2 ListenBrainz delivery, plus
B7 preparation (facade inventory + headless harness). U0.x UI design
explicitly excluded by the owner. **Last.fm is deferred**: it needs a
registered API key/secret, which does not exist; the B5 outbox is
provider-neutral so delivery can slot in later.

Implementation: `core/src/downloads/` (FFmpeg CLI — `INFI_G_FFMPEG` →
PATH, never linked — AAC/M4A or MP3 transcode with metadata embedded,
ffprobe duration tolerance with decode fallback, migration `0006`
job stamps), `core/src/settings/` (typed keys with defaults over the
`settings` table, unknown keys preserved, in-tree stored-ZIP log
export, plain-data `CrashReport` model + JSON), `core/src/scrobble/`
(ListenBrainz `/1/submit-listens` drain with a per-call token;
failures leave events pending). Research recorded first in
`docs/API_DECISIONS.md` (commit `484cce7`); ListenBrainz live probing
was bot-checked from this machine, so the payload is pinned by
scripted-server tests (debt 30). B7 preparation:
`docs/FACADE-INVENTORY.md` (audit found one generic public struct,
`GroupPage<T>`, plus helper-visibility and serde tightenings for the
freeze — the freeze itself waits for B7) and `core/examples/harness.rs`
(whole-backend headless flow over the public surface only; also
doubles as the future freeze smoke test).

`Cargo.lock` unchanged; no new crate (ZIP writer and CRC32 are
in-tree). Docs updated: `consult/ARCHITECTURE.md` (module map, §7,
§11), `consult/STATE.md`, `docs/API_DECISIONS.md`,
`docs/FACADE-INVENTORY.md`, `docs/HANDOFF.md`. Status: implemented,
report to follow.

---

## #31 follow-up — pure additions from the Riff study (2026-12-14)

Owner-directed run order converged with Agent 3 after the
`docs/riff borrow list.md` study. Landed here:

- Downloads: FLAC/Opus/OGG formats added to the ladder (Ogg at
  192k — vorbis encoders reject 256k mono; Opus/Ogg ship without
  embedded cover because the Ogg muxer rejects mjpeg pictures);
  cover-art embed pass for MP3 (ID3v2.3) / M4A / FLAC (`attached_pic`)
  from the track's artwork URL, best-effort.
- Lyrics: encoding-broken text detection (`has_broken_lyric_text`)
  enforced as gate G4 and as a cache-winner filter (runner-up stands
  in); user-supplied `<artist> - <title>.lrc` override directory
  (`INFI_G_CUSTOM_LYRICS_DIR` / `with_custom_lyrics_dir`) wins over
  cache and fan-out.
- Last.fm secret-location decision and SoundCloud/IOS-client
  additions follow in the next commits (see #31 report addenda).

Status: implemented with the #31 follow-up commits.

---

## #31 follow-up — Last.fm preparation: secret-location decision (2026-12-14)

Owner/Agent-3 converged run order item 2. Code prepared against a
placeholder config (`INFI_G_LASTFM_API_KEY/SECRET` env; client inert
until the owner registers our app). Decisions recorded here:

- **Secret location: embedded, explicitly.** Our own registered
  key+secret ship in the binary (desktop-auth norm; the secret is
  app-scoped, not user-scoped). A signing proxy was **rejected**:
  it contradicts the local-only invariant (ARCHITECTURE §1) and
  would route every user's listening metadata through our server.
- **Method boundary (in code, not convention):** only
  `track.scrobble`, `track.updateNowPlaying`,
  `track.removeNowPlaying`, `auth.getSession`, `auth.getToken`,
  `auth.getMobileSession` may be called — verified against
  Last.fm's 2026-11-26 announcement (support.last.fm topic 121188:
  existing keys keep scrobbling; a key minted during a Pro month
  keeps scrobbling after the subscription ends). No read methods.
- **Rotation runbook:** maintainer mints a replacement key (one Pro
  month per mint) on triggers: quota spike, revocation notice, or
  accidental commit/exposure. Owner of the rotation: the maintainer.
- **Risk register:** extraction of the embedded secret is
  **documented and accepted**, not mitigated away (ARCHITECTURE §11
  debt 32). Log export and crash reports must never contain the
  key, secret, or session key (redaction test in `scrobble::lastfm`).
- **Riff pair check:** the key/secret pair leaked in Riff's source
  was searched in our full git history (`git log --all -S`) and
  worktree on 2026-12-14: **absent from both**. It is never shipped.

Status: code prepared and tested against scripted servers; live
activation waits on the owner registering the app (one Pro month).

---

## #31 follow-up — additive SoundCloud + IOS sources, default off (2026-12-14)

Converged run order item 3 (flagged here as a proposal, per the
additive-gate rule: default behaviour is unchanged).

- `Client::SoundCloud` / `Client::Ios` variants added (not in
  `Client::CHAIN`). `SoundCloudSource`: api-v2 search/resolve by
  URL, numeric id, or free-text query (bare YouTube ids refused
  instantly); web `client_id` scraped from soundcloud.com bundles
  (30-min cache, one 401/403 refresh-retry, no shipped credential);
  transcoding pick progressive → HLS-non-encrypted, preview/DRM
  rejected. `IosSource`: direct `youtubei/v1/player` POST with an
  IOS context, URL-only audio formats, MP4/AAC preferred (DECISION
  #16 spirit), Opus pass keeps the trait default.
- Both append in `default_sources_with_ytdlp` **only** behind
  `INFI_G_SOUNDSCLOUD=1` / `INFI_G_IOS_CLIENT=1`. Default chain
  (cache → WEB_REMIX → ANDROID_VR → yt-dlp) is byte-for-byte the
  previous behaviour when neither is set.
- Senior review surface: chain-position proposal (appended last),
  scrape fragility (SoundCloud bundles), and whether the IOS
  client's URL-only format availability holds live (health-check
  evidence is the follow-up, not assumed here).

Status: implemented additively; report addendum follows.

---

## #30 follow-up — Listen-again shelf + keyless imports (2026-12-14)

Owner-directed completion of the in-progress roadmap items that need
no external registration (Riff patterns, see `docs/riff borrow list.md`):

- B3.3 completion: the Home feed gains a local **Listen again** shelf
  (newest play per track from `play_history`, injected at read time —
  never stored in `browse_cache`, absent with empty history, Home
  only). Charts/moods unchanged.
- B5.3: `YtmLibraryImport` — YouTube Data API v3 liked + own
  playlists with a per-call user access token (browser OAuth minting
  belongs to the future UI shell; token passed per call, never
  stored). Repeated-page-token guard, batched durations.
- B5.4: `SpotifyEmbedProvider` — public playlist import via the
  embed page `__NEXT_DATA__` + its session token for the full list;
  no developer app needed. Client-credentials adapter from B5 stays.
- B5.5: `AppleImportProvider` — albums via iTunes lookup, playlists
  via serialized-server-data page walk; no MusicKit token. Tidal
  remains `not_configured` (no keyless path; registration decision
  still open). Subsonic/Jellyfin were already done in B5.

Status: implemented additively behind existing account status;
scrape fragility is the known cost (typed private/404/429 outcomes,
library untouched on failure — inherited from `import_tracks`).

---

## #32 — Core facade freeze + headless harness gate (B7)

Implemented on owner instruction (no senior DECISION on #32 had been
posted; this entry + the #32 report are the review surface). The
freeze declared in `docs/FACADE-INVENTORY.md` lands here:

- `GroupPage<T>` replaced by concrete `AlbumPage`/`ArtistPage`/
  `PlaylistPage` (identical serde shape); the generic exists nowhere.
- `select_anchor`/`contributors`/`pick_track` demoted to `pub(crate)`.
- Serde derives added to `AccountRecord` and `ScrobbleReport`.
- `Player` command set frozen verbatim (no facade wrapper).
- Harness (`examples/harness.rs`, built pre-freeze) now compiles
  against the frozen surface as the B7.2 gate; it consumed only
  public types before the freeze too.

From this commit, public-surface changes need a new DECISION.
Senior REVIEW acceptance gates U1/M7. Status: implemented, report
on #32 to follow.

---

## #31 follow-up — Last.fm rejected; ListenBrainz default-off (2026-12-15)

Senior decision (relayed by owner): **Last.fm is rejected** — its
Pro-gated API keys (verified: support.last.fm topics 121030/121188,
2026-11) make BYO-key product-dead and an embedded shared secret is
unacceptable for a distributable build. The prepared `lastfm` module
(commit `be86550`) is **removed**; ListenBrainz is the sole
scrobbling backend, optional and **default-off** behind
`INFI_G_LISTENBRAINZ=1` + user token (`ListenBrainzClient::from_env`),
mirroring the additive-source env gates. The embedded-secret
decision, rotation runbook and debt-32 risk entry from the
preparation commit are superseded by this rejection.

Status: implemented in the follow-up commits; live drain
verification with the owner's token recorded in the #31 addendum.

---

## #31/#30 follow-up — Saavn-first measurement + Google OAuth loopback (2026-12-15)

Owner-conditional rule (relayed): make JioSaavn primary **only if**
its average audio beats the current primary. Measured 2026-12-15:

- Melodify's exact lossless call re-verified against its source
  (`POST {worker}/api/lossless/stream-url`, `{quality, song:{id,
  title, subtitle, duration:Double, source}}`) and re-probed
  faithfully: **404 route-not-found** on their worker (twice);
  `api.saavn.dev` DNS unresolved. Lossless is unavailable today —
  the app falls back to its 320 kbps ladder.
- Same-song best-audio bitrates: YouTube (yt-dlp formats) Rick
  Astley AAC 129.5k, Bohemian Rhapsody Opus 132.6k, Billie Jean
  Opus 133.4k (avg ≈131.8k) vs Saavn worker ladder **320 kbps AAC**
  on every matched song. Saavn wins the average-bitrate test where
  it confidently matches.

Implemented accordingly, additively: `SaavnSource` behind
`INFI_G_JIOSAAVN=1` (appended last) / `INFI_G_JIOSAAVN_FIRST=1`
(head of chain). Strict fuzzy match gates (title ≥0.85, artist
≥0.70) because Saavn exposes no ISRC and search top-hits include
covers (probed). Limitation recorded as debt: chain passes only a
track id, so first-position only bites for query-style ids until
resolve becomes metadata-aware.

Also landed: Google OAuth loopback flow (`library::google` +
`examples/youtube_login`) for the B5.3 token minting — Desktop-app
client type is correct; credentials env-only, tokens printed to the
user's terminal only, never stored by us.

Status: implemented behind gates; leave default-off until senior
ruling on chain position.

---

## #32 follow-up — audio presets (post-freeze addition, owner-directed)

The B7 freeze (ab92cb1) gains exactly one public-surface addition by
owner instruction, recorded here as the freeze exception:

- `Player::set_audio_preset(AudioPreset)` / `set_audio_settings` +
  `Command::SetAudioPreset` (internal). Preset values mirror Riff's
  `defaultPresets` exactly: Default, Speed up (orig pitch) 1.35×,
  Speed up (pitch-coupled 1.30×), Slowed + reverb (0.82×, reverb 65,
  echo 15), Nightcore (1.25×, reverb 20), Distortion (75, vol 1.25).
- Implementation in `playback::presets`: pitch-coupled speed via
  resampler ratio (position rescaled by the same factor), orig-pitch
  speed via streaming OLA time-stretch, Schroeder reverb, feedback
  echo, parallel waveshaper distortion. Neutral settings are
  bit-exact passthrough (existing engine behaviour unchanged).
- Known v1 limits: OLA stretch has no correlation search (transient
  smear), no EQ bands (Riff's 3+10-band EQ is a separate follow-up),
  presets apply from the next converted block with DSP state reset.

Status: implemented additively; senior review requested on the
freeze exception.

---

## Search fallback chain extension (Riff-adapted, owner-directed 2026-12-15)

Adopted in adapted form (not wholesale): `SearchService` first-page
paths (`all`, `songs`) gain two stages between the music-filtered
network search and the local FTS fallback:

1. General YouTube search (unfiltered InnerTube search on the same
   session — no yt-dlp spawn as in Riff).
2. iTunes metadata candidates hydrated through general search with
   strict fuzzy gates (title ≥0.85, artist ≥0.70, duration ≤3 s);
   Deezer skipped (its search returns zero rows upstream since at
   least 2026-12-14, verified in B4.3 research).

Local FTS stays last with its preserved-error semantics untouched;
continuation pages remain network-only. Default (healthy-network)
behaviour is identical. Flagged for senior review as a §7 chain
change.

## #32 — Core composition root and binding interface (DECISION 2026-12-16, implemented)

Implemented in the senior's two-step order (reports on #32):

1. `Core` composition root (`68dc3b2`): `Core::open` (plain threads /
   ABI) and `Core::open_async` (any executor) build DB pools, logger +
   tracing + panic hook, one core-owned tokio runtime, sources/
   refresher, player, search/browse, lyrics, metadata, downloads,
   settings, queue restore and the `HealthSchedule` health scheduler.
   Player commands sync and never block; I/O spawns onto the core
   runtime; one bounded 4,096-slot event stream with `Dropped`
   counter. Harness rewritten onto `Core` only (live: all steps ok).
2. JSON-over-C-ABI adapter (exactly five exports; spike-era
   `infi_g_version` removed) + demotion: every non-`Core`,
   non-frozen-type item is `pub(crate)`; `docs/FACADE-INVENTORY.md`
   is the authority for the remaining surface, status FROZEN only
   after senior REVIEW. Recorded exceptions: `test-knob` opens
   `playback`/`library` for the process-isolated integration tests
   and the manual `youtube_login` example (production builds never
   enable it; `required-features` on those targets); `keyless`
   imports unit-tested but dispatch waits on the #30 follow-up.

Preset conditions landed: track-time position under every preset
(exact-seek tests), Performance-tier gate in `Core::player_set_preset`,
Riff MIT licence recorded in `docs/API_DECISIONS.md` (values
reimplemented, no code copied). Search-fallback conditions landed:
general-YouTube results marked (`fallback` flags) and filtered to
60 s-15 min, never above YTM by construction; iTunes gates kept plus
the shared version-marker guard (lyrics G3 + metadata + hydration).
UI spike stays mock-only under `desktop/` until freeze acceptance.
