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
| `tokio` | MIT | async runtime |
| `reqwest` 0.12 (blocking) | MIT/Apache-2.0 | ranged HTTP for spooling stream URLs; the blocking client runs on the engine thread |
| `sqlx` | MIT/Apache-2.0 | SQLite, embedded migrations |
| `moka` | MIT/Apache-2.0 | in-memory cache layer |
| `serde` / `serde_json` | MIT/Apache-2.0 | FFI/DB payloads |
| `chrono` | MIT/Apache-2.0 | log timestamps |
| `thiserror` | MIT/Apache-2.0 | error display |
| `tracing` | MIT | structured logging for libraries |
| `innertube-rs` 0.12.0 (**vendored**, `vendor/innertube-rs`) | MIT | spec pin; one local patch adds `.http1_only()` to its reqwest builder (E-005). License file kept in the vendor dir |
| `symphonia` 0.5.5 (lock) | **MPL-2.0**, approved unmodified | decode AAC/ALAC/FLAC/MP3/Vorbis/PCM from MP4, ADTS, Ogg, MKV, WAV. File-level copyleft: used unmodified, no code copied; notice + full text in `LICENSES/` |
| `opus-decoder` =0.1.1 (**vendored**, `vendor/opus-decoder`) | MIT OR Apache-2.0 | pure-Rust Opus decoder for the WebM fallback (DECISION #4). Pinned; wrapped in-house. One local patch computes the anti-collapse mask in `u32` (DECISION #10, E-011); `PATCHES.md` in the vendor dir |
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
| Container preference | **MP4/AAC only, temporary** (`FormatFilter.container = "mp4"`, `format = "mp4"`) | AAC is the codec the decoder plays today. Approved as an explicit narrowing by the owner on 2026-12-04; expires **before M4 starts**, when the candidate-list fix (#2) and the Opus decoder (#4) land. See the container note below |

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

## Container note (issue #2, temporary)

The MP4/AAC filter is an approved, temporary narrowing, not the design. It
stays only until the format chain returns a candidate list (AAC first, Opus
second) and an Opus decoder exists — both due before M4 starts. The debt row in
`consult/STATE.md` carries that trigger.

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
  the only patched crates are `innertube-rs` and `opus-decoder`.

## Opus decoder (issue #4, DECISION #4)

`opus-decoder = "=0.1.1"` (workspace and `core`), pinned exactly so a patch
bump is a reviewed change rather than a silent `cargo update`.

- **Licence:** `MIT OR Apache-2.0`, both already allow-listed; the MIT option is
  elected. Its only dependency is `thiserror` (MIT OR Apache-2.0), already in
  the tree.
- **No native toolchain:** pure Rust, `#![forbid(unsafe_code)]`, no FFmpeg, no
  LLVM/libclang, no cmake. Nothing in the build changed.
- **Role:** decode Opus packets that symphonia's Matroska demuxer hands over.
  Symphonia stays the demuxer and the AAC/FLAC/MP3 decoder; the wrapper lives in
  `core/src/playback/opus.rs` and returns interleaved `f32`.
- **Conformance:** `core/tests/opus_conformance.rs` (committed 100 s fixture,
  180 KB, generated with the `ffmpeg` CLI, plus a 6 s transient-rich tone-burst
  fixture, 152 KB, that reaches a short-block count above 8) plus
  `core/tests/opus_throughput.rs`. `ffmpeg` is a development tool for the
  reference decode, never a build dependency. The gate run sets
  `INFI_REQUIRE_FFMPEG=1`, which turns a missing `ffmpeg` into a failure instead
  of a silent skip.
- **Vendored patch (DECISION #10, E-011):** `vendor/opus-decoder` is the
  crates.io 0.1.1 archive (SHA-256
  `15ae32c275dabb0cd2c863460bf349e9abc3568ba2abf0f9eb7b7d2edeeed07e`) with one
  change in `src/celt/vq.rs`: `extract_collapse_mask` computes the mask in
  `u32` and stores the low byte, as libopus does with `unsigned` /
  `unsigned char`. `[patch.crates-io]` points at it; the `=0.1.1` pin is
  unchanged. Release builds enable `overflow-checks` for this crate, so a
  wrapping shift cannot pass silently again. `vendor/opus-decoder/PATCHES.md`
  states the change; `docs/upstream/opus-decoder-vq-mask.md` is the ready-to-file
  upstream report (the owner decides whether to file it).
  **Removal trigger:** delete `vendor/opus-decoder` and the `[patch]` entry once
  an upstream release contains the fix and the whole conformance gate
  (including the transient fixture) passes unpatched. Any further decoder panic,
  or a real-music divergence that breaks the gate, moves Opus to a hold through
  a new DECISION (and owner sign-off to extend the #2 narrowing).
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
