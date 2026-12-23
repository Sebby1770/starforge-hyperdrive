/**
 * Pure instrument-state model shared by the control surface and its tests.
 *
 * Everything here is deliberately free of DOM and WebAssembly access so the
 * share-link contract can be exercised directly by unit tests: a Starforge URL
 * is the project's only persistence format, so its parsing and clamping rules
 * are the part most worth pinning down.
 */

export const MODES = [
  "Aurora",
  "Solar",
  "Circuit",
  "Tunnel",
  "Nebula",
  "Lattice",
  "Prism",
  "Vortex",
  "Tide",
  "Pulsar",
  "Forge",
  "Eclipse",
  "Hyperdrive",
  "Singularity",
  "Galaxy",
  "Supernova",
  "Julia",
  "Titan",
  "Shard",
  "Horizon"
] as const;

/** One line on what each mode is, in mode order. */
export const MODE_NOTES: readonly string[] = [
  "Folded curtains around a bright core",
  "Corona and rings",
  "Hard-edged lanes",
  "Concentric rings, receding",
  "Soft cloud, no structure",
  "A woven grid of points",
  "Spectral bands along the radius",
  "Six turning arms",
  "A horizontal swell",
  "A breathing white core",
  "Heat and embers",
  "A dark disk with a bright rim",
  "Stars streaking past. Hold to jump",
  "A black hole, ray-traced through curved space",
  "A spiral with dust lanes and star nurseries",
  "Filaments on an expanding shell",
  "A fractal that never stops changing",
  "A ringed giant. The pointer moves the sun",
  "Drifting crystal, lit from the pointer",
  "A giant star setting over the sea"
];

/**
 * Order the interface shows the modes in: the full scenes first, then the
 * classic fields. Mode numbers themselves never move, because links use them.
 */
export const SCENE_ORDER: readonly number[] = [
  13, 12, 14, 17, 15, 19, 16, 18, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11
];

/** The mode `step` places along that order, wrapping at both ends. */
export function neighbourMode(mode: number, step: number): number {
  const count = SCENE_ORDER.length;
  return SCENE_ORDER[(((SCENE_ORDER.indexOf(mode) + step) % count) + count) % count];
}

/** Mode a visitor with no share link lands on. */
export const OPENING_MODE = 13;

export type ModeName = (typeof MODES)[number];

/**
 * Render-quality ladder.
 *
 * `scale` is the multiplier the engine applies to its 160 x 98 tile, so every
 * tier renders the same composition at more samples rather than reframing it.
 * `auto` carries no scale of its own: the runtime picks a tier from measured
 * frame time and re-evaluates as conditions change.
 */
export const QUALITY_TIERS = ["auto", "draft", "standard", "high", "ultra", "max"] as const;

export type QualityTier = (typeof QUALITY_TIERS)[number];

export const TIER_SCALES: Record<Exclude<QualityTier, "auto">, number> = {
  draft: 2,
  standard: 3,
  high: 4,
  ultra: 6,
  max: 12
};

/** Scales the adaptive controller is allowed to choose between. */
export const ADAPTIVE_SCALES = [2, 3, 4, 6, 8, 12] as const;

export const TILE_WIDTH = 160;
export const TILE_HEIGHT = 98;

export type InstrumentState = {
  mode: number;
  intensity: number;
  seed: number;
  speed: number;
  hue: number;
  /** Strength of the bloom added when the frame is presented. */
  glow: number;
  quality: QualityTier;
};

export const MIN_INTENSITY = 15;
export const MAX_INTENSITY = 135;
export const MAX_SEED = 4_294_967_295;
export const MIN_SPEED = 0;
export const MAX_SPEED = 300;
export const MIN_HUE = 0;
export const MAX_HUE = 360;

export const MIN_GLOW = 0;
export const MAX_GLOW = 100;
/** Latest moment a held link can name: ten hours, well inside f32 precision. */
export const MAX_HELD_MS = 36_000_000;

export const DEFAULT_STATE: InstrumentState = {
  mode: 0,
  intensity: 76,
  seed: 1770,
  speed: 100,
  hue: 0,
  glow: 45,
  quality: "auto"
};

/**
 * Clamps a possibly-hostile string to an integer inside [min, max].
 *
 * Returns `fallback` for anything non-finite so a malformed share link opens on
 * the documented defaults instead of poisoning the engine with NaN.
 */
