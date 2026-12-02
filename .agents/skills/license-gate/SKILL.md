---
name: license-gate
description: Check the licence of every dependency and every block of copied code before adding it, and record the decision. Use when adding a crate, a Gradle dependency, an npm package, or adapting code from a reference project.
---

# License Gate

Nanobeats ships under **MIT**. Nothing copyleft may enter the tree.

Run this **before** adding any dependency or adapting any code.

## Step 1 — identify the licence

Read the actual `LICENSE` file or the package metadata, not the README claim.

```sh
cargo tree -e normal --prefix none | sort -u        # Rust crates in play
./gradlew :app:shared:dependencies --configuration runtimeClasspath
npm ls --all                                        # JS side, if any
```

Use the GitHub MCP / package registry metadata for anything fetched by hand.

## Step 2 — classify

| Licence | Action |
|---|---|
| MIT, Apache-2.0, ISC, BSD-2/3, Unlicense, 0BSD | **Copy and use freely.** Keep the attribution notice. |
| Apache-2.0 | Free, but keep `NOTICE` and any patent clauses intact. |
| LGPL-2.1 / LGPL-3.0 | **Link dynamically only.** No static linking, no header inlining, no copying. |
| MPL-2.0 | File-level copyleft: you may use it, but changes to *its files* stay MPL. |
| GPL-2.0 / GPL-3.0 / AGPL-3.0 | **Do not copy, do not link, do not vendor.** Study the technique and reimplement it from scratch. |
| Unknown / no licence | Treat as all-rights-reserved. Do not copy. |
| "Free for personal use", "non-commercial" | **Not compatible with MIT redistribution.** Skip. |

## Step 3 — record it

Append to `docs/API_DECISIONS.md`:

```
### <dependency name> <version> — <licence>
Used for: <purpose>
Linking:  dynamic | static | copied-source
Obligations: <attribution / NOTICE / dynamic-only / none>
Alternative considered: <name, or "none">
```

Keep a `LICENSES/` directory with the full text of every third-party licence
(including FFmpeg's LGPL text and a note that it is dynamically linked).

## Special cases

- **FFmpeg** — LGPL-2.1+ by default. Dynamic linking only. Do **not** enable
  `--enable-gpl` or `--enable-nonfree` builds; they would relicense the whole app.
- **yt-dlp / youtube-dl** — Unlicense (yt-dlp) but its *code* patterns are fine;
  the extracted media is a separate legal question. Keep it a separate process.
- **Innertube / youtubei reverse-engineering** — no licence on the protocol;
  reimplement the HTTP calls yourself, do not vendor a GPL client.
- **Icons** — check per set. Material Icons: Apache-2.0. Simple Icons: CC0.
  Unknown icon packs are a licensing trap; use Material Symbols.

## Hard rules

- No GPL/AGPL code, ever, not even "just this one function".
- Every new dependency gets a line in `docs/API_DECISIONS.md` in the same commit.
- If the licence cannot be determined, the answer is no.
