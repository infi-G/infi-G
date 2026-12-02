---
name: research-implementation
description: After finding a design reference, research how to actually build the technique — find and read 2-3 implementation guides, note APIs, pitfalls, version requirements and performance tips, then implement. Use whenever a reference design implies an effect you have not built before, or a library API you are unsure of.
---

# Research the Implementation, Not Just the Inspiration

A Dribbble shot tells you *what*. It never tells you *how*. Guessing the
implementation is how you end up with a janky, 12-layout-pass imitation.

## The loop

```
FIND    → 5 references (design-research-loop, step 1)
STUDY   → note the technique: radial gradient, blur, glass rim, stagger, karaoke
RESEARCH→ search "[technique] in [technology] tutorial", read 2-3 guides
IMPLEMENT→ write it using the researched APIs, verified via context7
VERIFY  → compile, run, screenshot, compare with the reference
```

## Query patterns that work

```
"radial gradient glow animation Jetpack Compose Canvas"
"word-level karaoke lyrics UI implementation"
"frosted glass effect Android Compose Haze"
"dynamic color from image Material 3 Palette TonalPalette"
"audio waveform visualiser Compose Canvas performance"
"beat detection FFT onset Rust rustfft"
"ambient edge lighting React Native"      ← technique transfers across stacks
```

Prefer primary sources: official docs, the library's README/CHANGELOG, the
framework's release notes. Blogs and Stack Overflow are for pitfalls, not API
truth.

## What to extract from each article

```
APIs used          → exact function/class names you will call
Version introduced → is it available in the version this project pins?
Pitfalls           → what the author broke, and why
Perf notes         → allocations per frame, off-main-thread requirements
Alternatives       → the approach they rejected, and the reason
```

## Then verify, do not trust

- Call `context7` for the current API of every library involved. If the article
  and the docs disagree, the docs win.
- If the article targets a version this project does not use, either upgrade
  deliberately or find the older API — do not copy code that will not compile.
- Note the technique's cost against `performance-budget` before committing to it.
  A beat-reactive glow is fine on the High tier, off on Performance.
- Check the article's own code for licensing if you adapt more than the idea —
  see `license-gate`. Reimplement GPL-derived snippets.

## Output

Before coding, state in one short block: technique, API, cost, and the source
you are following. After coding, state what you measured.
