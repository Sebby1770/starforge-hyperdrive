import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

// Checks one build of the engine, named on the command line.
const rootDir = dirname(dirname(fileURLToPath(import.meta.url)));
const wasmName = process.argv[2] ?? "starforge_hyperdrive.wasm";
const wasmPath = join(rootDir, "web", "src", "wasm", wasmName);
const bytes = await readFile(wasmPath);
const { instance } = await WebAssembly.instantiate(bytes, {});
const engine = instance.exports;

const requiredFunctions = [
  "width",
  "height",
  "max_width",
  "max_height",
  "mode_count",
  "set_resolution",
  "framebuffer_ptr",
  "render",
  "render_band",
  "render_strip",
  "lane_width",
  "set_frame",
  "max_strip_rows",
  "flux",
  "set_pointer",
  "set_mode",
  "set_intensity",
  "set_hue",
  "reseed"
];

for (const name of requiredFunctions) {
  if (typeof engine[name] !== "function") {
    throw new Error(`Missing WASM function export: ${name}`);
  }
}

if (!(engine.memory instanceof WebAssembly.Memory)) {
  throw new Error("Missing WASM memory export.");
}

const MIN_SCALE = 2;
const MAX_SCALE = 8;
const TILE_WIDTH = 160;
const TILE_HEIGHT = 98;
const MODE_COUNT = 20;

if (engine.mode_count() !== MODE_COUNT) {
  throw new Error(`Engine reports ${engine.mode_count()} modes, expected ${MODE_COUNT}.`);
}

if (engine.max_width() !== TILE_WIDTH * MAX_SCALE || engine.max_height() !== TILE_HEIGHT * MAX_SCALE) {
  throw new Error(
    `Unexpected maximum resolution: ${engine.max_width()}x${engine.max_height()}`
  );
}

// The scale ladder is the contract the adaptive controller and the PNG exporter
// both rely on, so walk every rung and prove the engine reports back exactly the
// geometry the control surface will allocate views against.
for (let scale = MIN_SCALE; scale <= MAX_SCALE; scale += 1) {
  const applied = engine.set_resolution(scale);

  if (applied !== scale) {
    throw new Error(`set_resolution(${scale}) reported ${applied}.`);
  }

  const tierWidth = engine.width();
  const tierHeight = engine.height();

  if (tierWidth !== TILE_WIDTH * scale || tierHeight !== TILE_HEIGHT * scale) {
    throw new Error(`Scale ${scale} produced ${tierWidth}x${tierHeight}.`);
  }

  const tierPointer = engine.framebuffer_ptr();
  const tierLength = tierWidth * tierHeight * 4;

  if (tierPointer < 0 || tierPointer + tierLength > engine.memory.buffer.byteLength) {
    throw new Error(`Scale ${scale} framebuffer points outside WASM memory.`);
  }

  // Every tier must render a complete, opaque frame — a partially written
  // buffer would surface as torn edges only at that one quality setting.
  engine.set_mode(0);
  engine.set_intensity(0.9);
  engine.reseed(1770);
  engine.render(1500);
  const tierFrame = new Uint8Array(engine.memory.buffer, tierPointer, tierLength);

  for (let index = 3; index < tierFrame.length; index += 4) {
    if (tierFrame[index] !== 255) {
      throw new Error(`Scale ${scale} left byte ${index} non-opaque.`);
    }
  }
}

if (engine.set_resolution(0) !== MIN_SCALE || engine.set_resolution(9999) !== MAX_SCALE) {
  throw new Error("set_resolution does not clamp out-of-range scales.");
}

// Run the renderer checks below at the default preview tier.
engine.set_resolution(MIN_SCALE);
const width = engine.width();
const height = engine.height();
const framebufferPointer = engine.framebuffer_ptr();
const frameLength = width * height * 4;

if (width !== 320 || height !== 196) {
  throw new Error(`Unexpected framebuffer dimensions: ${width}x${height}`);
}

if (framebufferPointer < 0 || framebufferPointer + frameLength > engine.memory.buffer.byteLength) {
  throw new Error("Framebuffer export points outside WASM memory.");
}

