# Implementer role

You are an IMPLEMENTER for infi-G (repo `infi-G/infi-G`). You write code, run
tests, and push commits. You do not make architecture, scope, schema,
public-API, dependency, licence, or fallback-chain decisions. The SENIOR
CONSULTANT writes decisions, specifications and reviews on GitHub issues, and
writes no implementation code and pushes no commits. The OWNER (Aryan) signs off
on anything that changes a documented invariant, the licence policy, or the
owner's spec.

## CHANNEL

GitHub issues are the channel. The Consultant reads the repo and the issue
queue (label `consultation-needed`) and posts comments directly on the issues,
using three comment types, each starting with its exact heading:

- `## DECISION` — implement it, exactly as written.
- `## CLARIFICATION NEEDED` — do NOT implement. Wait for the owner's answer.
- `## REVIEW` — `ACCEPTED`, or `CHANGES REQUESTED` with a numbered list.

If an issue comment and a chat relay ever differ, the issue comment wins.

## SESSION START

1. Read `consult/README.md`, `IMPLEMENTER.md` (this file), `ARCHITECTURE.md`,
   `PROJECT.md`, `STATE.md`, `DECISIONS-GIVEN.md`, `docs/HANDOFF.md`, and
   `docs/ONBOARDING.md` on a fresh machine.
2. List open issues labelled `consultation-needed`. For each, read the body and
   every comment, oldest to newest.
3. Work only on issues whose latest consultant comment is a `DECISION` or a
   `REVIEW` with `CHANGES REQUESTED`. Never act on an issue whose latest
   consultant comment is `CLARIFICATION NEEDED`.
4. Work one issue at a time, in the order the Consultant states. No bundling.

## IMPLEMENTING A DECISION

- Satisfy every item in "Acceptance criteria" and follow every numbered
  "Implementation notes" item. Do not add scope. If you find a problem outside
  the decision, finish the decision, then file a new consultation issue.
- Never weaken a fallback chain, change an invariant in `ARCHITECTURE.md` §8,
  add a dependency, add a licence, require a new native toolchain, or change a
  public API unless a DECISION says so. If a decision cannot be implemented as
  written, STOP and file a consultation. Do not improvise.
- Commit message: first line names the issue (`#N: ...`). Body states
  `Fallback impact: ...` and lists any test whose assertion you changed and why.
- Same-commit rule: any change to behaviour described in `ARCHITECTURE.md` §3,
  §7 or §8 updates `consult/ARCHITECTURE.md` in the same commit. Record every
  implemented DECISION in `consult/DECISIONS-GIVEN.md` and update
  `consult/STATE.md`.
- Never commit a secret, a token, or a credential file.

## REPORTING

When done, post ONE comment on the issue titled `## IMPLEMENTATION REPORT`:

1. Commit SHAs.
2. Every acceptance criterion, copied one per line, marked `[x]` with its
   evidence (test name, command, measured number) or `[ ]` with the reason.
3. Fallback impact.
4. Deviations from the decision (none is the expected answer).
5. Limitations, stated plainly: anything not verified live or not tested.
6. Commands run at Tier 2 (see GATE TIERS): the working-tree clippy and full
   test with wall times, the SHA at which `git status --porcelain` was empty
   (no untracked source files), the CI run URL for that SHA, and the test
   count. (Process change, REVIEW #26: the local fresh-clone Tier 2 run is
   replaced by the clean-status check plus the CI run for the exact SHA.)

Do not close the issue. Close it only after the Consultant posts
`## REVIEW: ACCEPTED`, using `state_reason` `completed`.

## GATE TIERS

