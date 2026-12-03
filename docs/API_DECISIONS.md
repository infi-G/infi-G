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
| `reqwest` (planned) | MIT/Apache-2.0 | one shared HTTP client, per spec |
| `sqlx` | MIT/Apache-2.0 | SQLite, embedded migrations |
| `moka` | MIT/Apache-2.0 | in-memory cache layer |
| `serde` / `serde_json` | MIT/Apache-2.0 | FFI/DB payloads |
| `chrono` | MIT/Apache-2.0 | log timestamps |
| `thiserror` | MIT/Apache-2.0 | error display |
| `tracing` | MIT | structured logging for libraries |
| `innertube-rs` 0.12.0 (**vendored**, `vendor/innertube-rs`) | MIT | spec pin; one local patch adds `.http1_only()` to its reqwest builder (E-005). License file kept in the vendor dir |
| `ffmpeg-next` | LGPL-2.1+ (dynamic) | decode AAC/Opus/Vorbis/FLAC/MP3; **not yet addable**: no FFmpeg dev headers/libs on this machine (E-007) |
| `wasapi` | MIT/Apache-2.0 | low-latency Windows output, shared or exclusive mode |

## Rejected / not used

| Item | Reason |
| --- | --- |
| `tracing-appender` | replaced by hand-rolled rotation: exact size/file-count/error-mirror rules from the spec |
| single SQLite pool | 23× worse P99; spec requires 1 writer + N readers |
| `sysinfo` | detection takes RAM/cores/GPU as plain parameters instead |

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
- No dependency is added without an entry in this file.
