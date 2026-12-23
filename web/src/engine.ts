/**
 * The WebAssembly boundary, shared by the main thread and the pool workers.
 *
 * An engine instance keeps its settings in globals, so anything that renders
 * must state all of them first. `configureEngine` is the one place that happens;
 * no caller relies on what an earlier frame left behind.
 */

export type EngineParams = {
  width: number;
  height: number;
  mode: number;
  /** Engine-space intensity (the UI percentage divided by 100). */
  intensity: number;
  /** Engine-space hue in turns (the UI degrees divided by 360). */
  hue: number;
  seed: number;
  pointerX: number;
  pointerY: number;
  pointerDown: boolean;
  elapsedMs: number;
};

export type RenderedFrame = {
  pixels: Uint8ClampedArray;
  width: number;
  height: number;
  /** Mean per-pixel exposure, matching the engine's own `flux()`. */
  flux: number;
};

export type Engine = {
  memory: WebAssembly.Memory;
  mode_count: () => number;
  /** Pixels shaded at once: 4 with SIMD, 1 without. */
  lane_width: () => number;
  framebuffer_ptr: () => number;
  max_strip_rows: () => number;
  set_frame: (width: number, height: number) => void;
  set_pointer: (x: number, y: number, down: number) => void;
  set_mode: (mode: number) => void;
  set_intensity: (value: number) => void;
  set_hue: (value: number) => void;
  reseed: (value: number) => void;
  render_strip: (elapsedMs: number, y0: number, y1: number) => number;
};

const REQUIRED_FUNCTIONS: Array<keyof Omit<Engine, "memory">> = [
  "mode_count",
  "lane_width",
  "framebuffer_ptr",
  "max_strip_rows",
  "set_frame",
  "set_pointer",
  "set_mode",
  "set_intensity",
  "set_hue",
  "reseed",
  "render_strip"
];

/** Size of the engine's framebuffer: one 1280 x 784 RGBA frame. */
export const STRIP_CAPACITY_BYTES = 1280 * 784 * 4;

/** Check an instance's exports before trusting them. */
export function engineFrom(exports: WebAssembly.Exports): Engine {
  const candidate = exports as Record<string, unknown>;

  if (!(candidate.memory instanceof WebAssembly.Memory)) {
    throw new Error("The engine did not export WebAssembly memory.");
  }

  for (const name of REQUIRED_FUNCTIONS) {
    if (typeof candidate[name] !== "function") {
      throw new Error(`The engine is missing its ${name} export.`);
    }
  }

  return candidate as unknown as Engine;
}

export function configureEngine(engine: Engine, params: EngineParams) {
  engine.set_frame(params.width, params.height);
  engine.set_mode(params.mode);
  engine.set_intensity(params.intensity);
  engine.set_hue(params.hue);
  engine.reseed(params.seed);
  engine.set_pointer(params.pointerX, params.pointerY, params.pointerDown ? 1 : 0);
}

/**
 * Render rows `[y0, y1)` and return a view of them with their summed exposure.
 *
 * The view aliases engine memory and is only valid until the next render.
 */
export function renderStrip(engine: Engine, params: EngineParams, y0: number, y1: number) {
  configureEngine(engine, params);

  if (y1 - y0 > engine.max_strip_rows()) {
    throw new Error(`A strip of ${y1 - y0} rows does not fit in the engine.`);
  }

  const sum = engine.render_strip(params.elapsedMs, y0, y1);
  const bytes = new Uint8Array(
    engine.memory.buffer,
    engine.framebuffer_ptr(),
    (y1 - y0) * params.width * 4
  );

  return { sum, bytes };
}

/** Render a whole frame on the calling thread, strip by strip if it is large. */
export function renderWhole(
  engine: Engine,
  params: EngineParams,
  target?: Uint8ClampedArray
): RenderedFrame {
  const { width, height } = params;
  const length = width * height * 4;
  const pixels = target?.length === length ? target : new Uint8ClampedArray(length);
  const rows = Math.floor(STRIP_CAPACITY_BYTES / (width * 4));
  let sum = 0;

  for (let y0 = 0; y0 < height; y0 += rows) {
    const strip = renderStrip(engine, params, y0, Math.min(height, y0 + rows));
    pixels.set(strip.bytes, y0 * width * 4);
    sum += strip.sum;
  }

  return { pixels, width, height, flux: sum / (width * height) };
}
