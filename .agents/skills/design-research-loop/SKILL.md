---
name: design-research-loop
description: Mandatory 6-step research loop before implementing any screen, component or visual effect — gather 3-5 Dribbble/Behance/Mobbin/Pinterest references, research the technique, check reference code, write a 5-line spec, then implement and visually verify. Use whenever a task involves UI, layout, motion, glass/glow effects or typography.
---

# Design Research Loop

Run this **before** writing UI code. Do not design from memory.

## Step 1 — INSPIRE (`design-inspiration` MCP)

Call `design_search_images` (or `design_search_styles`) for 3–5 references.

```
design_search_images  query: "music player now playing dark mode album art"  sites: dribbble, behance, mobbin  num: 5
design_search_images  query: "streaming app home feed horizontal shelves"
design_search_images  query: "frosted glass navigation bar mobile app"
design_search_images  query: "ambient glow border UI dark mode"
design_search_images  query: "search dropdown typeahead music app"
```

Use `design_search_references` for case studies and design-system docs, and
`design_extract_tokens` on a live site to pull real colors, type scale, radii and
shadows (requires `dembrandt` installed globally; skip if unavailable).

For each reference note: layout structure, spacing rhythm, palette, type scale,
border radii, animation behaviour.

**If the MCP is unavailable** (no `SERPER_API_KEY`): fall back to `dribbblemcp`,
web search, or Playwright against live apps — still collect 3+ references.

## Step 2 — STUDY THE TECHNIQUE (`exa` / Playwright)

For every technique you spotted, find out how it is built:

```
"how to implement radial gradient glow in Jetpack Compose"
"word-synced lyrics animation Compose"
"frosted glass blur Compose Multiplatform Haze"
"staggered list entrance animation Compose"
```

Read 2–3 articles. Note the APIs used, the pitfalls called out, and the version
that introduced each API.

## Step 3 — CHECK REFERENCE CODE (GitHub MCP)

Search for existing open-source implementations of the same technique. Read the
relevant source files of MIT/Apache-2.0 projects and study the pattern.
**Do not copy GPL/AGPL code** — see the `license-gate` skill.

## Step 4 — SPECIFY (5 lines, before coding)

```
Component:   [name]
Layout:      [structure, spacing on the 8dp grid]
Animation:   [duration ms, easing, trigger]
Color:       [source: album-art derived / static + fallback]
Performance: [frame-time target, memory budget]
```

## Step 5 — IMPLEMENT

Use `context7` to confirm the current API for every library you touch. Never
write an API call from memory. Respect `performance-budget` and `guest-mode`.

## Step 6 — VERIFY VISUALLY

Compile, run, screenshot with Playwright, and compare against the Step 1
reference. Fix discrepancies and repeat until it matches. A UI change that was
never looked at is unverified — say so rather than claiming it looks right.

## Hard rules

- Steps 1–3 are not optional. No exceptions for "simple" components.
- One accent colour, one easing curve, one spacing grid across the whole app.
- No "AI tells": emoji in UI copy, gradient overload, mixed radii, purposeless
  floating elements, decorative glows that stay on when the app is paused.
