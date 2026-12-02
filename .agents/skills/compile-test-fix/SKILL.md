---
name: compile-test-fix
description: Build-test-lint gate that must pass before any commit — compile Rust core and Kotlin UI, run tests, run clippy with warnings denied, and fix failures by fixing the cause. Use after writing or changing any code, and before committing.
---

# Compile → Test → Lint → Fix

After writing **any** code:

```
1. Build        → fix errors → rebuild → repeat until clean
2. Test         → fix failures → retest → repeat until green
3. Lint         → fix warnings → repeat until clean
4. Only then commit
```

## Commands

Rust core:

```sh
cargo build -p core
cargo test -p core
cargo clippy -p core --all-targets -- -D warnings
cargo fmt --check
```

Kotlin / Compose Multiplatform:

```sh
./gradlew :app:shared:compileKotlin
./gradlew :app:shared:test
./gradlew :app:shared:lint          # Android target; may be `lintDebug`
./gradlew :app:androidApp:assembleDebug
```

Windows desktop target:

```sh
./gradlew :app:desktop:run           # verify it launches, not just compiles
```

## Rules

- Never commit code that does not compile.
- Never commit code that fails tests.
- Never skip, delete, weaken or `@Ignore` a test to make the gate green. Fix the
  cause. If the requested behaviour genuinely makes a test obsolete, explain why
  and verify the new behaviour.
- Do not add `@Suppress`, `#[allow(...)]`, `--force` or equivalent to silence a
  real warning.
- When piping output (`| tail`, `| grep`), preserve the exit status:
  `set -o pipefail` or capture `$?` explicitly. A prettified failure that exits 0
  is worse than no check.
- Report a check that failed or could not run as a limitation — never as a pass.
- Re-run the affected check after every repair; earlier green runs do not cover
  later edits.
- Commit message format: `feat:`, `fix:`, `refactor:`, `perf:`, `docs:`, `test:`.