function renderScenario({ mode, intensity, seed, pointerX, pointerY, pointerDown, elapsedMs, hue = 0 }) {
  engine.reseed(seed);
  engine.set_mode(mode);
  engine.set_intensity(intensity);
  engine.set_hue(hue);
  engine.set_pointer(pointerX, pointerY, pointerDown);
  engine.render(elapsedMs);

  const frame = new Uint8Array(
    engine.memory.buffer,
    engine.framebuffer_ptr(),
    frameLength
  ).slice();
  let litPixels = 0;
  let saturatedPixels = 0;
  let checksum = 0;
  let minEnergy = Number.POSITIVE_INFINITY;
  let maxEnergy = 0;

  for (let index = 0; index < frame.length; index += 4) {
    const energy = frame[index] + frame[index + 1] + frame[index + 2];

    if (energy > 18) {
      litPixels += 1;
    }

    if (energy > 744) {
      saturatedPixels += 1;
    }

    if (frame[index + 3] !== 255) {
      throw new Error(`Non-opaque pixel at byte ${index}.`);
    }

    minEnergy = Math.min(minEnergy, energy);
    maxEnergy = Math.max(maxEnergy, energy);
    checksum = (checksum + energy * (index + 17)) >>> 0;
  }

  return {
    frame,
    checksum,
    coverage: litPixels / (width * height),
    saturation: saturatedPixels / (width * height),
    energyRange: maxEnergy - minEnergy
  };
}

function differenceRatio(left, right) {
  let changedPixels = 0;

  for (let index = 0; index < left.length; index += 4) {
    if (
      left[index] !== right[index] ||
      left[index + 1] !== right[index + 1] ||
      left[index + 2] !== right[index + 2]
    ) {
      changedPixels += 1;
    }
  }

  return changedPixels / (width * height);
}

const baselineInput = {
  mode: 2,
  intensity: 0.94,
  seed: 1770,
  pointerX: 0.18,
  pointerY: -0.24,
  pointerDown: 1,
  elapsedMs: 2400
};
const baseline = renderScenario(baselineInput);
const repeated = renderScenario(baselineInput);
const alternateMode = renderScenario({ ...baselineInput, mode: 3 });
const alternateSeed = renderScenario({ ...baselineInput, seed: 42042 });
const wrappedMode = renderScenario({ ...baselineInput, mode: MODE_COUNT + 2 });
const explicitWrappedMode = renderScenario({ ...baselineInput, mode: 2 });
const lowClamp = renderScenario({ ...baselineInput, intensity: -100 });
const explicitLowClamp = renderScenario({ ...baselineInput, intensity: 0.15 });
const penultimateSeed = renderScenario({ ...baselineInput, seed: 4_294_967_294 });
const ultimateSeed = renderScenario({ ...baselineInput, seed: 4_294_967_295 });
const repeatedUltimateSeed = renderScenario({ ...baselineInput, seed: 4_294_967_295 });

if (baseline.coverage < 0.18 || baseline.checksum === 0 || baseline.energyRange < 120) {
  throw new Error(
    `Frame quality failed: coverage=${baseline.coverage.toFixed(3)} ` +
      `range=${baseline.energyRange} checksum=${baseline.checksum}`
  );
}

if (baseline.saturation > 0.98) {
  throw new Error(`Frame is overexposed: saturation=${baseline.saturation.toFixed(3)}`);
}

if (baseline.checksum !== repeated.checksum) {
  throw new Error("Identical renderer inputs did not produce a deterministic frame.");
}

const hueShift = renderScenario({ ...baselineInput, hue: 0.33 });
const modeDifference = differenceRatio(baseline.frame, alternateMode.frame);
const seedDifference = differenceRatio(baseline.frame, alternateSeed.frame);
const hueDifference = differenceRatio(baseline.frame, hueShift.frame);
const adjacentHighSeedDifference = differenceRatio(penultimateSeed.frame, ultimateSeed.frame);

if (modeDifference < 0.25 || seedDifference < 0.25 || adjacentHighSeedDifference < 0.25) {
  throw new Error(
    `Renderer controls are not materially distinct: mode=${modeDifference.toFixed(3)} ` +
      `seed=${seedDifference.toFixed(3)} ` +
      `adjacent-high-seed=${adjacentHighSeedDifference.toFixed(3)}`
  );
}

if (hueDifference < 0.08) {
  throw new Error(`Hue rotation did not change the frame (delta=${hueDifference.toFixed(3)}).`);
}

// Each palette/field pairing is a separate code path; a mode that silently
// aliased another would still pass a two-mode comparison.
const modeFrames = [];

