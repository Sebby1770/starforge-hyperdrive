# Changelog

All notable changes to **starforge-hyperdrive** are documented here.

## Unreleased

### Fixed

- A clean build could fail now and then, because its two engine builds raced to
  create the same folder.

## 1.1.0 - 2026-12-23

### Added

- A SIMD engine that shades four pixels at a time, about eight times as fast in
  the classic modes and five times in the deep-space scenes. Browsers without
  WebAssembly SIMD get the other build. Both draw bit-identical pictures.
- A Max quality tier, 1920 × 1176. Automatic quality reaches it where it fits, and
  held frames use it with SIMD and workers.
- `<starforge-field>`, an element that puts a live scene on any page, and a button
  that copies the code for the scene on screen.
- `starforge`, a command that renders links to PNG and video without a browser.
- Offline use after one visit, and installing as an app.
- MIDI control: the first four knobs turned set the sliders, and notes pick scenes.
- Browser tests in Chromium, Firefox and WebKit.

### Changed

- The engine is written over a `Lane` trait and has a safe Rust entry point,
  `Picture::draw_rows`. Every scene draws exactly what it drew in 1.0.1.

## 1.0.1 - 2026-12-23

### Changed

- Singularity renders in a little over half the time. Rays now follow the
  photon orbit equation in their own plane instead of stepping through space,
  which is also more accurate, so stars and the photon ring sit very slightly
  differently from 1.0.0.
- The photon ring is a continuous line rather than a string of dashes.
- Auto quality learns what a frame really costs at each size, so it no longer
  stays coarse when a sharper size would fit. With workers it opens one size up.

## 1.0.0 - 2026-12-23

### Added

- Eight deep-space scenes: Hyperdrive, Singularity, Galaxy, Supernova, Julia,
  Titan, Shard and Horizon.
- WebGL2 finishing: bicubic enlargement, bloom with a Glow control, colour grade,
  dithering, and a crossfade between scenes.
- Sound that drives the picture, from a track or the microphone, and a synth in
  place of the old drive tone.
- Image sizes up to 4K, phone and square; video recording; a vault; undo; a tour;
  eight more presets.
- Links copied while paused reopen the exact frame, pointer included.
- Engine exports `set_frame`, `render_strip` and `max_strip_rows` for frames of
  any size up to 8192 on a side.

### Changed

- New interface: a scene strip along the bottom and one Controls panel, so the
  picture fills the window.
- A paused picture stays put unless you drag it.
- Development needs Node.js 22.12 or newer.

### Fixed

- The picture was drawn upside down with WebGL2, and pointer steering with it.
- Playback ran at 30 fps on 60 Hz displays.
- Saved images were missing the on-screen colour grade.
- A lost graphics context left the canvas blank until a reload.
- High-severity advisories in development dependencies.

### Compatibility

Old links still open, and the classic modes' engine pixels are bit-identical to
0.5.0. On screen they now appear the right way up and with a little glow; set
Glow to 0 to remove it.

## 0.5.0 - 2026-10-01

### Added

- **Parallel rendering.** Frames are split into horizontal bands and rendered on
  a pool of Web Workers (one per core minus one, up to eight), each with its own
  engine instance instantiated from a single shared compiled module. Measured
  speedup with eight workers, including copying every band back: 6.4x at
  320 x 196, 5.7x at 640 x 392, 6.9x at 960 x 588 and 1280 x 784.
- `render_band(elapsed_ms, y_start, y_end)` engine export: renders a slice of
  the frame at its absolute offset and returns the slice's summed exposure, so
  band sums recover the exact frame mean. Bounds clamp to the active frame.
- Contract checks that the stitched frame is bit-identical to a whole-frame
  render at every tier for 1, 3, 7 and 8 bands (`verify-wasm.mjs`, and a native
  Rust test), with the framebuffer poisoned between bands.
- 18 pool tests driven by fake workers that answer out of order: assembly at the
  right rows, flux recovery, serialisation, clamping, disposal, and every
  failure path.

### Changed

- **PNG export no longer freezes or flickers the UI.** With the pool, the
  1280 x 784 frame renders entirely on worker threads and the visible canvas is
  never resized. Measured longest main-thread frame gap during an export: 12 ms,
  against roughly 150 ms of blocked main thread before.
- Auto quality uses a budget of 85% of the frame interval while the pool is
  active. The fixed 16 ms budget existed to leave the main thread headroom,
  which no longer applies once the engine runs off it.
- The Backend meter shows `xN` while N workers are rendering.

### Fixed

- The README claimed the engine had no dependencies; it depends on `libm`.

### Compatibility

The pool is purely an accelerator: frames render on the main thread until it is
ready, on machines with fewer than three cores, and permanently after any worker
failure. Share links and the PNG output are unchanged.

## 0.4.1 - 2026-09-09

### Fixed

- Clippy 1.98 rejects `chunks_exact` with a constant size under `-D warnings`.
  Tests now walk pixels with `as_chunks`.
- `wasm-opt` on GitHub Pages validated MVP only and rejected rustc's saturating
  float-to-int. The build script enables the features rustc actually emits, and
  copies the unoptimized module if optimization still fails.

## 0.4.0 - 2026-09-09

Twelve instruments, not eight palettes.

### Added

