# infi-G desktop shell (U1 spike → M7)

Compose Desktop (Kotlin/JVM) shell over the frozen Rust core.
Mock-state UI proving shell, spacing, tokens and animations;
backend calls currently go through one JNA proof-of-link
(`infi_g_version` in `core/src/ffi.rs`).

## Run

```bash
# 1. Build the Rust cdylib (Windows: produces target\debug\infi_g_core.dll)
cargo build -p infi-g-core

# 2. Run the app (JDK 21)
./gradlew :app:run
```

To make the title bar show the real core version instead of
`core (mock …)`, point JNA at the built library, e.g.:

```bash
./gradlew :app:run -Djna.library.path=<repo>/target/debug
# or copy infi_g_core.dll/.so next to the app jar
```

Needs network on first build (Gradle distribution + Maven
dependencies). JDK 21 is the build toolchain (`jvmToolchain(21)`).

## Layout notes (borrowed scales)

- Rail 248dp, page padding 24dp, gaps 16dp, shelf art 168dp,
  card radius 16dp, mini-player 84dp — Riff's desktop spacing.
- Surface ladder `#121212/#181818/#252525`, hairline `#242728`,
  pill search + circular transport — Spotify/Raycast tokens via
  getdesign (see `docs/UI-UX.md`).
- Animations are tweens/springs only (no backdrop blur): screen
  crossfade+slide, spring nav pill, animated accent tint, preset
  sheet slide-up, shimmer placeholders.