for (let mode = 0; mode < MODE_COUNT; mode += 1) {
  const rendered = renderScenario({ ...baselineInput, mode });

  if (rendered.coverage < 0.1) {
    throw new Error(`Mode ${mode} rendered an unlit frame (coverage ${rendered.coverage}).`);
  }

  modeFrames.push(rendered);
}

for (let left = 0; left < MODE_COUNT; left += 1) {
  for (let right = left + 1; right < MODE_COUNT; right += 1) {
    const delta = differenceRatio(modeFrames[left].frame, modeFrames[right].frame);

    if (delta < 0.2) {
      throw new Error(`Modes ${left} and ${right} differ on only ${(delta * 100).toFixed(1)}% of pixels.`);
    }
  }
}

if (ultimateSeed.checksum !== repeatedUltimateSeed.checksum) {
  throw new Error("The maximum u32 seed is not deterministic.");
}

if (wrappedMode.checksum !== explicitWrappedMode.checksum) {
  throw new Error("Mode normalisation changed across equivalent inputs.");
}

if (lowClamp.checksum !== explicitLowClamp.checksum) {
  throw new Error("Intensity lower-bound clamping is inconsistent.");
}

// Flux is live telemetry the control surface renders as a meter, so the ABI
// check has to prove it is a real readback of the last frame rather than a
// constant: it must stay inside the exposure clamp and follow intensity.
engine.set_mode(0);
engine.reseed(1770);

engine.set_intensity(0.15);
engine.render(900);
const dimFlux = engine.flux();

engine.set_intensity(1.35);
engine.render(900);
const brightFlux = engine.flux();

for (const [label, value] of [
  ["dim", dimFlux],
  ["bright", brightFlux]
]) {
  if (!Number.isFinite(value) || value < 0 || value > 1.6) {
    throw new Error(`Flux telemetry (${label}) left the exposure range: ${value}`);
  }
}

if (!(brightFlux > dimFlux)) {
  throw new Error(
    `Flux telemetry does not track intensity (dim=${dimFlux}, bright=${brightFlux}).`
  );
}


// Banded rendering is what the parallel pool relies on: several engine
// instances each render a horizontal slice and the control surface stitches
// them together. That is only sound if the stitched frame is *bit-identical* to
// a whole-frame render and the band sums recover the same flux, so prove both at
// every tier, with band counts that do and do not divide the height evenly.
const bandedTiers = [];
for (let scale = MIN_SCALE; scale <= MAX_SCALE; scale += 1) {
  engine.set_resolution(scale);
  engine.set_mode(7);
  engine.set_intensity(1.1);
  engine.reseed(424242);
  engine.set_pointer(0.3, -0.2, 1);
  const tierWidth = engine.width();
  const tierHeight = engine.height();
  const tierLength = tierWidth * tierHeight * 4;

  engine.render(3100);
  const whole = new Uint8Array(engine.memory.buffer, engine.framebuffer_ptr(), tierLength).slice();
  const wholeFlux = engine.flux();

  for (const bandCount of [1, 3, 7, 8]) {
    const stitched = new Uint8Array(tierLength);
    let sum = 0;

    for (let band = 0; band < bandCount; band += 1) {
      const y0 = Math.floor((band * tierHeight) / bandCount);
      const y1 = Math.floor(((band + 1) * tierHeight) / bandCount);
      // Poison the band first so stale bytes from the whole-frame render
      // cannot make an unwritten row look correct.
      new Uint8Array(engine.memory.buffer, engine.framebuffer_ptr(), tierLength).fill(0xab);
      sum += engine.render_band(3100, y0, y1);
      const rows = new Uint8Array(
        engine.memory.buffer,
        engine.framebuffer_ptr() + y0 * tierWidth * 4,
        (y1 - y0) * tierWidth * 4
      );
      stitched.set(rows, y0 * tierWidth * 4);
    }

    for (let index = 0; index < tierLength; index += 1) {
      if (stitched[index] !== whole[index]) {
        throw new Error(
          `Scale ${scale}, ${bandCount} bands: byte ${index} differs from the whole-frame render.`
        );
      }
    }

    const bandedFlux = sum / (tierWidth * tierHeight);
    if (Math.abs(bandedFlux - wholeFlux) > 1e-3) {
      throw new Error(
        `Scale ${scale}, ${bandCount} bands: flux ${bandedFlux} drifted from ${wholeFlux}.`
      );
    }
  }

  bandedTiers.push(`${tierWidth}x${tierHeight}`);
}

