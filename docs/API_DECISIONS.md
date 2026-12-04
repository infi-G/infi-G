# infi-G — Dependency & License Decisions

Rule from the spec: check the license **before** adding a dependency.
MIT / Apache-2.0 / ISC / BSD / Unlicense can be used and copied from.
LGPL may be linked dynamically only, with a notice in `LICENSES/`.
GPL / AGPL: study only, never copy code.

---

## Project

| Item | Decision |
| --- | --- |
| Project name | infi-G (spec codename: "Nanobeats") |
| Licence | MIT |
| Repo | `infi-G/infi-G` (private until the user says otherwise) |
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
| `symphonia` 0.5.4 | **MPL-2.0** | decode AAC/ALAC/FLAC/MP3/Vorbis/PCM from MP4, ADTS, Ogg, MKV, WAV. File-level copyleft only: used unmodified as a dependency, no code copied. See the licence note below |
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
| Container preference | **MP4/AAC only** (`FormatFilter.container = "mp4"`, `format = "mp4"`) | AAC is the one codec the current decoder definitely plays. Opus is available again once the FFmpeg backend lands |

## Decided 2026-12-03

| Question | Decision | Why |
| --- | --- | --- |
| Platform order | **Windows first**, Android after the desktop player works | no Android SDK on this machine; desktop is verifiable today |
| Windows audio engine | **FFmpeg (`ffmpeg-next`) for decode + WASAPI for output** | FFmpeg handles every codec and streams HTTP directly; WASAPI gives low-latency shared/exclusive output. LGPL: dynamic link only + notice in `LICENSES/` |
| UI name casing | **Infi-G** in window titles, tray tooltips and About; `infi-G` stays the project/crate/log-file name | user choice |
| `refs/` design images | **untracked** | local scratch; the repo stays source-only |
| Streaming resolver crate | `innertube-rs` **0.12.0**, wrapped behind `StreamSource` | matches the spec's pin |

## Pending decisions

| Question | Options | Status |
| --- | --- | --- |
| Android audio engine | Media3/ExoPlayer (Apache-2.0) | open (blocked by SDK) |
| FFI | UniFFI vs JNA vs kotlinx.cinterop | planned: UniFFI |
| Scrobble transport | ListenBrainz first, Last.fm second | decided |

## Notes

- FFmpeg must be dynamically linked (LGPL) and shipped with a notice; see
  spec `27d. The LGPL Compliance Notice`.
- `symphonia` is MPL-2.0, which the spec's allow-list does not name. It is not
  GPL/AGPL, it is linked (not copied) unmodified, and MPL's file-level
  copyleft does not reach our MIT code. **Flagged for the user to confirm**;
  the LGPL FFmpeg backend is the alternative if MPL is unacceptable.
- No dependency is added without an entry in this file.
