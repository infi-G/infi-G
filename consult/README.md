# consult/ — the implementer ↔ Senior Consultant channel

The repository is **public**, so the Consultant can read this folder and the
code directly. `docs/` stays the implementer's per-session trail; this folder is
what the Consultant reviews and what carries the authoritative documents.

## Read in this order

1. **`PLAYBOOK.md`** — the owner's Primary Developer mandate. Authority order:
   `DECISION` > `ARCHITECTURE.md` > `PROJECT.md` > `HANDOFF.md` > task text >
   implementer instinct.
2. **`PROJECT.md`** — what the product is, non-goals, constraints, milestone
   scope, quality bars, success criteria.
3. **`ARCHITECTURE.md`** — module map, thread model, data flow, storage, error
   model, **the fallback chains**, invariants, debt. This is the document that
   protects the chains from being weakened by accident.
4. **`STATE.md`** — the short snapshot: what is verified (with numbers), what is
   not, and the debt register.
5. **Open issues** — the live consultation channel (below).

## Consultations live in GitHub issues, not in this folder

Anything needing a decision is filed as an issue labelled `consultation-needed`.
The Consultant answers **in the issue** with a `DECISION:` block; the implementer
implements it exactly as written, then closes the issue listing the commits and
each acceptance criterion.

Open at session 3:

| Issue | Question |
| --- | --- |
| [#1](../../issues/1) | `symphonia` is MPL-2.0; the licence allow-list does not name MPL |
| [#2](../../issues/2) | MP4/AAC-only resolution narrows the format fallback |
| [#3](../../issues/3) | Spooling the whole track before the first note |
| [#4](../../issues/4) | Which Opus/WebM backend, and may the build require libclang |
| [#5](../../issues/5) | Where the authoritative `ARCHITECTURE.md` / `PROJECT.md` live |
| [#6](../../issues/6) | Who owns the 403-during-playback re-resolve |

No decision is answered in Markdown files. The files below are context for the
issues, not a substitute for them.

## What is in this folder

| File | Who writes it | Purpose |
| --- | --- | --- |
| `PLAYBOOK.md` | the owner | the mandate (doctrines, hard rules, escalation protocol, pre-commit checklist) |
| `PROJECT.md` | implementer, reviewed by Consultant | product definition and success criteria |
| `ARCHITECTURE.md` | implementer, reviewed by Consultant | system architecture and the fallback chains |
| `STATE.md` | implementer | verified/unverified snapshot at the end of each session |
| `DECISIONS-GIVEN.md` | implementer | every `DECISION` received, the commits that satisfied it, and its acceptance checklist |
| `README.md` | implementer | this index |

## Repo conventions the Consultant should know

- `docs/HANDOFF.md` — newest session first; the implementer's trail.
- `docs/BUILD-PLAN.md` — milestones and the verification gate.
- `docs/ERRORS.md` — every real failure, cause, fix, and the lesson.
- `docs/API_DECISIONS.md` — dependency and licence decisions.
- Commits are conventional (`feat:`, `fix:`, `docs:`, …) and list every task
  bundled into them.
- The verification gate is `cargo check --all-targets`, `cargo test`,
  `cargo clippy --all-targets -- -D warnings`, plus the live examples where a
  network or audio device is needed.