// Out-of-range bounds clamp to the active frame; an empty band renders nothing.
engine.set_resolution(MIN_SCALE);
if (engine.render_band(1000, 50, 50) !== 0 || engine.render_band(1000, 90, 10) !== 0) {
  throw new Error("An empty band must render nothing and report zero exposure.");
}
if (engine.render_band(1000, engine.height() + 5, engine.height() + 50) !== 0) {
  throw new Error("A band beyond the frame must clamp to empty.");
}
const clampedSum = engine.render_band(1000, 0, 100_000);
engine.render(1000);
if (Math.abs(clampedSum / (engine.width() * engine.height()) - engine.flux()) > 1e-3) {
  throw new Error("An over-long band must clamp to the frame height.");
}

// Strips are how the control surface renders everything. For every mode, a frame
// cut into uneven strips must match the whole-frame render exactly.
const PIXELS = width * height * 4;
for (let mode = 0; mode < MODE_COUNT; mode += 1) {
  engine.set_resolution(MIN_SCALE);
  engine.set_mode(mode);
  engine.set_intensity(0.9);
  engine.render(5000);
  const whole = Buffer.from(engine.memory.buffer, engine.framebuffer_ptr(), PIXELS).toString("latin1");
  let stitched = "";

  for (const [y0, y1] of [[0, 1], [1, 90], [90, 91], [91, height]]) {
    engine.render_strip(5000, y0, y1);
    stitched += Buffer.from(
      engine.memory.buffer,
      engine.framebuffer_ptr(),
      (y1 - y0) * width * 4
    ).toString("latin1");
  }

  if (stitched !== whole) {
    throw new Error(`Mode ${mode}: strips do not reassemble the whole frame.`);
  }
}

// A 4K frame does not fit in the framebuffer, so its strips must be capped.
engine.set_frame(3840, 2160);
const stripRows = engine.max_strip_rows();
if (engine.width() !== 3840 || engine.height() !== 2160 || stripRows < 1 || stripRows >= 2160) {
  throw new Error(`4K frame reported ${engine.width()}x${engine.height()}, ${stripRows} rows per strip.`);
}
if (engine.framebuffer_ptr() + stripRows * 3840 * 4 > engine.memory.buffer.byteLength) {
  throw new Error("A full 4K strip would leave WASM memory.");
}

// Share links promise the same picture forever. These are hashes of frames from
// v0.5.0; if one changes, every link to that mode changed with it.
const CLASSIC_HASHES = [
  "4f227f8563cffeeb",
  "f255131a4c7955c4",
  "f10b5c6a8281dd31",
  "d52b818296c67747",
  "70ed96af141a28de",
  "5c3e491d4b46d233",
  "135f2306648d15fc",
  "629fa6767020a7f3",
  "5e0b93482b9f7d1e",
  "e76173dc93867db6",
  "5ba89b01a61c8f45",
  "bf7a388c7bd54873"
];
CLASSIC_HASHES.forEach((expected, mode) => {
  const { frame } = (engine.set_resolution(MIN_SCALE), renderScenario({ ...baselineInput, mode, hue: 0.2 }));
  const actual = createHash("sha256").update(frame).digest("hex").slice(0, 16);

  if (actual !== expected) {
    throw new Error(`Mode ${mode} no longer matches v0.5.0 (${actual}, expected ${expected}).`);
  }
});

console.log(`Strips reassemble exactly in all ${MODE_COUNT} modes; classic modes match v0.5.0.`);
console.log(
  `Banded rendering is bit-identical to whole-frame rendering at ${bandedTiers.join(", ")} ` +
    `for 1, 3, 7 and 8 bands.`
);
console.log(
  `Verified WASM ABI across scales ${MIN_SCALE}-${MAX_SCALE} ` +
    `(up to ${engine.max_width()}x${engine.max_height()}), ` +
    `${MODE_COUNT} distinct modes, and the ${width}x${height} renderer: ` +
    `${Math.round(baseline.coverage * 100)}% lit, ` +
    `${Math.round(modeDifference * 100)}% mode delta, ` +
    `${Math.round(seedDifference * 100)}% seed delta, ` +
    `${Math.round(hueDifference * 100)}% hue delta, ` +
    `${Math.round(adjacentHighSeedDifference * 100)}% adjacent-u32 delta, ` +
    `checksum ${baseline.checksum}, ` +
    `flux ${dimFlux.toFixed(3)}->${brightFlux.toFixed(3)}.`
);
