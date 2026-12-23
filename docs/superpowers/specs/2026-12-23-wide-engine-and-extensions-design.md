# Wide engine and extensions (1.1.0)

## Why

1.0 made the pictures good. What held them back was time per pixel: on automatic
quality most scenes played at 640 × 392 or below. The scenes also only existed
inside one page. This release makes the engine several times faster, spends that
on resolution, and lets the scenes be used elsewhere.

## Decisions

**One engine source, two widths.** Every field equation is generic over `Lane`,
which is `f32` or four of them. Alternatives were a second hand-written SIMD
engine, which would drift from the first, and compiler auto-vectorisation, which
does not survive the early exits in the ray marchers.

**Bit-identical, not close.** A share link promises the same picture, so SIMD may
not change a single pixel. That rules out fused multiply-add and reciprocal
estimates, and means exposure is summed in pixel order. In return, tests can
compare exactly.

**Two files rather than one.** WebAssembly has no way to test for SIMD inside a
module, so the page validates a tiny probe and downloads one of two builds. If the
SIMD file fails for any reason it falls back to the other.

**The element is one file.** Both engines and the worker are inlined. It costs
about 20 KB of engine that a given browser will not use, and buys an embed that
works from any origin with nothing else to host and no version skew.

**The command line shares the engine, not the shaders.** Glow and grade are
ported to the CPU and checked against images saved by the page.

**MIDI pairs by touch.** A learn mode needs an interface to explain it. Turning a
knob already says which knob is meant.

**The page is network-first offline.** Assets have hashed names and can come from
the cache, but the page itself must not go stale, so the saved copy is only used
when the network fails or takes over three seconds.

## Not done

- WebGPU: the engine is the point of the project, and it is Rust on the CPU.
- Threads through `SharedArrayBuffer`: GitHub Pages cannot send the headers.
