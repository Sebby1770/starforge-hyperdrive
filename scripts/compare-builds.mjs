// Proves that the SIMD build and the fallback draw the same pictures.
//
// Which one a browser runs must never show: a link has to reopen the exact
// frame on any machine. So every mode is drawn by both, at frame shapes that
// leave a row part-way through a group of four pixels, and compared byte for
// byte along with the exposure sum.
import { readFile } from "node:fs/promises";

const load = async (name, lanes) => {
  const file = new URL(`../web/src/wasm/${name}`, import.meta.url);
  const engine = (await WebAssembly.instantiate(await readFile(file), {})).instance.exports;

  if (engine.lane_width() !== lanes) {
    throw new Error(`${name} shades ${engine.lane_width()} pixels at a time, expected ${lanes}.`);
  }

  return engine;
};

const baseline = await load("starforge_hyperdrive.wasm", 1);
const simd = await load("starforge_hyperdrive_simd.wasm", 4);

const FRAMES = [
  { width: 320, height: 196, seed: 1770, intensity: 0.94, hue: 0, pointer: [0, 0, 0], ms: 2400 },
  { width: 317, height: 201, seed: 4294967295, intensity: 1.35, hue: 0.9, pointer: [-1.2, 0.7, 1], ms: 987654 },
  { width: 203, height: 361, seed: 31, intensity: 0.6, hue: 0.33, pointer: [0.2, 0.4, 0], ms: 61234.5 },
  { width: 1282, height: 45, seed: 0, intensity: 0.15, hue: 0.05, pointer: [2, -2, 1], ms: 3.6e7 },
  { width: 5, height: 7, seed: 99, intensity: 0.94, hue: 0, pointer: [0, 0, 0], ms: 0 }
];

function draw(engine, mode, { width, height, seed, intensity, hue, pointer, ms }) {
  engine.set_frame(width, height);
  engine.set_mode(mode);
  engine.reseed(seed);
  engine.set_intensity(intensity);
  engine.set_hue(hue);
  engine.set_pointer(...pointer);
  const exposure = engine.render_strip(ms, 0, height);
  const frame = Buffer.from(engine.memory.buffer, engine.framebuffer_ptr(), width * height * 4);
  return { exposure, frame };
}

let pixels = 0;

for (let mode = 0; mode < baseline.mode_count(); mode += 1) {
  for (const settings of FRAMES) {
    const expected = draw(baseline, mode, settings);
    const actual = draw(simd, mode, settings);
    const where = `Mode ${mode} at ${settings.width}x${settings.height}`;

    if (!expected.frame.equals(actual.frame)) {
      throw new Error(`${where}: the SIMD and fallback builds draw different pictures.`);
    }
    if (!Object.is(expected.exposure, actual.exposure)) {
      throw new Error(`${where}: exposure ${actual.exposure}, expected ${expected.exposure}.`);
    }

    pixels += settings.width * settings.height;
  }
}

console.log(
  `The SIMD and fallback builds agree on all ${pixels.toLocaleString("en")} pixels ` +
    `of ${baseline.mode_count() * FRAMES.length} frames.`
);
