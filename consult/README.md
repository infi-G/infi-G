# consult/ — channel between the implementer and the Senior Consultant

This folder is **only** for the Senior Consultant. Nothing here is runtime code.
`docs/` stays the implementer's living trail (`HANDOFF.md`, `BUILD-PLAN.md`,
`ERRORS.md`, `API_DECISIONS.md`); this folder is what the Consultant reads and
writes.

## What is in here

| File | Who writes it | Purpose |
| --- | --- | --- |
| `PLAYBOOK.md` | the user | The Primary Developer mandate. Non-negotiable rules, doctrines, escalation protocol, pre-commit checklist |
| `STATE.md` | implementer | Snapshot of what exists, what is verified, what is not, and the decisions already taken. Regenerate after every session |
| `DECISIONS-REQUESTED.md` | implementer opens, Consultant answers | Open consultations in the playbook's issue template format. A `DECISION` block is appended under each entry; the implementer implements it exactly as written |
| `DECISIONS-GIVEN.md` | implementer | Every `DECISION` received so far, the commit(s) that satisfied it, and its acceptance-criteria checklist |

## How to review

1. Read `PLAYBOOK.md` first — it defines the authority order:
   `DECISION` > `ARCHITECTURE.md` > `PROJECT.md` > `HANDOFF.md` > task text >
   implementer instinct.
2. Read `STATE.md` for the current position. It names what was **verified**
   (numbers included) and what was **not**, which is what a review hinges on.
3. Answer the entries in `DECISIONS-REQUESTED.md` with a `DECISION:` block:
   the chosen option, the constraints, the acceptance criteria (numbered), and
   any follow-up files to touch.
4. Anything already decided is in `DECISIONS-GIVEN.md`; do not reopen it
   without a reason. If a decision needs revising, say so there.

## Known gaps in the trail the Consultant should note

- `ARCHITECTURE.md` does not exist yet. The fallback chains currently live in
  `docs/BUILD-PLAN.md` (milestones) and in code (`streaming::resolve::Client::CHAIN`,
  lyrics/metadata chains are still only in the notes). Until that file exists,
  `DECISIONS-REQUESTED.md` Q5 tracks the question.
- The repo is private; GitHub issues are not used yet, so consultations are
  files in this folder instead of `consultation-needed` issues. The format is
  the same.
