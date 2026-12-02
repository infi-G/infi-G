---
name: guest-mode
description: Every feature must work with no account at all; login is additive, never a gate. Use when designing settings, sync, library, playlists, playback, or any flow that could tempt an account requirement.
---

# Guest Mode Guarantee

The app is 100 % functional with **no login, no account, no cloud**.

## The test

Ask, for every feature: **"Does this work if the user never connects any
account, ever?"** If the answer is no, the feature is wrong, not the user.

## Rules

- No first-run welcome/login screen that blocks playback. First launch lands on
  a playable home screen.
- No feature may say "Connect Spotify to use this", "Sign in to continue",
  "Log in to save", or a disabled control that needs an account to enable.
- Login *adds*: cross-device sync, cloud playlist backup, share links. It never
  removes the local version of the same capability.
- Local library, local playlists, local history and local settings are the
  source of truth. Sync is a mirror, not a requirement.
- Guest data lives in the local DB from the first second. If the user later
  signs in, offer a one-way merge with a clear choice; never silently overwrite.
- Anything that needs a network at all (streaming search, artwork) must degrade
  to the local library with an explanatory empty state, not an error.
- No telemetry requiring consent before basic use. Analytics, if any, is opt-in
  and off by default.

## Failure modes to design for

| Situation | Guest behaviour |
|---|---|
| No network | local library + downloads play; search shows cached results |
| Account expired / revoked (logged-in user) | drop to guest, keep local data, one non-blocking banner |
| Sync conflict | local wins unless the user explicitly picks otherwise |
| Feature needs the cloud | hide the entry point, or show it as "available after sign-in" — never a dead button |

## Reviewing a change

Grep your own diff for `isLoggedIn`, `token`, `auth` guards around UI actions.
Each one needs a guest branch. Then actually run the app signed out and exercise
the changed flow before calling it done.