export function boundedInteger(
  value: string | null,
  min: number,
  max: number,
  fallback: number
): number {
  if (value === null || value.trim() === "") {
    return fallback;
  }

  const parsed = Number(value);

  if (!Number.isFinite(parsed)) {
    return fallback;
  }

  return Math.min(max, Math.max(min, Math.round(parsed)));
}

/** Coerces an arbitrary value to a known quality tier. */
export function normaliseQuality(value: unknown): QualityTier {
  const candidate = String(value ?? "").toLowerCase();
  return (QUALITY_TIERS as readonly string[]).includes(candidate)
    ? (candidate as QualityTier)
    : DEFAULT_STATE.quality;
}

/** Coerces any candidate state into the engine's accepted ranges. */
export function normaliseState(state: InstrumentState): InstrumentState {
  return {
    mode:
      Number.isInteger(state.mode) && state.mode >= 0 && state.mode < MODES.length
        ? state.mode
        : DEFAULT_STATE.mode,
    intensity: boundedInteger(
      String(state.intensity),
      MIN_INTENSITY,
      MAX_INTENSITY,
      DEFAULT_STATE.intensity
    ),
    seed: boundedInteger(String(state.seed), 0, MAX_SEED, DEFAULT_STATE.seed),
    speed: boundedInteger(String(state.speed), MIN_SPEED, MAX_SPEED, DEFAULT_STATE.speed),
    hue: boundedInteger(String(state.hue), MIN_HUE, MAX_HUE, DEFAULT_STATE.hue),
    glow: boundedInteger(String(state.glow), MIN_GLOW, MAX_GLOW, DEFAULT_STATE.glow),
    quality: normaliseQuality(state.quality)
  };
}

/** Parses a query string (`?mode=…&intensity=…&seed=…`) into a valid state. */
export function parseInstrumentState(search: string): InstrumentState {
  const params = new URLSearchParams(search);
  const requestedMode = params.get("mode")?.toLowerCase();
  const modeIndex = MODES.findIndex((mode) => mode.toLowerCase() === requestedMode);

  return normaliseState({
    mode: modeIndex === -1 ? DEFAULT_STATE.mode : modeIndex,
    intensity: boundedInteger(
      params.get("intensity"),
      MIN_INTENSITY,
      MAX_INTENSITY,
      DEFAULT_STATE.intensity
    ),
    seed: boundedInteger(params.get("seed"), 0, MAX_SEED, DEFAULT_STATE.seed),
    speed: boundedInteger(params.get("speed"), MIN_SPEED, MAX_SPEED, DEFAULT_STATE.speed),
    hue: boundedInteger(params.get("hue"), MIN_HUE, MAX_HUE, DEFAULT_STATE.hue),
    glow: boundedInteger(params.get("glow"), MIN_GLOW, MAX_GLOW, DEFAULT_STATE.glow),
    quality: normaliseQuality(params.get("quality"))
  });
}

/**
 * Serialises state into the canonical share-link query parameters.
 *
 * Parameters left at their defaults are omitted, so links minted before `speed`
 * and `quality` existed keep round-tripping to the same short URL.
 */
export function instrumentSearchParams(state: InstrumentState): URLSearchParams {
  const normalised = normaliseState(state);
  const params = new URLSearchParams();
  params.set("mode", MODES[normalised.mode].toLowerCase());
  params.set("intensity", String(normalised.intensity));
  params.set("seed", String(normalised.seed));

  if (normalised.speed !== DEFAULT_STATE.speed) {
    params.set("speed", String(normalised.speed));
  }

  if (normalised.quality !== DEFAULT_STATE.quality) {
    params.set("quality", normalised.quality);
  }

  if (normalised.hue !== DEFAULT_STATE.hue) {
    params.set("hue", String(normalised.hue));
  }

  if (normalised.glow !== DEFAULT_STATE.glow) {
    params.set("glow", String(normalised.glow));
  }

  return params;
}

/** The moment a paused link was held at, or null for a link that should play. */
export function parseHeldTime(search: string): number | null {
  const value = new URLSearchParams(search).get("t");
  const held = boundedInteger(value, 0, MAX_HELD_MS, -1);
  return held < 0 ? null : held;
}

/** Where the pointer rested, in the engine's field units. */
export type HeldPointer = { x: number; y: number };

