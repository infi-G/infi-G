# infi-G desktop shell (Tier A+B Riff UI copy, owner-directed)

Compose Desktop (Kotlin/JVM) shell copying Riff's UI/UX 1:1 —
measurements, Material 3 motion tokens, drag handling, mesh
background, settings sections — over **our** Rust core. Every screen
is bound to the Kotlin `AppModel` (`AppModel.kt`), which drives the
Rust Core through DECISION #32's five-export JSON C-ABI
(`infi_g_open/call/poll/free_string/close` in `core/src/ffi.rs`) via
JNA (`CoreClient.kt`). There is no mock data path. The core opens in
`~/.infi-g` (`data/` + `logs/`); UI-only settings persist in
`~/.infi-g/ui-settings.json`.

## Run

```bash
# 1. Build the Rust cdylib (Windows: target\debug\infi_g_core.dll)
cargo build -p infi-g-core

# 2. Run the app (JDK 21)
./gradlew :app:run
```

`CoreClient` locates `infi_g_core` automatically next to
`desktop/` (`../target/debug`), or from `INFI_G_CORE_LIB` /
`-Djna.library.path=<repo>/target/debug`.

Needs network on first build (Gradle distribution + Maven
dependencies). JDK 21 is the build toolchain (`jvmToolchain(21)`).

## What's copied from Riff (values reimplemented, Riff is MIT)

- **Tokens**: exact M3 surface ladder (`#121214` bg → `#333438`),
  primary `#1DB954`, radii 0/4/8/12/16/28/full (Settings scales
  them), sidebar 288dp (drag-resizable 200–420dp), engine/queue
  drawer 435dp, mini-player 84dp.
- **Mesh background**: four soft radial colour meshes drifting with
  Riff's `meshFloat` keyframes, colours crossfading on track
  change; draggable anchors + blur/speed/brightness in
  Settings → Theme → Configure (280×160 preview, 24dp dots).
- **Motion**: M3 emphasized 400ms container/fade transitions,
  70ms-in/100ms-out hovers, jelly spring (overshoot) card hover +
  preset sheet, vinyl spin in Now Playing, shimmer sweep skeletons,
  droplet toasts, settings category transitions.
- **Drags**: frameless titlebar window-drag + custom caption
  buttons, sidebar edge resize, seek scrubber with pointer-capture
  preview (Wavy rail option from Riff Tracks settings), queue
  long-press reorder drawer, lyrics grab-to-pause auto-scroll,
  mesh dot drags.
- **Settings (Tier B)**: all eleven Riff sections — Interface,
  Theme, Banners, Tracks, Integrations, Storage, Advanced, About
  (incl. shortcuts/diagnostics), Custom themes, Plugins, Account —
  with Riff's option labels; shell options (opacity, scales, corner
  radius, wavy progress, performance mode, classic sidebar, mesh)
  persist UI-side; Core-backed options (song quality, online
  lyrics/metadata, download format/folder, ListenBrainz scrobbling,
  crash reports) read/write Rust Core `settings_snapshot`/`save`.
- **Font**: Inter (SIL OFL, `src/main/resources/fonts/OFL.txt`)
  substituted for Riff's Google Sans by owner decision; a font
  picker is a Settings option.

Screens: Home (shelves + shimmer), Search (300ms debounce, history,
chips, hover rows), Library, Downloads (job rows), Now Playing
takeover (vinyl, scrubber, lyrics highlight), Queue drawer,
Presets sheet, Settings. Title bar shows a live FPS counter.