- Four field modes: Tide, Pulsar, Forge, Eclipse. Keyboard `1`–`9`, `0`, `-`, `=`.
- Each mode now has its own field mix, not just a palette swap.
- Hue control (0–360°), carried in the share link when it is not zero.
- Optional flux-driven drive audio (`M`). Off until you turn it on.
- Four more presets: Flood, Beacon, Crucible, Occultation.

### Changed

- Share-link contract now round-trips `hue` the same way it already did `speed`
  and `quality`: omitted at the default, clamped otherwise.
- WASM ABI verifier checks hue rotation and all twelve modes.

## 0.3.0 - 2026-09-07

### Added

- Runtime-selectable render resolution. The engine renders into a statically
  sized framebuffer at any whole multiple of a 160 x 98 tile from 320 x 196 up
  to 1280 x 784, exposed as `set_resolution`, `max_width`, and `max_height`.
- Adaptive quality. With `Auto` selected, the control surface measures engine
  frame cost and climbs the tier ladder only when the next rung is projected to
  fit the budget, so it settles instead of oscillating and never opens on a
  quality it has to drop a second later.
- Held frames render at a higher tier. Pausing removes the frame budget, so a
  paused composition is re-rendered at 640 x 392 even when playback was running
  at 320 x 196.
- Four new field modes and palettes: Nebula, Lattice, Prism, and Vortex, taking
  the instrument to eight. `mode_count` is exported so the control surface fails
  loudly rather than silently disagreeing with the engine.
- A speed control (0-300%) and a render-quality selector, both carried in the
  share link as `speed` and `quality`.
- Eight curated presets.
- A live demo, deployed to GitHub Pages on every push to `main`.
- `src/fastmath.rs`: error-bounded `sin`, `cos`, and `exp` approximations, each
  pinned against `std` by a test.

### Changed

- **PNG export is now a native render rather than an upscale.** Earlier releases
  drew the 320 x 196 preview canvas into a 1280 x 784 buffer with bilinear
  smoothing and called the result high-resolution. The engine is now retargeted
  to 1280 x 784 and renders the composition again, so the saved file carries
  detail the preview never had. The preview tier is restored afterwards, and
  also on failure.
- The engine is roughly 2.1x faster: 328 ns/pixel to 153 ns/pixel on the shipped
  wasm build, or 20.6 ms to 9.6 ms for a 320 x 196 frame. Per-frame and
  per-octave trigonometry that was being recomputed for every pixel is hoisted
  out of the loop, and the transcendental calls now go through `fastmath`.
- The Frame meter reports engine time as well as GPU upload and draw, so it
  matches the number the adaptive controller acts on.
- Keyboard mode selection covers `1`-`8`.

### Fixed

- Completed the unfinished merge between the tested-engine and WebGL lineages.
  The half-resolved tree had kept the CPU-only control surface while leaving
  `web/src/renderer.ts` and `web/src/effects.ts` orphaned, so three features the
  0.2.0 notes already claimed were silently absent from the running app:
  - **The flux meter was fake.** It echoed the intensity slider because the Rust
    `flux()` export had been dropped in the merge. The engine now accumulates
    mean per-pixel exposure again and the meter reads it back per frame.
  - **The WebGL renderer was dead code.** Rendering went straight to a 2D
    context; it now runs through `createRenderer()` (WebGL2, Canvas2D fallback)
    and reports the live backend and frame time.
  - **Hide-UI and spotlight cards were dead code.** `initUiChrome()` and
    `initSpotlightCards()` were never called and their markup hooks were absent.
- Telemetry now refreshes on every control change, not only inside the animation
  loop, so meters stay correct while playback is paused.
- Canvas2D fallback rebuilds its `ImageData` when the engine reports different
  frame dimensions instead of throwing on a length mismatch.
- Moved the Hide-UI toggle into the header; as a child of the control dock it
  hid itself, stranding pointer users in a chrome-less view.
- The `H` (hide UI) shortcut bypassed the interactive-target guard that every
  other shortcut respects: it checked only for a text input, so it fired while a
  button or slider held focus, contradicting the documented shortcut contract
  and stealing the key from the focused control. It now shares the same guard,
  with a regression test.
- The Rust test suite raced itself. Several tests drive the exported ABI, which
  reads and writes process-wide statics, while the default runner executes them
  in parallel. Those tests now serialise on a shared lock.

### Removed

- Nothing. Share links minted before this release still open unchanged; `speed`
  and `quality` fall back to their defaults.

## [0.2.0] - 2026-07-04

### Added
- WebGL texture renderer with Canvas2D fallback (`web/src/renderer.ts`)
- Real `flux()` WASM export and cockpit flux meter
- Render timing meter (WASM + GPU upload + draw)
- React Bits–inspired UI polish:
  - Soft aurora background layer
  - Spotlight card hover glow
  - Animated gradient title text
  - Rotating glow borders on controls
- Hide UI mode (`H` key / button) for clean demos
- Favicon and theme color meta tags
- `CHANGELOG.md`, expanded README, GitHub Actions CI

### Changed
- Loading and error overlays use glass spotlight cards
- Pointer capture lifecycle fixes and keyboard shortcuts
- Shareable URL state for mode, intensity, and seed
- `prefers-reduced-motion` lowers animation frame rate

### Fixed
- WASM build script creates `web/public/` automatically
- Stuck pointer-down state on gesture cancel

## [0.1.0] - 2026-07-04

### Added
- Initial Rust + WASM pixel engine with four visual modes
- TypeScript/Vite cockpit shell
- Production build and WASM verification script