# infi-G

A free, open-source music player for Windows and Android. Rust core +
Compose Multiplatform UI. MIT licensed, no accounts required.

**Status:** early backend. Core has resolve, progressive Windows playback (AAC
and Opus), queue and four-group search; no UI shell yet. Backend track B1–B7
runs first (see `docs/BUILD-PLAN.md`). Review channel:
[`consult/README.md`](consult/README.md).

## Layout

```
core/     Rust core crate (infi-g-core)
  src/    error model, quality tiers, logging, SQLite
  migrations/
docs/     handoff, build plan, error log, dependency decisions
refs/     design references (scratch)
```

## Build

```bash
cd core
cargo check
cargo test
```

## Docs

- `docs/HANDOFF.md` — current state and next steps (read first).
- `docs/BUILD-PLAN.md` — milestones M0–M8.
- `docs/ERRORS.md` — errors and their fixes.
- `docs/API_DECISIONS.md` — dependencies and licences.
- `consult/README.md` — Senior Consultant channel: authoritative architecture,
  project definition, state, and the decisions given.
- `LICENSES/` — third-party notices.
