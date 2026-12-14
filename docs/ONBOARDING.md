# Onboarding — starting cold on a fresh machine

Read this once, then everything else lives where this file points. Process and
authority: `consult/IMPLEMENTER.md` and `consult/PLAYBOOK.md`.

## 1. What this is

infi-G: a YouTube Music client. A Rust core (`core/`) does streaming, storage
and playback; a Compose Multiplatform UI comes later. Windows first; MIT for
this project, permissive licences only for dependencies.

## 2. Directories and key files

| Path | What it is |
| --- | --- |
| `core/` | the whole engine: `src/` (library), `examples/` (live probes), `tests/` (Opus conformance gate + `fixtures/`) |
| `core/src/streaming/` | InnerTube clients, resolve chain, stream cache, refresh adapter, search |
| `core/src/playback/` | spooler/decoder, Opus wrapper, resampler, cpal output, engine thread, queue |
| `core/src/db/` | SQLite (sqlx, WAL, embedded migrations) and local FTS5 search |
| `consult/` | the Senior Consultant channel: mandate, architecture, project, state, decisions, this repo's process |
| `consult/spec/` | the owner's original notes (read-only; the owner adds them) |
| `docs/` | the implementer's trail: handoff, build plan, errors, API decisions, this file |
| `LICENSES/` | full texts and `NOTICE` for every non-MIT component |
| `vendor/innertube-rs/` | vendored `innertube-rs` 0.12.0 with one local HTTP/1.1 patch |
| `vendor/ffmpeg/` | local LGPL FFmpeg build — **gitignored, absent by default**, unused |
| `tools/` | local MCP tooling, not part of the product |
| `refs/` | design-reference images (tracked; see §8) |
| `AGENTS.md` | the 15-line entry point |
| `Cargo.toml` | workspace: dependency versions, the `innertube-rs` patch |
| `mcp.json` | local MCP servers with API keys — **gitignored, never commit** |

## 3. Toolchain (exact, this machine)

| Tool | Version | Notes |
| --- | --- | --- |
| rustc | 1.99.1 (58cf8f9c3 2026-10-13) | `x86_64-pc-windows-msvc`, stable, the only toolchain installed |
| cargo | 1.99.1 (5f94df478 2026-08-27) | workspace resolver 2 |
| MSVC | VS Build Tools linker via the MSVC target | `cl.exe` is **not** on the Git Bash `PATH`; you do not need it, `cargo` finds the linker itself |
| ffmpeg CLI | 9.0.2-full_build-www.gyan.dev | **CLI only**, used by the Opus conformance tests and for fixture/reference generation. Required by the gate: set `INFI_REQUIRE_FFMPEG=1` (§4) |

Deliberately absent: **libclang / LLVM** (nothing needs it), **FFmpeg
development libraries** (E-007), **Android SDK** (`ANDROID_HOME` empty, E-002).
Do not install any of them to "fix" a build; the design avoids them.

## 4. Commands

Run everything from the repository root unless a line says otherwise. Bash
syntax works on Windows here (Git Bash), so `cd /c/Users/aryan/Documents/infi-G`.

```bash
cd /c/Users/aryan/Documents/infi-G

# Tier 1 - before every push. No separate `cargo check`: clippy compiles the
# same code and fails on the same errors (DECISION #17).
cargo clippy --all-targets -- -D warnings
cargo test --lib <changed modules>            # e.g. playback::decoder

# Path-triggered extras (full table in consult/IMPLEMENTER.md):
INFI_REQUIRE_FFMPEG=1 cargo test --test opus_conformance --test opus_throughput --test opus_mutation
cargo test --lib playback::engine             # only for device-opening paths

# Tier 2 - before every IMPLEMENTATION REPORT, in the working tree:
cargo clippy --all-targets -- -D warnings
INFI_REQUIRE_FFMPEG=1 cargo test
# then the same two commands in a fresh clone at the pushed SHA, with its own
# CARGO_TARGET_DIR (never the working tree's), and cite the SHA and wall times.

# Tier 3 - end of every phase and on any dependency version change:
# Tier 2 in a fresh clone with an EMPTY target directory.

# Live resolver health check (network; run by hand, never CI) - writes the
# [health] lines to INFI_G_LOG_DIR and prints the report as JSON (DECISION #19).
INFI_G_LOG_DIR=target/tmp/health cargo run --example health
```

Tier definitions, the path-trigger table and the heavy-job rule are in
`consult/IMPLEMENTER.md` (GATE TIERS). One cargo invocation or probe at a time
per target directory; a run taken while the host was busy is contaminated and is
repeated.

