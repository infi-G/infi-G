# UI/UX inspiration — Windows desktop

Reference images and motion notes for the Windows app. Collected 2026-12-09.
**Status: reference only, not a spec, awaiting owner review.** UI implementation
starts after B7 (Roadmap v1); this folder exists so the direction can be reviewed
before any UI code is written.

Windows desktop first. No Android or mobile layouts are proposed here; the one
non-desktop image is a mini-player motion reference and is labelled as such.

## Rights

Every image is a Dribbble shot by its author. All rights remain with the authors;
these files are kept for internal design reference only and are **not** shipped,
copied into the build, or redistributed. The source link is the canonical copy.

## What to look at

| File | Shot | Why it is here |
|---|---|---|
| `01-amazon-music-desktop-dark.png` | [Amazon Music — Desktop Redesign (Dark)](https://dribbble.com/shots/12058433-Amazon-Music-Desktop-Redesign-Dark-Mode) — Kunal Rajelli | Three-column shell: nav rail, home shelves, persistent now-playing card |
| `02-music-ui-kit-desktop-dark.png` | [Music UI Kit Desktop Dark](https://dribbble.com/shots/5516290-Music-UI-Kit-Desktop-Dark) — Subash Chandra | Compact library rows, queue on the right, bottom transport |
| `03-fm-music-dashboard-desktop.jpg` | [FM Music — Dashboard Player for Desktop](https://dribbble.com/shots/16514843-FM-Music-Dashboard-Music-Player-for-Desktop) — Wildan Hidayattulloh | Dense home: hero, shelves, charts, queue in one frame |
| `04-ibroadcast-dark-library.jpg` | [iBroadCast — Dark Music Library](https://dribbble.com/shots/16445963-iBroadCast-Application-Dark-Stream-Daily-Music-Library) — Mike Deymi | Library-heavy layout with filters, lists and a lyrics panel |
| `05-spotify-clone-desktop.png` | [Spotify Cloned — Desktop UI](https://dribbble.com/shots/23264231-Spotify-Cloned-Desktop-application-UI) — Reza Al Hasan | Now-playing hero with album-tinted background |
| `06-desktop-music-player-riotters.png` | [Desktop Music Player](https://dribbble.com/shots/3935760-Desktop-Music-Player) — Filip Legierski (Riotters) | Light theme, generous whitespace, clarity-first hierarchy |
| `07-redtune-desktop-dashboard.jpg` | [RedTune — Media Player Dashboard](https://dribbble.com/shots/17491994-RedTune-Music-Media-Player-Dashboard) — Alfin Rizky Amartya | Strong single accent, dense dashboard, search-first |
| `08-spotify-widget-desktop-animation.gif` | [Spotify Widget — Desktop Animation](https://dribbble.com/shots/7123360-Spotify-Widget-Animation-of-music-player-for-desktop) — Anton Milyaev | Small always-on-top player: art, title, progress, one action |
| `09-music-streaming-desktop.jpg` | [Music Streaming Desktop App](https://dribbble.com/shots/14623432-Music-Streaming-Desktop-app) — Sajjad Mohammadi Nia | Colour-blocked shelves, large artwork, minimal chrome |
| `10-new-spotify-desktop.png` | [The new Spotify Desktop App](https://dribbble.com/shots/6400876-The-new-Spotify-Desktop-app-Focus-more-on-finding-great-music) — Steven Mancera | Discovery-first home with a fixed transport bar |
| `11-windows-fluent-light.jpg` | [News App — Windows 10 Fluent](https://dribbble.com/shots/4625290-News-app-UI-concept-for-Windows-10-UWP-Fluent-design-system) — Reqenta | Fluent light surfaces, thin strokes, restrained type |
| `12-windows-acrylic-widgets.jpg` | [Transparent Windows App UI](https://dribbble.com/shots/7198796-Transparent-Windows-App-UI-with-Flexicons) — kolpikov | Acrylic panels and small widgets as a material reference |

## Direction notes (proposal)

**Shell.** Left nav rail (Home, Search, Library, Playlists), centre content,
collapsible right queue, fixed bottom transport. Keep the queue visible at
≥ 1280 px; collapse it before collapsing the nav rail.

**Now playing.** Artwork and a tint taken from the artwork belong in the player
card; avoid a full-window tint that fights text contrast (see 05 for the idea,
not the saturation).

**Density.** Library rows stay 40–48 px with title + artist on one line and
duration right-aligned (02, 04). Home shelves use 160–180 px cards with 2-line
titles (03, 09, 10).

**Material.** Mica or solid dark as the base, Acrylic only for transient
surfaces (flyouts, the mini player, the queue overlay). Never stack blur on blur.
Windows 11 corner radius is 8 px for cards, 4 px for controls.

**Type.** Segoe UI Variable; one size ramp, no all-caps tracked labels. Lyrics
and long titles wrap rather than truncate mid-word.

## Motion candidates

Windows timings from Microsoft Learn ([Timing and easing](https://learn.microsoft.com/en-us/windows/apps/design/motion/timing-and-easing)):
`ControlNormalAnimationDuration` 250 ms, `ControlFastAnimationDuration` 167 ms,
`ControlFasterAnimationDuration` 83 ms. Enter with `cubic-bezier(0, 0, 0, 1)`;
exit with `cubic-bezier(1, 0, 1, 1)`. Honour the system "reduce motion" setting.

| Moment | Motion | Timing |
|---|---|---|
| Play / pause | Icon morph, no scale bounce | 167 ms, fast-out |
| Track change | Artwork crossfade + 4 px settle; title fades after art | 250 ms |
| Mini player ↔ full player | Shared-element artwork travel, then content fade | 250 ms enter, 167 ms exit |
| Queue reorder | Row travels to its slot, others close the gap | 250 ms |
| Add to queue | Row enters from the right with a one-line highlight | 167 ms |
| Seek / scrub | Thumb grows on hover, preview time on drag; no overshoot | 83 ms hover |
| Lyrics line change | 8 px slide + fade, scroll stays linear | 167 ms |
| Shelf load | Quiet fade for cached content, skeleton only on cold load | 167 ms |

## Deliberately not borrowed

- Mobile bottom tab bars, floating phone frames, and touch-first hit areas.
- Glassmorphism over blurred wallpapers as the primary surface; on Windows the
  base is Mica/solid and blur is reserved for transient layers.
- Neon-gradient "AI" styling; the accent should come from the product, not a
  purple gradient.

## Open questions for the owner

1. Dark-first, or follow the system theme from day one?
2. Mica base or a solid neutral dark base?
3. Default motion level: full, reduced, or system-controlled only?
