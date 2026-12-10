# UI/UX inspiration — Windows desktop

Reference images and motion notes for the Windows app. Collected 2026-12-09,
curated around distinct interaction models on 2026-12-10.
**Status: reference only, not a spec, awaiting owner review.** UI implementation
starts after B7 (Roadmap v1); this folder exists so a direction can be reviewed
before any UI code is written.

Curation rule: **no Spotify/Amazon/Winamp lookalikes.** Every image here shows a
distinct interaction or visual model — a type-first library, an instrument
metaphor, an editorial layout, a spatial browser, or an object-like mini-player.
Windows desktop first; mobile-only layouts are excluded.

## Rights

Every image belongs to its author. All rights remain with the authors; these
files are internal design reference only and are **not** shipped, copied into
the build, or redistributed. The source link is the canonical copy; for Awwwards
items the still is a frame of the linked video, so open the page to see the
motion.

## The references

| File | Source | The idea worth stealing |
|---|---|---|
| `01-typographic-player.png` | [Typographic Music Player](https://dribbble.com/shots/15641779-Typographic-Music-Player) — Rico Smith | Text is the interface: giant title, plain queue, art reduced to a strip. Good for a dense "index" library mode |
| `02-audisong-window.png` | [Audisong — macOS audio app](https://dribbble.com/shots/22075810-Audisong-Audio-app-for-macos) — Astik Dahal | A real desktop window with a translucent sidebar, one row per song, and actions revealed per row |
| `03-radio-dashboard.png` | [Music web app player dashboard](https://dribbble.com/shots/20262221-Music-web-app-player-dashboard) — lazy kar | Hardware metaphor: a tuning knob, a spectrum window and a physical-feeling transport inside a dark dashboard |
| `04-collaboration-daw.png` | [Music Collaboration Web App](https://dribbble.com/shots/24559224-Music-Collaboration-Web-App) — Ronas IT | Studio density: tracks, listeners and chat in one frame. Useful only if collaboration ships |
| `05-bandcamp-editorial.png` | [Bandcamp Bulk Download Concept](https://dribbble.com/shots/24586093-Bandcamp-Bulk-Download-Concept) — Carlos R Andujar | Print-style rules, a patterned band and a calm collection grid; a way to make a library page feel authored |
| `06-vinyl-turntable.jpg` | [Vinyl — Virtual Drive Turntable System](https://dribbble.com/shots/2398664-Vinyl-Virtual-Drive-Turntable-System) — Isabel Aracama | One literal object as the identity: platter, tonearm and speed controls. Candidate for an optional "vinyl" now-playing view |
| `07-cassette-mini-player.gif` | [Walkman Music Player UI](https://dribbble.com/shots/5099677-Walkman-Music-Player-UI) — Jonas Emmertsen | The compact player as a single object with mechanical motion (reels, buttons), not a shrunken full player |
| `08-noomo-beat.jpg` | [Noomo Beat quiz](https://www.awwwards.com/inspiration/noomo-beat-quiz-noomo-beat) — Noomo | A listening experience with one job: a quiz, a single start action, no library chrome. Motion is the product |
| `09-noomo-3d-audiovisual.jpg` | [3D AI audiovisual experience](https://www.awwwards.com/inspiration/3d-ai-audiovisual-experience-noomo-beat) — Noomo | Spatial album navigation: a room you move through instead of a grid you scroll |
| `10-j-dilla-donuts.jpg` | [J Dilla's Donuts 15y tribute](https://www.awwwards.com/inspiration/j-dillas-donuts-15y-tribute-music-interface) — Awwwards SOTD | Now-playing as a poster: one record, one huge title, tiny technical metadata |
| `11-theremix-instrument.jpg` | [THEREMIX — Virtual Theremin](https://www.awwwards.com/inspiration/musical-interface-theremix) | The interface is the instrument: a wooden radio body, two antennas, gesture instead of sliders |
| `12-gusto-play-type.jpg` | [Gusto Play Graphic Music Player](https://www.awwwards.com/inspiration/gusto-play-graphic-music-player-interface) — STUDIOGUSTO | Type as cover art; the player disappears into a graphic poster |
| `13-phonograph-motion.gif` | [Phonograph Music App Concept](https://dribbble.com/shots/2892435-Phonograph-Music-App-Concept) — Md Ashiful Haque | Track change as a mechanical gesture: the record and arm move, the interface waits |

## Direction notes (proposal)

**Keep the shell quiet; make one mode distinctive.** Windows users need a
predictable window shell: nav rail, content, queue, transport. The unique ideas
belong in optional modes, not in the default chrome:

- **Index mode** (01, 05): type-first library for large local collections.
- **Vinyl mode** (06, 10, 13): object-centric now-playing, opened from the
  player card; not the default.
- **Instrument mode** (03, 11): one physical control (a knob, a fader) for
  transport or tone, used sparingly.
- **Spatial mode** (09): 3D browsing for discovery, never for the library.
- **Cassette mini-player** (07): a compact always-on-top window.

**Windows material.** Mica/solid base, Acrylic only for transient layers, 8 px
cards, 4 px controls, Segoe UI Variable. The reference images are mostly dark;
that is a direction, not a mandate.

**Anti-clone rule.** Do not reproduce Spotify/Amazon/Winamp chrome, their green
or orange accents, or their three-column spacing. Borrow interaction ideas, not
skins.

## Motion candidates

Windows timings from Microsoft Learn ([Timing and easing](https://learn.microsoft.com/en-us/windows/apps/design/motion/timing-and-easing)):
`ControlNormalAnimationDuration` 250 ms, `ControlFastAnimationDuration` 167 ms,
`ControlFasterAnimationDuration` 83 ms. Enter with `cubic-bezier(0, 0, 0, 1)`;
exit with `cubic-bezier(1, 0, 1, 1)`. Honour the system "reduce motion" setting.

| Moment | Motion | Timing |
|---|---|---|
| Play / pause | Icon morph; reel or platter starts/stops with the state | 167 ms |
| Track change | Title swaps first, art settles after; mechanical arm parks and returns in vinyl mode | 250 ms |
| Mini player expand | The compact object grows into the full player; art travels, chrome fades | 250 ms enter |
| Queue reorder | Row travels to its slot, others close the gap | 250 ms |
| Seek | Thumb grows on hover; preview time on drag; no overshoot | 83 ms hover |
| Mode switch | Crossfade the content, keep the transport fixed | 167 ms |
| Lyrics line | 8 px slide + fade, scroll stays linear | 167 ms |

The Awwwards entries (08–12) are videos; open the source pages to study the
timing rather than the still.

## Deliberately not borrowed

- Platform clones, brand palettes or copied chrome.
- Skeuomorphism as the default shell; an object appears only in an optional mode.
- Mobile bottom tabs, phone frames and touch-sized controls.
- Glassmorphism over wallpaper as the base surface.
- 3D or motion for its own sake; every effect must explain a state change.

## Open questions for the owner

1. Dark-first, or follow the system theme from day one?
2. Is a "vinyl/object" now-playing mode worth building, or does it risk kitsch?
3. Which single distinctive mode gets built first after the baseline UI?
