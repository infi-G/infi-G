# Local patches

Vendored from the crates.io archive `opus-decoder-0.1.1.crate`
(SHA-256 `15ae32c275dabb0cd2c863460bf349e9abc3568ba2abf0f9eb7b7d2edeeed07e`).
Only one change is present; everything else is byte-identical to the archive.

## `src/celt/vq.rs`: collapse mask is built in `u32`

`extract_collapse_mask` built a bit per short block in a `u8`:

```rust
let mut mask = 0u8;
...
mask |= 1 << i;
```

When a real stream reaches a band with more than 8 short blocks, `i` is 8 or
more and the `u8` shift panics in debug builds (`attempt to shift left with
overflow`); a release build wraps the shift count and silently drops the block.
libopus computes the same mask in `unsigned` and stores it in the
`unsigned char` array, so the fix follows the reference implementation:
compute in `u32`, store the low byte exactly as before.

No other file, threshold, format or API is touched. Upstream report:
`docs/upstream/opus-decoder-vq-mask.md`.
