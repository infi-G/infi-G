---
name: performance-budget
description: Hard latency, frame-time, memory and CPU budgets every feature must meet, plus the quality-tier system that degrades gracefully. Use when implementing or reviewing playback, search, feeds, animations, image loading or caching.
---

# Performance Budget

A feature that exceeds its budget is not done. Measure, do not estimate.

## Budgets

| Interaction | Budget |
|---|---|
| Search dropdown first result | **< 300 ms** |
| Tap a track → audio starts | **< 500 ms** |
| Home feed first paint (cached) | **< 2 s** |
| Library scroll | 60 fps, no frame > 16 ms |
| Memory, Android idle | **< 150 MB** |
| Memory, Windows idle | **< 250 MB** |
| CPU during playback (screen off) | **< 5 %** |
| CPU with visualiser visible | **< 15 %** |
| Cold start to interactive | **< 1.5 s** |
| Seek-to-audible | **< 150 ms** |

## How to measure

- Frame times: Android Studio profiler / `adb shell dumpsys gfxinfo`, or the
  Compose `Recomposer` metrics; Windows: `dotnet-trace` or a frame-time overlay.
- Memory: `adb shell dumpsys meminfo`, Windows Task Manager working set.
- Latency: instrument with `SystemClock.elapsedRealtime()` / `Instant::now()` at
  the entry and the audio-start callback. Log it; do not eyeball it.
- **Never claim a speedup without a before/after number.**

## Quality tiers

Four presets, auto-detected on first launch (RAM, core count, GPU), user
overridable in Settings, auto-degraded on sustained jank (frames > 30 ms for 5 s).

| Tier | Glow | Animations | Artwork | Cache |
|---|---|---|---|---|
| Performance | off | off | 250 px | 50 MB |
| Balanced | static | reduced | 600 px | 150 MB |
| High | beat-reactive | full | 1200 px | 300 MB |
| Ultra | beat-reactive + wave flow | full + parallax | 3000 px | 500 MB |

Degrade by dropping the *effect layer* first, then artwork resolution, never by
lowering audio quality.

## Rules

- No work on the main thread: image decode, FFT, DB queries, JSON parsing.
- Glow and visualiser must cost **0 % CPU when paused** — unsubscribe, do not
  just hide the view.
- Everything animated is a single `animateFloatAsState`-style value driving one
  Canvas draw; never re-layout per frame.
- Decode artwork off the main thread with a memory-bounded LRU + disk cache.
- Prefetch the next 2 tracks' artwork, nothing more.
- Recycled lists must not allocate per bind.
- Respect "reduce motion" and "reduce transparency": both map to the Performance
  tier's effect settings regardless of hardware tier.
