# Consultations open — awaiting `DECISION`

Written by the implementer in the playbook's issue-template format. Each entry
needs one decision before the related work can continue. Answered entries move
to `DECISIONS-GIVEN.md` with the commit(s) that implemented them.

Status: **Q1–Q6 open** (all raised 2026-12-03, session 3).

---

## Q1 — `symphonia` is MPL-2.0 and the licence allow-list does not name MPL

### Problem
The playback engine decodes with `symphonia` 0.5.4, which is **MPL-2.0**. The
project rule is "MIT / Apache-2.0 / ISC / BSD / Unlicense may be used and copied
from; LGPL may be linked dynamically with a notice; GPL/AGPL is study-only."
MPL is none of those. It is file-level copyleft: linking it unmodified does not
reach our MIT code, and we do not modify it. But the allow-list was written by
the project owner, so the implementer will not treat silence as permission.

### Context
`ffmpeg-next` (LGPL, dynamic) was the original plan but its sys crate runs
bindgen at build time and needs libclang, absent here (`docs/ERRORS.md` E-007).
The LGPL FFmpeg 9.1 shared build is already fetched into gitignored
`vendor/ffmpeg` (headers + import libs + DLLs), so switching is a build-config
change, not a download. Decoding currently handles AAC (itag 140), which is
what YouTube Music serves for every track sampled; Opus/WebM is not decodable
by symphonia 0.5.

### Approaches Considered
1. **Keep symphonia (MPL-2.0), record the licence in `api_decisions` and ship a
   notice.** Pros: pure Rust, no DLLs, reproducible builds, works on a clean
   machine, no libclang. | Cons: one non-allow-listed licence; Opus still
   unsupported until a second backend. | Reversibility: Two-Way (decoder is
   behind `DecodedStream`). | Long-term cost: one extra notice file.
2. **Switch to FFmpeg now (LGPL, dynamic).** Pros: every codec including Opus,
   matches the original plan and the notes. | Cons: needs libclang (~700 MB
   LLVM) or a hand-written FFI surface; DLL packaging + LGPL notice; build
   breaks on machines without the toolchain. | Reversibility: One-Way for the
   build setup, Two-Way for the code. | Long-term cost: native dependency in
   every developer's and CI's environment.
3. **Symphonia now, FFmpeg later as a second backend behind the same trait.**
   Pros: unblocks M1 today and keeps the original plan alive. | Cons: two
   decode paths to maintain eventually. | Reversibility: Two-Way. | Cost: a
   trait boundary in `playback::decoder`.

### Fallback Impact
No fallback is removed. Option 1/3 leave the format chain narrower than the
notes intend (see Q2); option 2 widens it.

### Recommended Approach
Option 3. It is what the code already does structurally: `DecodedStream::open`
is the only entry point, so a `decode::Backend` trait can sit above it.

### Specific Question
Is MPL-2.0 acceptable as a linked, unmodified dependency under the project's
licence policy — and must the notice live in `LICENSES/`?

### Constraints
MIT project, no GPL/AGPL code copied. FFmpeg, if used, must be dynamically
linked with a notice (spec §27d). No new native toolchain requirement without
sign-off.

---

## Q2 — MP4/AAC-only resolution narrows the automatic format fallback

### Problem
Both InnerTube clients now request `container = "mp4"` / `format = "mp4"`
(`core/src/streaming/innertube.rs`). That was necessary because the decoder
cannot play the Opus/WebM stream `WEB_REMIX` prefers. It means: if a track has
no AAC format, resolution fails even though a playable-by-someone URL exists.
Per the Fallback-Faith doctrine this is a weakening of the format chain and
must not have been decided by the implementer alone.

### Context
Measured: the default (no container filter) resolution returns an Opus/WebM URL
and the decoder rejects it with `unsupported codec`. YouTube Music serves AAC
(itag 140/139/141) for every track sampled. The alternative — decode Opus — is
Q1/Q4.

### Approaches Considered
1. **Keep MP4/AAC-only until an Opus-capable decoder exists.** Pros: playback
   works today, no half-broken format. | Cons: silent narrowing; a rare
   AAC-less track fails at resolve instead of at decode. | Reversibility:
   Two-Way. | Cost: one filter constant.
