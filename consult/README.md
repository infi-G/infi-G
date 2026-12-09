# consult/ — the implementer ↔ Senior Consultant channel

## File names in `PLAYBOOK.md`

The mandate refers to documents by bare name. In this repository they mean:

| Bare name in the mandate | Actual path |
| --- | --- |
| `ARCHITECTURE.md` | `consult/ARCHITECTURE.md` |
| `PROJECT.md` | `consult/PROJECT.md` |
| `HANDOFF.md` | `docs/HANDOFF.md` |

`consult/ARCHITECTURE.md` and `consult/PROJECT.md` are the **only**
authoritative copies. No mirror of either exists anywhere in the repository, and
none may be created: two copies drift, and the stale one gets obeyed
(DECISION on issue #5, 2026-12-04).

**Same-commit rule.** A commit that changes anything described in
`ARCHITECTURE.md` §3 (module map), §7 (fallback chains) or §8 (invariants), or
that implements a DECISION touching them, must update
`consult/ARCHITECTURE.md` in the same commit. After the DECISION is recorded,
this document is the standing truth.

The repository is **public**, so the Consultant can read this folder and the
code directly. `docs/` stays the implementer's per-session trail; this folder is
what the Consultant reviews and what carries the authoritative documents.

## For an implementer, in this order

0. **`IMPLEMENTER.md`** — role, channel, session start, implementing a
   decision, reporting, escalating, and the shift rules shared by
   `deepseek-main` and `deepseek-opencode`. Then
   [`docs/ONBOARDING.md`](../docs/ONBOARDING.md) on a fresh machine, then the top
   of [`docs/HANDOFF.md`](../docs/HANDOFF.md) (`ACTIVE AGENT` and
   `Current task`), then the five documents below.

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
implements it exactly as written, records it in `DECISIONS-GIVEN.md` with its
commits, and closes the issue listing each acceptance criterion.

Open (2026-12-09): [#14](../../issues/14) is the mid-track seek position found
by the #4 check; [#4](../../issues/4) and [#12](../../issues/12) stay open on it.
[#13](../../issues/13) is closed completed. The next backend item (B1.2, the
AAC-first candidate list) waits for the next `DECISION`; nothing else is in
flight.

Answered (ruling recorded in `DECISIONS-GIVEN.md`):

| Issue | Ruling |
| --- | --- |
| #1 | MPL-2.0 approved for unmodified dependencies; allow-list amended |
| #2 | MP4/AAC narrowing approved as temporary, repay before M4 |
| #3 | Spool-then-play approved for M1; progressive spooling is M1.5 |
| #4 | Pure-Rust Opus via `rusty-opus` 1.2.1 (DECISION #12, replacing the vendored `opus-decoder`); no FFmpeg, no libclang |
| #5 | `consult/` holds the only authoritative architecture and project docs |
| #6 | Refresher is mandatory and returns only a URL; the engine owns resume |
| #7 | An exhausted chain is Transient unless every client lacked AAC; classified from all failures |
| #8 | `Stop`, `Pause` and `Load` are answered on a cancellable loader thread (M1.5) |
| #9 | Opus seek placement within one packet is accepted; the reported position is exact (mid-track case fixed by #14) |
| #10 | The `opus-decoder` 0.1.1 panic was fixed by the vendored patch, then retired by #12 |
| #11 | `Play`/`Seek`/`Pause`/`SetVolume` issued during a load are remembered, latest wins |
| #12 | Swap to `rusty-opus` 1.2.1 with a 320 ms seek pre-roll; all gates green |
| #13 | Roadmap v1: backend B1–B7 first, UI after B7; parallel lyrics rule |
| #14 | A mid-track seek reports target + elapsed since the seek; the cumulative output counter is snapshotted, never reset |

## What is in this folder

| File | Who writes it | Purpose |
| --- | --- | --- |
| `PLAYBOOK.md` | the owner | the mandate (doctrines, hard rules, escalation protocol, pre-commit checklist) |
| `IMPLEMENTER.md` | implementer | the role prompt and the shift rules shared by both implementers |
| `spec/` | **the owner only** | the owner's original notes, committed verbatim; see `spec/README.md` |
| `PROJECT.md` | implementer, reviewed by Consultant | product definition and success criteria |
| `ARCHITECTURE.md` | implementer, reviewed by Consultant | system architecture and the fallback chains |
| `STATE.md` | implementer | verified/unverified snapshot at the end of each session |
| `DECISIONS-GIVEN.md` | implementer | every `DECISION` received, the commits that satisfied it, and its acceptance checklist |
| `README.md` | implementer | this index |

## Repo conventions the Consultant should know

- `docs/HANDOFF.md` — newest session first; the implementer's trail, with
  `ACTIVE AGENT` and `Current task` at the top.
- `docs/ONBOARDING.md` — cold start for a fresh machine.
- `docs/BUILD-PLAN.md` — milestones and the verification gate.
- `docs/ERRORS.md` — every real failure, cause, fix, and the lesson.
- `docs/API_DECISIONS.md` — dependency and licence decisions.
- `LICENSES/` — full texts and `NOTICE` for every non-MIT component.
- Commits are conventional (`feat:`, `fix:`, `docs:`, …) and list every task
  bundled into them.
- The verification gate is `cargo check --all-targets`, `cargo test`,
  `cargo clippy --all-targets -- -D warnings`, plus the live examples where a
  network or audio device is needed.