**Log locations.** Examples that build a `LogWriter` write `infi-g.log`
(all admitted levels) and `errors.log` (ERROR entries, plus WARN mirrored
from `tracing` events) under `INFI_G_LOG_DIR`. `tracing` events are routed
into the same files by `logging::install_tracing` (DECISION #26): project
targets at INFO and above reach `infi-g.log`, ERROR/WARN also reach
`errors.log`, DEBUG/TRACE are dropped at the default INFO installation, and
foreign targets are capped at WARN. The `play`, `health` and `browse`
examples install it; the app shell installs it at M7.

The Opus conformance tests need the `ffmpeg` CLI for the reference decode. With
`INFI_REQUIRE_FFMPEG=1` a missing `ffmpeg` **fails** the test with
`INFI_REQUIRE_FFMPEG=1 but the ffmpeg CLI is not on PATH: this run is not a
gate`; without it they print `SKIPPED` and pass, so a plain `cargo test` is not
a conformance run.

**CI (DECISION #20).** `.github/workflows/ci.yml` runs on every push to `main`
and every pull request: one `windows-latest` job with both clippy runs and
`cargo test`, with the device-opening tests named in
`.github/ci-skip-device-tests.txt` skipped and the executed count printed.
After every push, check the CI result of that SHA; a red run is fixed forward in
the same session. CI does not replace Tier 2 — the local run stays required, and
an IMPLEMENTATION REPORT cites the CI run URL next to it. The runner has no
audio device, so those tests (and any test added under "local-only timing")
are covered locally only.

Dev and test builds use `debug = "line-tables-only"` (DECISION #17): a backtrace
keeps `file:line`, and the rest of the debug information is dropped. The release
profile is unchanged.

Live examples — each writes `infi-g-smoke.db` in the current directory (gitignored):

| Command | Needs | Prints |
| --- | --- | --- |
| `cargo run --example resolve -- <trackId>` | network | which client won, URL host, cache TTL |
| `cargo run --example play -- <trackId> [seconds] [seekMs]` | network + **audio device** | `loaded: … s at 48000 Hz, 2 ch`, position over time, `seek -> 90.0 s` |
| `cargo run --example probe` | network | why the InnerTube session failed, cause chain |
| `cargo run --example search -- <query>` | network | suggestion hits and the four result groups |

`play` is the only way to prove sound actually reaches the device, and even it
cannot prove a human heard it. No UI exists yet, so nothing is verified through
Compose.

## 5. Environment quirks that will bite you

1. **E-001** — a space in the absolute path breaks shell-launched MCP servers.
   Keep the clone at a path without spaces.
2. **E-002** — no `ANDROID_HOME`, no SDK: never claim an Android build passed.
3. **E-003** — sqlx migrations are embedded in the binary; do not read `.sql`
   files at runtime.
4. **E-005** — YouTube resets HTTP/2 from this client stack; the vendored crate
   forces HTTP/1.1. Do not remove that patch.
5. **E-006** — `client_name` must be set **per request**; mutating the shared
   session leaves a mismatched version/UA and every `/player` call 404s.
6. **E-007** — only the `ffmpeg` CLI exists; `ffmpeg-next` cannot build
   (`no libclang`, no headers). Decoding is pure Rust by design.
7. **E-008** — `cpal` does not convert sample formats or rates; a 44.1 kHz track
   on a 48 kHz device needs our own resampler.
8. **E-009** — the CDN ends response bodies early, so the spool reopens ranged
   requests; and `reqwest::blocking` must not be created, used or dropped inside
   a tokio runtime.
9. **E-010** — four concurrent InnerTube parsers overflowed a 1 MB stack; search
   spawns each group on a larger stack. Keep that shape.
10. **Windows console** mangles UTF-8 output (`§`, `—` show as `?`); the files
    are fine, the terminal is not.
11. **E-012 — a CRLF checkout looks dirty but is not.** If `git status` lists
    every file as modified with equal insertions and deletions, the worktree is
    CRLF and the index is LF. Fix with `git config core.autocrlf true`; do not
    commit the "changes". `--ignore-cr-at-eol` proves it; `--name-only` keeps
    listing the files, so do not trust that count.

## 6. Never touch

- `consult/PLAYBOOK.md` — the owner's mandate. It is law, and it is not ours to
  edit, reformat or "improve".
- `consult/spec/` — the owner's original notes. Read-only; the owner writes
  them. Commit them verbatim when added.
- `vendor/innertube-rs/` and the `[patch.crates-io]` entry — the HTTP/1.1 patch
  is what makes YouTube answer at all (E-005). A change here needs a DECISION.
- `LICENSES/` contents — the texts and `NOTICE` are compliance artefacts.
- Anything secret: `mcp.json`, `.env*`, tokens pasted anywhere. Assume any token
  that has ever appeared in chat is revoked, and never write one to disk.

## 7. Where things live

| Question | Document |
| --- | --- |
| What am I allowed to do, and how do I report? | `consult/IMPLEMENTER.md` |
| What is decided, and what is still open? | GitHub issues labelled `consultation-needed`; rulings in `consult/DECISIONS-GIVEN.md` |
| What does the system look like? | `consult/ARCHITECTURE.md` (module map, chains, invariants) |
| What is the product, and what is in scope? | `consult/PROJECT.md` |
| What is verified, with numbers? | `consult/STATE.md` |
| What happened last session, and what is next? | top of `docs/HANDOFF.md` |
| Why did this fail before? | `docs/ERRORS.md` (every entry has an E-number) |
| Why is this dependency here, and under what licence? | `docs/API_DECISIONS.md`, `LICENSES/NOTICE` |
| What milestone are we in? | `docs/BUILD-PLAN.md` |

## 8. Design inspiration

The UI direction came from these references. Both files are the same mockup: a
dark three-screen music player with a lime accent, gradient background, rounded
playlist cards and a bottom tab bar.

| File | Platform | What it shows | Source |
| --- | --- | --- | --- |
| `refs/dribbble-music-player-dark.png` | **Dribbble** | full-size original: home, now playing, my music | page URL not recorded — do not guess one |
| `refs/preview.png` | **Dribbble** | 1000×750 preview of the same mockup | same |

Rules for a second agent:

- Any new design reference is saved into `refs/` **with the platform in the
  filename** (`dribbble-…`, `behance-…`, `mobbin-…`), and gets a row in the
  table above naming the platform and, if known, the page URL.
- If the platform or the artist is unknown, write "unknown" rather than
  inferring it from the picture.
- These images are inspiration, not a specification. Screens, states and copy
  come from `consult/PROJECT.md` and the owner's notes.
