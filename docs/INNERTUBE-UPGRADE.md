# Updating the vendored `innertube-rs` (DECISION #19)

The streaming chain depends on `innertube-rs` **0.12.0**, vendored at
`vendor/innertube-rs` (MIT, licence kept) and wired through
`[patch.crates-io]` in the workspace `Cargo.toml`. One local change is carried:
`.http1_only()` in `vendor/innertube-rs/src/core/session.rs` (E-005). Without
it YouTube answers the session bootstrap with HTTP/2 stream resets and nothing
resolves.

**When to run this:** once a month, and immediately when the `health` lines
show **both** InnerTube clients failing (`overall=degraded` or `down` with
`client=web_remix` and `client=android_vr` both `transient`/`permanent`). A
single failing client is not a reason to bump.

## Steps

1. **Read the upstream release notes.** Check the `innertube-rs` crate page and
   its repository for breaking changes to session bootstrap, `ClientType`, or
   the JSON shapes the two clients rely on. No note is a reason to wait; a
   security fix is a reason to go now.

2. **Fetch the upstream archive** for the version you intend to use (here
   `0.12.0`; substitute the new version everywhere):

   ```bash
   mkdir -p /tmp/innertube-upstream
   curl -L "https://crates.io/api/v1/crates/innertube-rs/0.12.0/download" \
     -o /tmp/innertube-upstream/innertube-rs-0.12.0.crate
   tar -xzf /tmp/innertube-upstream/innertube-rs-0.12.0.crate -C /tmp/innertube-upstream
   ```

3. **Diff the vendored copy against the archive.** The only difference must be
   the patch itself (and the normalized `Cargo.toml`, which Cargo rewrites on
   publish):

   ```bash
   diff -ru vendor/innertube-rs/src /tmp/innertube-upstream/innertube-rs-0.12.0/src
   ```

   Expected: one hunk in `src/core/session.rs` adding `.http1_only()` (with its
   two-line comment) to the `reqwest::Client::builder()` chain. **Any other
   hunk is a finding:** either the vendor copy drifted (restore it from the
   archive and re-apply only the patch) or the new upstream version changed the
   builder, in which case re-evaluate the patch rather than copy it blindly.

4. **Replace the vendored copy and re-apply the patch.** Copy the archive over
   `vendor/innertube-rs` (keeping the archive's `LICENSE`), then add the same
   builder call in the new `session.rs`:

   ```rust
   let http_client = reqwest::Client::builder()
       .cookie_store(true)
       .gzip(true)
       .brotli(true)
       // infi-G patch: YouTube resets HTTP/2 streams from non-browser TLS
       // fingerprints (hyper Http2 Reset PROTOCOL_ERROR). Force HTTP/1.1.
       .http1_only()
       .build()
       .map_err(InnertubeError::Network)?;
   ```

   Update the `[patch.crates-io]` comment and this file if the version changed.

5. **Prove resolution and playback live.**

   ```bash
   cargo run --example resolve -- dQw4w9WgXcQ
   cargo run --example resolve -- kJQP7kiw5Fk
   cargo run --example resolve -- 9bZkp7q19f0
   cargo run --example play -- dQw4w9WgXcQ 30
   ```

   All four must succeed. `play` must stay audible for the full 30 s with no
   `403` refresh storm. Then run the health check and keep its JSON:

   ```bash
   INFI_G_LOG_DIR=target/tmp/health-upgrade cargo run --example health
   ```

   `overall` must be `ok` and the canary must be `permanent`.

6. **Run the gates** from `consult/IMPLEMENTER.md` at Tier 2 (both clippy runs
   and `INFI_REQUIRE_FFMPEG=1 cargo test`), in the working tree and in a fresh
   clone at the pushed SHA. The Opus conformance suite is part of this: a
   session change that silently narrows formats must show up there.

7. **Record the result in `docs/ERRORS.md` E-005** (a dated line: old version →
   new version, the diff's hunk count, the four live commands, the health
   verdict). If HTTP/2 resets return, E-005 reopens: the patch is missing or
   the builder changed.

## Rollback

Revert the version bump as one commit:

```bash
git revert <bump-commit>
cargo update -p innertube-rs
cargo test
```

The vendored tree and `Cargo.lock` move together, so a revert restores the
known-good 0.12.0 plus the patch. If playback is broken and a revert is not
possible quickly, delete the three `Client::CHAIN` clients from
`streaming::default_sources` (leaving yt-dlp as the only source) as a stopgap;
that is a code change and needs its own fix-forward commit, not a silent edit.

## What not to do

- Do not carry a second patch. Everything else in the vendored copy must be
  byte-identical to the upstream archive.
- Do not "fix" a failing source by relaxing the classification text in
  `streaming::resolve` or `streaming::ytdlp` in the same commit. Message-text
  matching is debt 18; a drift is recorded and handled separately.
- Do not let the tool update itself, and do not add an auto-updater for
  `innertube-rs`: a version bump is a reviewed change with a live proof.
