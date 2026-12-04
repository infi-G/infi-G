# infi-G

A free, open-source music player for Windows and Android. Rust core +
Compose Multiplatform UI. MIT licensed, no accounts required.

**Status:** early. Core has resolve, Windows playback, queue and search; no UI
shell yet. Review channel: [`consult/README.md`](consult/README.md).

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
