# Starforge Hyperdrive

**Live instrument:** [sebby1770.github.io/starforge-hyperdrive](https://sebby1770.github.io/starforge-hyperdrive/)

![Starforge showing Titan, a ringed planet, with the scene strip and control panel](docs/app.jpg)

A generative-light instrument you play in the browser. A Rust engine compiled to WebAssembly computes every pixel, and a small TypeScript interface sits on top. Pick a scene, steer it with the pointer, let your music drive it, then save a still, a video, or a link that reopens the exact frame.

- **Twenty scenes**, from a ray-traced black hole to the twelve classic light fields.
- **Sound both ways:** a synth voiced by the picture, or a track or microphone that drives it.
- **Take it with you:** PNGs up to 4K, phone wallpapers, video clips, and exact-frame links.
- **Put it anywhere:** [embed a live scene](#embedding-a-scene) in any page with one tag, or [render links from the command line](#command-line).
- **Works offline** after one visit, and installs as an app.
- **No backend and no tracking.** Nothing you make or play leaves the browser.
- The engine depends only on `libm`; the web bundle has no runtime dependencies.

![Singularity, Galaxy, Supernova, Hyperdrive, Julia, Titan, Shard and Horizon](docs/scenes.jpg)

## Quick start

Requirements:

- Node.js 22.12.0 or newer
- Stable Rust with the `wasm32-unknown-unknown` target

```bash
rustup target add wasm32-unknown-unknown
cd web
npm ci
npm run dev
```

Open the printed local URL. The build helper creates `web/public` automatically on a clean clone, compiles the locked Rust dependencies, and copies the generated WASM engine into place.

## Scenes

The deep-space scenes are each their own picture:

| Scene | What it draws | Pointer |
| --- | --- | --- |
| Singularity | A black hole, traced ray by ray through curved space | Orbits it; press to move in |
| Hyperdrive | Stars streaking past | Steers; press to jump |
| Galaxy | A seeded spiral with dust lanes | Tilts the disk |
| Titan | A ringed giant, with shadows cast both ways | Moves the sun |
| Supernova | An expanding shell of filaments | Shifts the burst |
| Horizon | A giant star setting over water | Moves the sun and skyline |
| Julia | A slowly morphing Julia set | Bends the fractal |
| Shard | A field of lit crystal | Moves the light |

The twelve classic modes (Aurora, Solar, Circuit, Tunnel, Nebula, Lattice, Prism, Vortex, Tide, Pulsar, Forge and Eclipse) share one field equation. Their engine pixels are bit-identical to v0.5, and `verify-wasm.mjs` checks that against stored hashes.

## Controls

- **Scene strip:** every scene, with a thumbnail.
- **Tune:** intensity, speed, hue, glow, seed and render quality.
- **Sound:** off, synth, a track of yours, or the microphone. Track and Mic push the picture with the bass. Microphone audio is analysed in the page and never recorded or sent.
- **MIDI:** connect a controller and the first four knobs you turn take over intensity, speed, hue and glow. Notes pick scenes, counting from C2 (36), where most pads start. The pairing is remembered. Needs a browser with Web MIDI, which Safari lacks.
- **Save image:** 1280 × 784, 1920 × 1080, 3840 × 2160, a 1440 × 3120 phone wallpaper, or a 2048 square. Each is rendered at that size, not enlarged.
- **Record video:** up to a minute, with the synth or track if one is on. MP4 where the browser can write it, otherwise WebM.
- **Vault:** up to 24 compositions kept in this browser.
- **Presets:** twenty starting points. **Tour** moves through the scenes on its own.
- **Pointer:** move to steer, press and hold to pull harder. A paused picture only follows a drag, so reaching for a button never disturbs it.

| Key | Action |
| --- | --- |
| `1`–`9`, `0`, `-`, `=` | The twelve classic modes |
| `[` `]` | Previous or next scene |
| `Space` | Play or pause |
| `R` / `Z` | New seed / undo |
| `T` | Tour |
| `S` | Keep in the vault |
| `E` / `V` / `C` | Save image / record video / copy link |
| `M` | Synth on or off |
| `P` / `H` / `F` | Controls panel / hide the interface / fullscreen |

Shortcuts stand aside while focus is on a control that uses the same key. If your system asks for reduced motion, Starforge opens on a paused frame and waits for you to press Play.

## Live telemetry

The meter cluster reports what the engine and renderer are actually doing:

| Meter | Source |
| --- | --- |
| FPS | Smoothed frame rate of the animation loop |
| Flux | `flux()` — mean per-pixel exposure of the frame just rendered, as a percentage of the engine's exposure clamp |
| Frame | GPU upload + draw time for the last presented frame |
| Backend | `WebGL2`, or `Canvas2D` where WebGL2 is unavailable, then `SIMD` while the four-pixel engine is in use, and `×N` while frames render on N worker threads |
| Render | Live engine resolution |

Flux comes from the engine itself, so it responds to scene, seed and pointer as well as intensity. The Frame meter adds engine time, upload and draw, which is also the number the adaptive quality acts on.

## From engine to screen

The engine's frame is uploaded to WebGL2, enlarged with a bicubic filter, given bloom and a colour grade, dithered against banding, and crossfaded when the scene changes. Saved images and videos go through the same passes, so they match what you saw. Without WebGL2 the engine's pixels are drawn directly on a 2D canvas, without the glow. If the browser drops the graphics context, the renderer rebuilds itself.

## Resolution

The engine renders into a runtime-selectable framebuffer. Every tier is a whole
multiple of a 160 x 98 tile, so changing quality re-renders the same composition
at more samples instead of reframing it.

| Tier | Resolution | Role |
| --- | --- | --- |
| Draft | 320 × 196 | Adaptive floor |
| Standard | 480 × 294 | |
| High | 640 × 392 | |
| Ultra | 960 × 588 | Held frame while quality is automatic |
| Max | 1920 × 1176 | The same, with SIMD and workers |

`Auto` opens at the floor, one tier up with a worker pool, or two with a pool and SIMD. It can also use 1280 × 784, and climbs only when the next tier up is *projected*
to fit inside the frame budget, so a machine is never shown a quality drop a
second after load, and the controller settles rather than oscillating between
two neighbouring tiers.

Pausing removes the frame budget entirely, so a held frame is rendered at Ultra
or Max even when playback was running at Draft. That is the state worth screenshotting.

Saved images can be any size up to 8192 on a side. The engine's buffer holds 1280 × 784, so a larger frame is rendered in strips and joined. A pixel depends only on its coordinate and per-frame constants, so the joins are exact; `verify-wasm.mjs` checks that for all twenty scenes. With the worker pool this happens off the main thread and the picture keeps moving.

Portrait frames widen the view so the subject still fits.

## Four pixels at a time

The engine is written once over a small `Lane` trait (`src/lane.rs`) and built
twice: once shading one pixel at a time, and once shading four neighbours with
WebAssembly SIMD. The page downloads the build its browser can run.

Every lane operation is the same correctly rounded IEEE operation at both widths,
with no fused multiply-add, so the two builds draw **bit-identical** pictures.
`scripts/compare-builds.mjs` checks that across all twenty scenes on every build.

Mean time for a 480 × 294 frame on one thread of an Apple M4 Pro:

| Build | Classic modes | Deep-space scenes |
| --- | --- | --- |
| 1.0.1 | 21.1 ms | 30.7 ms |
| 1.1.0, SIMD | 2.6 ms | 5.5 ms |

What `Auto` settles on there at 60 fps, with eight workers in Chromium:

| Scene | 1.0.1 | 1.1.0 |
| --- | --- | --- |
| Singularity | 480 × 294 | 960 × 588 |
| Hyperdrive | 640 × 392 | 1920 × 1176 |
| Titan | 960 × 588 | 1920 × 1176 |
| Aurora | 640 × 392 | 1920 × 1176 |

## Parallel rendering

Every pixel depends only on its own coordinate and a handful of per-frame
constants, so a frame can be cut into horizontal bands and rendered by several
independent engine instances at once. The control surface compiles the engine
once, hands the compiled module to a pool of Web Workers (one per core, minus
one for the UI thread, up to eight), and stitches their bands back together.

Measured for v0.5 on a classic mode with eight workers, including the cost of
copying every band back to the main thread:

| Resolution | 1 thread | 8 workers | Speedup |
| --- | --- | --- | --- |
| 320 × 196 | 10.2 ms | 1.6 ms | 6.4× |
| 640 × 392 | 41.8 ms | 7.3 ms | 5.7× |
| 960 × 588 | 90.0 ms | 13.0 ms | 6.9× |
| 1280 × 784 | 157.6 ms | 22.7 ms | 6.9× |

The stitched frame is **bit-identical** to a single-threaded render — not
approximately equal. `scripts/verify-wasm.mjs` proves it at every tier for 1, 3,
7 and 8 bands, with the framebuffer poisoned between bands so an unwritten row
cannot pass by coincidence; a native Rust test checks the same property.

Because rendering no longer competes with the UI thread, the adaptive
controller uses a looser budget while the pool is active (85% of the frame
interval rather than a fixed 16 ms), so the extra headroom turns into a higher
tier instead of idle cores.

The pool is strictly an accelerator. Frames render on the main thread until it
is ready, on machines with fewer than three cores, and permanently after any
worker failure; the Backend meter drops its `×N` suffix and the status line says
so. Frames are serialised and coalesced, so a burst of slider or pointer input
never queues up stale work.

## Shareable URL state

Instrument state is validated and encoded as query parameters:

```text
?mode=circuit&intensity=94&seed=1770&speed=150&quality=high
```

- `mode` is a scene name in lower case, such as `titan` or `aurora`.
- `hue` is rounded and clamped to `0`–`360`.
- `intensity` is rounded and clamped to `15`–`135`.
- `seed` is rounded and clamped to the unsigned 32-bit range.
- `speed` is rounded and clamped to `0`–`300`.
- `glow` is rounded and clamped to `0`–`100`.
- `t` holds the picture at that many milliseconds, and `x` and `y` place the pointer. They appear when you copy a link while paused, and the link reopens that exact frame.
- `quality` must be `auto`, `draft`, `standard`, `high`, `ultra`, or `max`.
- Missing or invalid values fall back to documented defaults.
- `speed`, `hue`, `glow` and `quality` are omitted when they sit at their defaults, so links
  minted before those controls existed still round-trip unchanged.

The browser address is updated in place as controls change. No composition data leaves the browser.

## Embedding a scene

**Copy code to embed this scene**, in the Save section, gives you this for whatever is on screen:

```html
<script type="module" src="https://sebby1770.github.io/starforge-hyperdrive/starforge-field.js"></script>
<starforge-field mode="titan" seed="12" hue="40" style="height: 60vh"></starforge-field>
```

The attributes are the share-link parameters above. `t` holds the frame at that moment, as in a link. The element also takes:

| | |
| --- | --- |
| `paused` | Hold the picture. `play()` and `pause()` do the same from a script |
| `interactive` | Steer with the pointer |
| Children | Laid out on top of the picture |
| `load`, `error` | Events, once the first frame shows or if none can |

The script is one self-contained file, so you can also copy it to your own site. It carries both engines and is under 100 KB compressed. A field starts when it is about to scroll into view and stops when it leaves, all fields on a page share one engine and at most four workers, and systems that ask for reduced motion get a still until `play()` is called. The picture is hidden from screen readers; describe it in your page if it carries meaning.

A page with a Content Security Policy needs the script's origin and `'wasm-unsafe-eval'` in `script-src`, `data:` in `connect-src` and `'unsafe-inline'` in `style-src`. Add `blob:` to `worker-src` to draw on several threads; without it, a field uses the page's own.

## Command line

`starforge` renders links without a browser, at up to 8192 pixels a side and any length:

```bash
cargo install --path cli
starforge still titan --size 4k
starforge video "mode=singularity&seed=7&hue=40" --seconds 20 -o loop.mp4
```

It takes a link copied from the page, only its query, or the name of a scene. The glow and colour grade are the page's own, done on the CPU: five test images matched the page's saved files to within 2 levels in 255. Video needs [ffmpeg](https://ffmpeg.org). `starforge help` lists every option.

## Build and verification

Run the complete web and WASM verification:

```bash
cd web
npm test
```

This command performs a clean production build, TypeScript type-check, Rust release build for `wasm32-unknown-unknown`, and a Node-based WASM contract test. The verifier checks:

- every public WASM export and framebuffer memory bounds;
- the RGBA contract at every rung of the resolution ladder, including that each
  tier renders a complete opaque frame and addresses only memory it owns;
- `set_resolution` clamping outside the supported scale range;
- deterministic output for identical inputs;
- opaque, nonblank, non-flat frame output;
- that all twenty modes render lit frames and that no two of them alias;
- material visual changes across modes and seeds;
- distinct output for adjacent seeds at the top of the unsigned 32-bit range;
- renderer mode wrapping and intensity clamping;
- that strips reassemble exactly, and that the classic modes match v0.5.

The browser-free keyboard contract check also verifies that global shortcuts yield to native interactive-element activation.

Run the native Rust checks independently:

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace   # the engine and the command line
cargo check --locked --release --target wasm32-unknown-unknown
```

The native suite covers exported dimensions, state normalisation, deterministic rendering, opacity, visual differentiation, palette bounds, and tone mapping. GitHub Actions runs these checks, dependency auditing, and the complete web build on every pull request and push to `main`.

Test the built site in real browsers, after `npm run build`:

```bash
cd e2e
npm ci
npx playwright install
npm test
```

These cover share links, both engines saving identical files, image sizes, the phone layout, MIDI, embedding and offline use. CI runs them in Chromium, Firefox and WebKit.

Audit the locked web dependency tree:

```bash
cd web
npm audit --audit-level=high
```

## Production build

```bash
cd web
npm run build
```

The static application is emitted to `web/dist`. It can be hosted on any static file service; Vite uses relative asset paths so project subpaths work without configuration.

## Architecture

```text
src/lib.rs                  no_std renderer, C ABI and Rust API
src/scenes.rs               the eight deep-space scenes
src/classic.rs              the twelve classic modes
src/lane.rs                 one or four pixels at a time, with one interface
src/vector.rs               the four-lane operations for wasm, Arm and the rest
src/fastmath.rs             fast sin/cos/exp, error-bounded against std
cli/                        the starforge command
scripts/build-wasm.sh       locked Rust-to-WASM builds, with and without SIMD
scripts/compare-builds.mjs  checks that the two draw the same pictures
scripts/write-service-worker.mjs  lists the build's files for offline use
scripts/verify-wasm.mjs     ABI, strip and classic-hash checks
web/src/main.ts             the instrument: playback, input, saving, status
web/src/instrument-state.ts scenes, presets, limits and the link format
web/src/engine.ts           typed wrapper around the wasm exports
web/src/load-engine.ts      picks and downloads the right build
web/src/governor.ts         automatic quality
web/src/field-element.ts    <starforge-field>, for other sites
web/src/midi.ts             MIDI controllers
web/service-worker.js       offline use
web/src/render-pool.ts      splits frames across workers
web/src/render-worker.ts    one worker with its own engine
web/src/renderer.ts         WebGL2 passes and the Canvas2D fallback
web/src/sound.ts            synth, track and microphone
web/src/recorder.ts         video capture
web/src/vault.ts            compositions kept on this device
web/src/effects.ts          hiding and idle fading of the interface
e2e/                        browser tests of the built site
```

The WebAssembly boundary remains intentionally small: memory, dimensions,
maximum dimensions, mode count, resolution or frame-size selection, framebuffer
pointer, whole, banded and strip rendering, flux readback, pointer input, mode, intensity, hue, and
seed. Rendering uses a statically sized internal RGBA buffer — allocated for the
1280 × 784 and reused strip by strip above that — with no allocator, no
dependency beyond `libm`, and no network access.

### Engine performance

The field equation evaluates roughly fifteen transcendental terms per pixel, so
frame cost is what caps resolution. v0.3.0 attacks that directly:

- per-frame and per-octave trigonometry that was being recomputed for every
  pixel is now hoisted out of the loop;
- `sin`, `cos`, and `exp` are replaced by error-bounded approximations
  (`src/fastmath.rs`), each pinned against `std` by a test.

Measured in Node on the shipped `wasm32-unknown-unknown` build:

| Build | ns/pixel | 320 × 196 frame |
| --- | --- | --- |
| v0.2.0 | 328 | 20.6 ms |
| v0.3.0 | 153 | 9.6 ms |
| v0.5.0, 8 workers | 25 | 1.6 ms |

Hand-rolled `floor` and `sqrt` were tried and reverted: `libm` already lowers
both to a single machine instruction, so replacing them was a measured
regression.

## Troubleshooting

- **Rust target missing:** run `rustup target add wasm32-unknown-unknown`.
- **WASM fails to load:** use `npm run dev` or `npm run preview`; browsers do not reliably fetch WASM when `index.html` is opened directly from disk.
- **Clipboard blocked:** the address bar still contains the canonical share URL.
- **Fullscreen blocked:** browser policy may require the button to be clicked directly instead of using a keyboard shortcut.