/** Far enough for the widest frame, near enough that a link cannot hide a scene. */
const MAX_HELD_POINTER = 2;

/** Rounded the way a link stores it, so a held frame and its link agree. */
export function heldPointer(x: number, y: number): HeldPointer {
  const settle = (value: number) => {
    const bounded = Math.min(MAX_HELD_POINTER, Math.max(-MAX_HELD_POINTER, value));
    return Number.isFinite(bounded) ? Math.round(bounded * 1000) / 1000 || 0 : 0;
  };
  return { x: settle(x), y: settle(y) };
}

/** The pointer position a held link carries, or the centre. */
export function parseHeldPointer(search: string): HeldPointer {
  const params = new URLSearchParams(search);
  return heldPointer(Number(params.get("x") ?? 0), Number(params.get("y") ?? 0));
}

/** Link parameters for one exact frame: the composition, its moment, its pointer. */
export function heldSearchParams(
  state: InstrumentState,
  heldMs: number,
  pointer: HeldPointer
): URLSearchParams {
  const params = instrumentSearchParams(state);
  const { x, y } = heldPointer(pointer.x, pointer.y);
  params.set("t", String(Math.round(heldMs)));

  if (x !== 0 || y !== 0) {
    params.set("x", String(x));
    params.set("y", String(y));
  }

  return params;
}

/** Still-image sizes on offer. Anything up to 8192 on a side is renderable. */
export const EXPORT_FORMATS = [
  { id: "native", name: "Classic", width: 1280, height: 784 },
  { id: "hd", name: "Desktop HD", width: 1920, height: 1080 },
  { id: "4k", name: "Desktop 4K", width: 3840, height: 2160 },
  { id: "phone", name: "Phone", width: 1440, height: 3120 },
  { id: "square", name: "Square", width: 2048, height: 2048 }
] as const;

export type ExportFormat = (typeof EXPORT_FORMATS)[number];

export function exportFormat(id: string): ExportFormat {
  return EXPORT_FORMATS.find((format) => format.id === id) ?? EXPORT_FORMATS[0];
}

/** Markup that puts a linked composition on any page. See `field-element.ts`. */
export function embedMarkup(script: string, link: URLSearchParams): string {
  const attributes = [...link].map(([name, value]) => ` ${name}="${value}"`).join("");
  return `<script type="module" src="${script}"></script>
<starforge-field${attributes} style="height: 60vh"></starforge-field>`;
}

/**
 * Curated starting points.
 *
 * Each preset fixes the parameters that define a composition and deliberately
 * leaves `quality` alone, so loading one never overrides the viewer's own
 * performance choice.
 */
export const PRESETS: ReadonlyArray<{
  id: string;
  name: string;
  state: Pick<InstrumentState, "mode" | "intensity" | "seed" | "speed" | "hue">;
}> = [
  { id: "deep-field", name: "Deep Field", state: { mode: 0, intensity: 62, seed: 20482, speed: 45, hue: 0 } },
  { id: "coronal", name: "Coronal", state: { mode: 1, intensity: 118, seed: 907331, speed: 130, hue: 12 } },
  { id: "mainboard", name: "Mainboard", state: { mode: 2, intensity: 88, seed: 5150, speed: 70, hue: 0 } },
  { id: "descent", name: "Descent", state: { mode: 3, intensity: 104, seed: 771020, speed: 165, hue: 0 } },
  { id: "ion-drift", name: "Ion Drift", state: { mode: 4, intensity: 71, seed: 3312887, speed: 35, hue: 40 } },
  { id: "weave", name: "Weave", state: { mode: 5, intensity: 96, seed: 44117, speed: 85, hue: 0 } },
  { id: "refraction", name: "Refraction", state: { mode: 6, intensity: 127, seed: 1618033, speed: 110, hue: 0 } },
  { id: "maelstrom", name: "Maelstrom", state: { mode: 7, intensity: 133, seed: 8675309, speed: 200, hue: 18 } },
  { id: "flood", name: "Flood", state: { mode: 8, intensity: 92, seed: 424242, speed: 80, hue: 0 } },
  { id: "beacon", name: "Beacon", state: { mode: 9, intensity: 110, seed: 1201, speed: 150, hue: 200 } },
  { id: "crucible", name: "Crucible", state: { mode: 10, intensity: 124, seed: 9009, speed: 90, hue: 0 } },
  { id: "occultation", name: "Occultation", state: { mode: 11, intensity: 108, seed: 314159, speed: 40, hue: 30 } },
  { id: "jump", name: "Jump", state: { mode: 12, intensity: 104, seed: 1977, speed: 140, hue: 0 } },
  { id: "gargantua", name: "Gargantua", state: { mode: 13, intensity: 92, seed: 99, speed: 100, hue: 0 } },
  { id: "andromeda", name: "Andromeda", state: { mode: 14, intensity: 112, seed: 31, speed: 100, hue: 0 } },
  { id: "crab", name: "Crab", state: { mode: 15, intensity: 88, seed: 1054, speed: 90, hue: 0 } },
  { id: "seahorse", name: "Seahorse", state: { mode: 16, intensity: 100, seed: 99, speed: 60, hue: 0 } },
  { id: "saturnine", name: "Saturnine", state: { mode: 17, intensity: 98, seed: 1610, speed: 100, hue: 0 } },
  { id: "rose-window", name: "Rose Window", state: { mode: 18, intensity: 110, seed: 1770, speed: 80, hue: 0 } },
  { id: "red-dusk", name: "Red Dusk", state: { mode: 19, intensity: 90, seed: 99, speed: 100, hue: 0 } }
];

