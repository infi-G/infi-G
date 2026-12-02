---
name: error-classification
description: Classify every error as transient, permanent, auth or not-found, and give every error path a log entry, a user-facing message and a recovery action. Use when writing error handling, catch blocks, crash logging, or user-visible failures.
---

# Error Classification

Every error gets exactly one class, and every error path owes three things.

## The four classes

| Class | Meaning | Retry? | Example |
|---|---|---|---|
| **Transient** | May succeed if tried again | Yes, with backoff | network drop, 5xx, timeout, socket reset |
| **Permanent** | Will never succeed as-is | No | 400 malformed request, unsupported codec, corrupt file |
| **Auth** | The user must reconnect or re-authenticate | No, prompt the user | 401/403, expired token, revoked device |
| **NotFound** | Expected absence, **not an error** | No, and do not alarm | empty search results, track missing from library, no lyrics |

`NotFound` must not be logged at error level and must not show an error toast.
Empty states are features, not failures.

## Every error path owes three things

```
1. LOG      one structured entry, auto-saved, with context (track id, endpoint, code, class)
2. MESSAGE  one short user-facing sentence, no stack traces, no error codes alone
3. RECOVERY an action: retry | show alternative | open settings | nothing-needed
```

If a path cannot produce all three, it is not finished.

## Retry policy (transient only)

- 3 attempts, exponential backoff 250ms → 1s → 4s, with jitter.
- Never retry `POST` that is not idempotent unless the API supports it.
- Never retry 429 without honouring `Retry-After`.
- Cancel in-flight retries when the user navigates away, so a cancelled request
  cannot surface as a late error toast.

## Logging

Three layers, all writing to the same rotating log:

```
1. Rust panic hook          (core: tokio task + panic::set_hook, backtrace captured)
2. Kotlin uncaught handler  (UI: Thread.setDefaultUncaughtExceptionHandler)
3. OS crash dump            (SEH on Windows / native tombstone on Android)
```

- One file per crash: `crashes/<timestamp>-<short-hash>.log` with backtrace,
  app version, device, quality tier, and the last 100 log lines.
- Rotating logs: 5 files × 1 MB on Android, 5 × 5 MB on Windows.
- Level: `Error` in release, `Trace` in debug. Never log tokens, cookies, file
  paths containing the username, or full URLs with query strings.
- "Export Logs" in Settings writes a single zip; it must redact secrets.

## Rules

- No silent `catch {}` / `let _ = ...` around fallible calls that matter.
- Never surface a raw exception message to the user.
- Never swallow an error to keep the build green — classify it, then handle it.
- A failed action must leave the UI in a coherent state (no stuck spinners, no
  half-applied optimistic updates).
