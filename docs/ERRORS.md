# infi-G — Error & Solution Log

Every real failure encountered while building, what caused it, and the fix.
Append new entries at the bottom. Never delete history; add a correction entry
instead. A fix that is not logged gets rediscovered.

Status values: `open`, `fixed`, `workaround`, `wontfix`.

---

## E-001 — MCP servers failed when the project folder contained a space

- **Status:** fixed
- **Area:** tooling / MCP
- **Symptom:** `filesystem` and `git` MCP servers exited 1; `design-inspiration`
  could not resolve its dist file. Server names probed as failing only in the
  shell-launch path.
- **Cause:** the workspace lived at `C:\Users\aryan\Documents\NANOBEATS 2.0`.
  When the client launches servers through a shell, the argument is split on
  whitespace: `...NANOBEATS` + `2.0`, so both the root path and the nested
  dist path were wrong.
- **Fix:** renamed the folder to `C:\Users\aryan\Documents\infi-G` (also the
  real project name) and updated all three absolute paths in `mcp.json`:
  filesystem root, `design-inspiration` dist, git `--repository`.
- **Verified:** `8/8` stdio servers OK, `8/8` skills valid.
- **Rule:** no spaces in any path referenced by `mcp.json`.

---

## E-002 — Android SDK not installed

- **Status:** open
- **Area:** build
- **Symptom:** `ANDROID_HOME` is empty and no SDK directory exists, so a
  Gradle Android build cannot run on this machine.
- **Impact:** Android is untestable right now; Windows is the first target.
- **Fix options:** install Android Studio, or command-line tools +
  `sdkmanager "platform-tools" "platforms;android-35" "build-tools;35.0.0"`.
- **Rule:** never claim an Android build passed on a machine without the SDK.

---

## E-003 — `sqlx` migrations must be embedded, not read at runtime

- **Status:** fixed (design decision, logged preemptively)
- **Area:** storage
- **Symptom (expected):** shipping the app without a `migrations/` directory
  next to the executable breaks schema creation on fresh installs.
- **Fix:** `sqlx::migrate!("./migrations")` embeds the SQL in the binary at
  compile time. Keep migration files under `core/migrations/` and never load
  them from disk at runtime.
- **Rule:** all schema changes are new numbered migration files; never edit an
  applied migration.

---

## E-004 — `thiserror` treated the `source` field as an underlying error

- **Status:** fixed
- **Area:** rust
- **Symptom:** `E0599: the method as_dyn_error exists for reference &ErrorSource,
  but its trait bounds were not satisfied` on every `AppError` variant, plus
  `E0631` in derived code.
- **Cause:** `thiserror` gives special meaning to a field named `source`: it is
  emitted as `Error::source()`, so the type must implement
  `std::error::Error`. `ErrorSource` is a plain classification enum and
  should not.
- **Fix:** renamed the field to `origin` in all four variants and kept a
  `pub fn origin()` accessor. Constructors unchanged.
- **Verified:** `cargo check` clean.
- **Rule:** never name a `thiserror` field `source` unless it is a real wrapped
  error.

---

## Template

```text
## E-XXX — <short title>

- Status: open | fixed | workaround | wontfix
- Area: build | rust | ui | storage | network | tooling
- Symptom: what was observed (copy the error line, not a summary)
- Cause: the actual mechanism
- Fix: what was changed
- Verified: the command or check that proved it
- Rule: the one-line lesson to apply next time
```