/** Pixel dimensions the engine renders at for a given scale. */
export function resolutionForScale(scale: number) {
  return { width: TILE_WIDTH * scale, height: TILE_HEIGHT * scale };
}

/** Frame cost seen at each scale, in milliseconds, for the current scene. */
export type ScaleCosts = Partial<Record<number, number>>;

/**
 * A tier's worth of pixels in the shape of a box, but never finer than the
 * screen can show.
 */
export function resolutionForBox(width: number, height: number, scale: number, density: number) {
  const tier = resolutionForScale(scale);
  const ratio = Math.min(Math.sqrt((tier.width * tier.height) / (width * height)), density);
  return {
    width: Math.max(1, Math.round(width * ratio)),
    height: Math.max(1, Math.round(height * ratio))
  };
}

/**
 * Picks the next adaptive scale from the most recent engine frame cost.
 *
 * Every frame pays a fixed cost for handing work to the workers as well as one
 * per pixel, so scaling by pixels alone overstates the next tier. Once a second
 * tier has been measured the two are told apart, and a tier already tried is
 * judged on how it compared then. Deciding on the projection, rather than on the
 * current tier's own budget, keeps the controller from oscillating between two
 * tiers that straddle the target.
 */
export function nextAdaptiveScale(
  currentScale: number,
  frameMs: number,
  budgetMs: number,
  costs: ScaleCosts = {}
): number {
  const index = ADAPTIVE_SCALES.indexOf(currentScale as (typeof ADAPTIVE_SCALES)[number]);

  if (index === -1) {
    return ADAPTIVE_SCALES[0];
  }

  const pixelsFor = (scale: number) => scale * scale;

  if (frameMs > budgetMs && index > 0) {
    return ADAPTIVE_SCALES[index - 1];
  }

  if (index < ADAPTIVE_SCALES.length - 1) {
    const next = ADAPTIVE_SCALES[index + 1];
    const below = index > 0 ? costs[ADAPTIVE_SCALES[index - 1]] : undefined;
    const here = costs[currentScale];
    const above = costs[next];
    const byPixels = pixelsFor(next) / pixelsFor(currentScale);
    // Until there is a second measurement, take a quarter of the cost as fixed.
    let growth = 1 + (byPixels - 1) * 0.75;

    if (above !== undefined && here !== undefined) {
      growth = above / here;
    } else if (below !== undefined) {
      const pixels = pixelsFor(currentScale) - pixelsFor(ADAPTIVE_SCALES[index - 1]);
      const perPixel = (frameMs - below) / pixels;
      growth = 1 + (perPixel * (pixelsFor(next) - pixelsFor(currentScale))) / frameMs;
    }

    // Only climb when the higher tier is projected to fit. If it disappoints, its
    // cost is remembered and it is not tried again until frames get cheaper.
    const projected = frameMs * Math.min(byPixels, Math.max(1, growth));

    if (projected < budgetMs * 0.92) {
      return next;
    }
  }

  return currentScale;
}
