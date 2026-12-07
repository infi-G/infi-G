# Upstream report: `extract_collapse_mask` panics on real Opus streams

This is a ready-to-file report for the `opus-decoder` crate. The owner decides
whether to file it; no agent files anything on another project's repository.

Crate: `opus-decoder` 0.1.1 (crates.io)
File: `src/celt/vq.rs`, `extract_collapse_mask`

## Symptom

Decoding a real 213 s YouTube music stream (`audio/webm; codecs="opus"`,
itag 251, 48 kHz stereo, 136 544 bit/s) panics in a debug build at 7 368 frames
(0.153 s):

```
thread 'main' panicked at opus-decoder-0.1.1\src\celt\vq.rs:118:21:
attempt to shift left with overflow
```

`ffmpeg` decodes the same bytes cleanly, so the bitstream is valid.

## Cause

`extract_collapse_mask` builds one mask bit per short block in a `u8`:

```rust
fn extract_collapse_mask(iy: &[i32], n: usize, b: usize) -> u8 {
    ...
    let mut mask = 0u8;
    for i in 0..b {
        ...
        if nonzero != 0 {
            mask |= 1 << i;
        }
    }
    mask
}
```

Real music reaches a quantization block count `b` of 16 (observed `lm = 3`,
`frame_size = 960`, `b = 16`, `blocks_quant = 16`, `blocks_orig = 8`), so
`1u8 << 8` overflows. Debug builds panic; a release build with overflow checks
off wraps the shift count and silently drops the block bit, which can misapply
anti-collapse on transient frames.

## Minimal reproduction

Any real music stream with itag 251 reproduces it; the synthetic two-tone
fixture used by the crate's conformance tests does not. A 6 s stereo tone-burst
file also reaches `b = 16` and panics:

```bash
ffmpeg -f lavfi -i "aevalsrc=0.9*sin(2*PI*440*t)*exp(-25*mod(t\,0.11))|\
        0.9*sin(2*PI*554.37*t)*exp(-25*mod(t+0.04\,0.13)):s=48000:d=6" \
       -ac 2 -c:a libopus -b:a 128k -frame_duration 20 -application audio toneburst.webm
```

Decoding that file with 0.1.1 panics at the same line.

## Suggested fix

libopus computes the mask in `unsigned` and stores it as an `unsigned char`, so
the low byte is what anti-collapse consumes. Compute in `u32` and cast once:

```rust
let mut mask = 0u32;
...
mask |= 1u32 << i;
...
mask as u8
```

That is the whole change; measured locally, the panic disappears and the
decoder matches `ffmpeg` on the reproduction above (−94.6 dBFS whole-file).

## Adjacent observation (not part of this bug)

On dense broadband transient content (noise bursts and clicks, 64 kbit/s),
output after the fix still differs from libopus by about −37 dBFS whole-file.
Steady noise (−99 dBFS), tone bursts (−95 dBFS) and three real music streams
(−101 to −76 dBFS whole-file) match, so the divergence is confined to content
where anti-collapse injects noise into many collapsed bands; the injected noise
sequence may not match libopus. Worth a separate look, but it is unrelated to
the mask width.