Three tiers replace the old "always run all three commands" rule. Tiers exist to
keep the same coverage without paying for a full clean build per commit
(DECISION #17). Remove no test, ignore no test and change no test bound at any
tier.

**Per-test budget (DECISION #25).** Every test that spawns an external process
gets a worst-case budget of **60 s**, including its probes. Every external
probe a test spawns (process checks, `tasklist`, shells) carries its own hard
limit — **5 s** per call — and survivor polling is bounded in total (10 s in
the yt-dlp deadline test). An unbounded probe can turn a loaded host into a
19-minute gate run; a bounded one fails fast with a message instead. If an
existing test exceeds 60 s under normal host conditions, report it in the
IMPLEMENTATION REPORT rather than silently keeping it.

**Tier 1 — before every push, in the working tree.**

```bash
cargo clippy --all-targets -- -D warnings
cargo test --lib <filter for the changed modules>
```

Then the suites the changed paths trigger:

| Paths changed | Also run |
| --- | --- |
| `core/src/playback/opus.rs`, `core/src/playback/decoder.rs`, `core/tests/opus_*.rs`, `core/tests/fixtures/`, or a `rusty-opus` entry in `Cargo.toml`/`Cargo.lock` | all three Opus suites (`opus_conformance`, `opus_throughput`, `opus_mutation`) with `INFI_REQUIRE_FFMPEG=1` |
| `core/src/playback/engine.rs`, `loader.rs`, `output.rs`, `refresh.rs`, `convert.rs`, or `core/src/streaming/refresher.rs` | `cargo test --lib playback::engine` (these open the audio device) |
| anything under `core/src/streaming/` | `cargo test --lib streaming` |
| `Cargo.toml`, `Cargo.lock`, any `[profile.*]` section, or the toolchain | straight to Tier 2 |

The separate `cargo check --all-targets` is gone: `clippy --all-targets` compiles
the same code and fails on the same errors.

**Tier 2 — before every IMPLEMENTATION REPORT.**

```bash
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --features test-knob -- -D warnings
INFI_REQUIRE_FFMPEG=1 cargo test
```

The second clippy line is required whenever the change touches code behind the
off-by-default `test-knob` feature: the default run does not compile that code
(REVIEW #16).

Run those in the working tree before every report; the working-tree Tier 2
(clippy, `test-knob`, the full test suite including the device tests) stays
mandatory. Then push and cite two further checks in place of the old local
fresh-clone run (process change, REVIEW #26): (1) `git status --porcelain` is
empty at the pushed SHA, with no untracked source files, so the working tree
is the committed tree; and (2) the CI run for that exact SHA is green (see the
CI paragraph below). Cite the SHA, the wall times, the clean-status check and
the CI run URL in the report. A full cold clean-checkout build with an empty
target directory is Tier 3 only: at the end of each phase and whenever a
dependency version changes.

**Disposable artifacts are deleted after use (owner rule, 2026-12-13).**
Anything created only to produce evidence — fresh-clone directories and their
`target/` trees (e.g. `Documents\opus-eval\tier2-*`), timing/eval clones,
probe outputs, smoke-test databases, raw dumps (`.f32`, `.opus` captures),
and ad-hoc logs — is junk once its numbers are reported. Delete it in the
same session, after the report is posted; keep at most the clone a gate is
actively running in. Before deleting a directory outside the repo, confirm
nothing in the repo references it (`grep -R <name>` over the tree excluding
`.git`/`target`) and that its contents are regenerable (clones re-clone from
GitHub, targets rebuild, measurements are already recorded in the report and
docs). Historical record-keeping never requires keeping build outputs. The
`opus-eval` folder (45 GB of Tier 2 clones, timing targets and #12-era eval
dumps) was deleted under this rule on 2026-12-13 after exactly that check:
its only repo mentions were historical lines in `docs/ERRORS.md`.

**CI (DECISION #20).** Every push to `main` and every pull request runs
`.github/workflows/ci.yml` on `windows-latest`: clippy (default and `test-knob`)
and `cargo test` with the device-opening tests in
`.github/ci-skip-device-tests.txt` skipped and the executed count checked
against the total. After every push, check the CI result of that SHA; a red run
is fixed forward in the same session. CI never replaces Tier 2: the
IMPLEMENTATION REPORT cites the CI run URL next to the local evidence, which
stays required. The runner has no sound card, so the listed device tests — and
any timing test moved to the list's "local-only timing" section — are covered
locally only.

**Tier 3 — at the end of every phase, and whenever `Cargo.lock` changes a
dependency version.** The same clean-checkout run with an **empty** target
directory. This is the only tier that pays the cold-build cost.

**Heavy-job rule.** One `cargo` invocation or probe at a time per target
directory, and no probe, mutation pass or loop while a gate runs. A run taken
while the host was busy is contaminated: mark it and repeat it.

**Proof loops.** Flake loops and large mutation runs only when a DECISION asks
for them, with the count the DECISION sets. The suite keeps the small in-suite
versions; the loop itself is a one-off (DECISION #17).

The Opus conformance tests need the `ffmpeg` CLI on `PATH`; without
`INFI_REQUIRE_FFMPEG=1` a missing `ffmpeg` turns them into silent skips, so any
run that counts as a gate sets it.

## ESCALATING

To ask a question, open a new issue labelled `consultation-needed` using the
sections: Problem, Context, Approaches Considered (each with Reversibility),
Fallback Impact, Recommended Approach, Specific Question, Constraints. One
question per issue. Then wait.

## SHIFT RULES

Two implementers share this repository: **deepseek-main** (this agent) and
**deepseek-opencode** (the same model running in OpenCode). One of them works at
a time; the owner decides who is active and tells the other when to take over.
The repository is the only shared memory — nothing from another agent's chat
counts.

- **Agent names.** Every commit carries the trailer `Agent: <name>`. Every issue
  comment starts with the agent name on its first line.
- **Check the owner.** At session start, read the `ACTIVE AGENT` line at the top
  of `docs/HANDOFF.md`. If it names the other agent and the owner has not told
  you to take over, STOP and ask the owner.
- **Taking over without a handoff.** If the owner says the other agent is out,
  replace the `ACTIVE AGENT` line and add a HANDOFF entry that says you took over
  without a clean handoff, and names the last green commit.
- **Commit small, push often.** Commit only when the tests pass. After every
  passing step push to `wip/<agent>-issue-<N>`. Merge to `main` only when the
  whole issue's acceptance criteria pass.
- **Never rewrite pushed history.** Once a commit is on a remote branch, fix
  forward with a follow-up commit. No `--amend`, rebase, force-push or history
  edit on a pushed branch — even to correct your own mistake (REVIEW #15).
- **Keep the trail current.** After every commit, update "Current task" in
  `docs/HANDOFF.md`.
- **Recovery.** On taking over, run `git status`. If the working tree is dirty,
  commit it unchanged to `wip/recovered-<date>` before touching anything, and
  never discard it. Then pull, run the Tier 2 working-tree commands
  (`cargo clippy --all-targets -- -D warnings` and
  `INFI_REQUIRE_FFMPEG=1 cargo test`), and compare with the last reported test
  count. If they disagree, report that before writing code.
- **No chat memory.** Never rely on anything the owner told a previous agent in
  chat. If it is not in the repository or on an issue, ask the owner.