2. **Resolve the best format, then fall back per-format at play time**
   (`ResolveChain` returns a list: try AAC, then Opus if a decoder exists).
   Pros: restores the chain's intent, degrades gracefully. | Cons: needs
   decoder capability detection and a play-time retry loop. | Reversibility:
   Two-Way. | Cost: a `Format` vector in the resolve result.
3. **Revert to no container filter** and accept "unsupported codec" on most
   tracks. Pros: none. | Cons: breaks the default path.

### Fallback Impact
This is the core of the question: option 1 narrows the chain, option 2 restores
it. Nothing is removed either way.

### Recommended Approach
Option 2, but only after Q1 is answered, because the second candidate is only
useful with an Opus decoder.

### Specific Question
Approve option 1 as an explicit, documented, temporary narrowing (with the debt
and repayment trigger recorded), or require option 2 before M1 is called done?

### Constraints
Guest mode must stay fully functional; a user should never get "no format" when
a playable format exists that another decoder could handle.

---

## Q3 — Spooling the whole track before the first note

### Problem
`DecodedStream::open` downloads the entire track to a temp file, then decodes
from disk. Playback therefore starts after a full download (3.4 MB ≈ 6 s on
this machine's link, ≈ 0.5 s on a normal home connection). The alternative is
progressive play-while-downloading.

### Context
Three measured findings forced this (`docs/ERRORS.md` E-009): the CDN ends a
body after ~1 s of audio; the MP4 demuxer refuses `SeekFrom::End` support
poorly and otherwise scans the whole file anyway; and every demuxer seek over
HTTP cost ~200 ms. With network seeking, opening took 20–60 s. Spooled: open is
one sequential pass, decode 81× realtime, seek 0 ms.

### Approaches Considered
1. **Keep spool-then-play.** Pros: simple, deterministic, instant seeks,
   immune to CDN chunking. | Cons: start latency equals download time; disk
   use; a 3-hour set spools ~170 MB. | Reversibility: Two-Way. | Cost: worst-
   case wait.
2. **Progressive spooling:** download thread writes the file, decoder waits for
   the byte range it needs. Pros: first note in ~1 s, same local seeks after.
   | Cons: needs a synchronisation layer and a policy for "decoder asked for a
   byte we have not downloaded yet"; MP4 index-at-end may need a tail-first
   fetch. | Reversibility: Two-Way. | Cost: one more thread and a wait/notify
   path.
3. **True HTTP range streaming with an in-memory window.** Pros: no disk.
   | Cons: measured 20–60 s to open (round trips per demuxer seek). | Requires:
   a much better HTTP layer. Not recommended.

### Fallback Impact
None directly; a slow primary path is a UX failure, not a chain failure.

### Recommended Approach
Ship option 1 for M1, then option 2 as the next playback milestone item,
before M4.

### Specific Question
May M1 be marked complete with option 1, with progressive spooling scheduled
as an explicit M1.5 item?

### Constraints
60 fps UI must never block on I/O; start latency is a stated product concern.

---

## Q4 — When does the FFmpeg backend land (and how do we build it)?

### Problem
The LGPL FFmpeg shared build is vendored but unlinked. Linking it requires
libclang for `ffmpeg-sys-next` (bindgen) or a hand-written FFI subset. That is
a build-environment dependency for every contributor and for CI.

### Context
`vendor/ffmpeg` holds headers, `*.lib` import libraries and the DLLs (FFmpeg
9.1, LGPL, shared). `ffmpeg` CLI is installed system-wide for M6 transcoding, so
downloads/transcodes are unblocked regardless of this question.

### Approaches Considered
1. **Hand-written minimal FFI** (avcodec/avformat/swresample, ~200 LOC of
   declarations). Pros: no libclang, no bindgen, only the symbols we use.
   | Cons: unsafe, manual maintenance, easy to get wrong across FFmpeg majors.
   | Reversibility: Two-Way. | Cost: maintenance.
2. **`ffmpeg-next` + documented LLVM requirement.** Pros: idiomatic, maintained
   upstream. | Cons: every build needs libclang; CI must install LLVM.
   | Reversibility: Two-Way but sticky. | Cost: environment bloat.
3. **Stay pure Rust; add an Opus decoder crate** (e.g. `symphonia` with its
   Opus feature set, or `opus` bindings). Pros: no FFmpeg at all. | Cons:
   container support (WebM) is the hard part, not the codec.
   | Reversibility: Two-Way. | Cost: unknown.

### Fallback Impact
A second decoder widens the format chain (Q2 option 2 becomes possible). No
existing fallback is weakened.

### Recommended Approach
Option 1 or 3, decided by whether WebM demuxing is needed (it is, for the
ANDROID_VR client). Leaning option 2 with LLVM pinned in the dev environment,
because the third-party maintenance is worth more than our unsafe surface.

### Specific Question
Which backend is authorised for the Opus/WebM fallback, and may the build
require libclang?

### Constraints
LGPL dynamic linking only, with a notice; no GPL code; builds must not silently
depend on a machine-specific toolchain.

---

## Q5 — `ARCHITECTURE.md` and `PROJECT.md` do not exist

### Problem
The playbook's precedence order and the Fallback-Faith doctrine both point at
`ARCHITECTURE.md`, and the session checklist starts by reading `PROJECT.md`,
`HANDOFF.md`, `ARCHITECTURE.md`. The repo has `docs/HANDOFF.md`,
`docs/BUILD-PLAN.md`, `docs/ERRORS.md`, `docs/API_DECISIONS.md` — no
`ARCHITECTURE.md`, no `PROJECT.md`.

### Context
Fallback chains currently live in three places: the spec notes (not in the
repo), `docs/BUILD-PLAN.md` (milestone prose), and code
(`Client::CHAIN`, `StreamSource`). There is no single document a reviewer can
cite.

### Approaches Considered
1. **Create `ARCHITECTURE.md`** containing: module map, data flow, the four
   fallback chains (resolve, lyrics, metadata, playback), invariants (cache TTL,
   error classification, dual pools), and the dependency boundaries.
   Pros: one source of truth; satisfies the playbook. | Cons: writing it is a
   task of its own. | Reversibility: Two-Way.
2. **Rename/alias existing docs** (`BUILD-PLAN.md` → sections of
   `ARCHITECTURE.md`). Pros: no duplication. | Cons: rewrites a working trail.
3. **Declare `docs/` equivalent to the playbook's file names** and stop
   referring to `ARCHITECTURE.md`. Pros: zero work. | Cons: contradicts the
   playbook's precedence order.

### Fallback Impact
Documentation only, but it is the document that protects the chain from being
weakened by accident.

### Recommended Approach
Option 1, written from the code (not from memory), reviewed once by the
Consultant.

### Specific Question
Approve creating `docs/ARCHITECTURE.md` (plus a short `PROJECT.md`), or
officially map the playbook names onto the existing `docs/` set?

### Constraints
The trail must let a 2am maintainer reconstruct state without the implementer.

---

## Q6 — Who owns the 403-during-playback re-resolve?

### Problem
`ResolveChain::refresh` exists (invalidate the cache row, resolve again) and is
tested, but nothing calls it: when a stream URL dies mid-track the engine emits
`PlayerEvent::Failed` and stops. The spec says a 403 during playback is a cache
miss, not a track failure. Wiring that is a control-flow decision that touches
the fallback chain.

### Context
The engine (`core/src/playback/engine.rs`) has no network access by design: it
receives a URL and plays it. `ResolveChain` lives in `streaming`, needs the
track id, and is async while the engine is a blocking thread.

### Approaches Considered
1. **Engine asks a callback for a fresh URL** (`Arc<dyn StreamRefresher>`),
   supplied by the caller that owns the chain. Pros: engine stays network-free
   in tests; re-resolve happens where the track id is known. | Cons: one more
   trait to pass in. | Reversibility: Two-Way.
2. **Caller listens for `Failed` and reloads** the player with a refreshed URL.
   Pros: no engine change. | Cons: playback state churn, position loss, the UI
   has to encode retry policy. | Reversibility: Two-Way.
3. **Engine runs a tokio handle** and calls the chain directly. Pros: one place
   to look. | Cons: async runtime inside the audio thread; harder tests.

### Fallback Impact
This *is* the fallback path for expired URLs; option 2 makes the caller
responsible for it, which risks the chain being forgotten by a future UI.

### Recommended Approach
Option 1, with the refresher returning the new URL plus the position to resume
at.

### Specific Question
Approve option 1, and confirm that a re-resolve must resume at the current
position rather than restarting the track?

### Constraints
Engine must remain testable without network; expired URLs must never surface to
the user as "track unavailable".
