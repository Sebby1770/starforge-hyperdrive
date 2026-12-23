import { describe, expect, it } from "vitest";
import {
  ADAPTIVE_SCALES,
  DEFAULT_STATE,
  EXPORT_FORMATS,
  MAX_HELD_MS,
  MAX_INTENSITY,
  MAX_SEED,
  MAX_SPEED,
  MIN_INTENSITY,
  MODES,
  MODE_NOTES,
  OPENING_MODE,
  SCENE_ORDER,
  PRESETS,
  QUALITY_TIERS,
  TIER_SCALES,
  TILE_HEIGHT,
  TILE_WIDTH,
  boundedInteger,
  exportFormat,
  instrumentSearchParams,
  neighbourMode,
  heldPointer,
  heldSearchParams,
  parseHeldPointer,
  parseHeldTime,
  nextAdaptiveScale,
  normaliseQuality,
  normaliseState,
  parseInstrumentState,
  resolutionForScale,
  embedMarkup,
  resolutionForBox
} from "../instrument-state";

describe("boundedInteger", () => {
  it("falls back for empty, blank, and non-numeric input", () => {
    expect(boundedInteger(null, 0, 10, 4)).toBe(4);
    expect(boundedInteger("", 0, 10, 4)).toBe(4);
    expect(boundedInteger("   ", 0, 10, 4)).toBe(4);
    expect(boundedInteger("banana", 0, 10, 4)).toBe(4);
    expect(boundedInteger("Infinity", 0, 10, 4)).toBe(4);
    expect(boundedInteger("NaN", 0, 10, 4)).toBe(4);
  });

  it("rounds and clamps into range", () => {
    expect(boundedInteger("7.6", 0, 10, 4)).toBe(8);
    expect(boundedInteger("-40", 0, 10, 4)).toBe(0);
    expect(boundedInteger("400", 0, 10, 4)).toBe(10);
  });
});

describe("parseInstrumentState", () => {
  it("reads a complete query string", () => {
    const state = parseInstrumentState("?mode=circuit&intensity=94&seed=1770&speed=150&quality=high&hue=40&glow=80");
    expect(state).toEqual({ mode: 2, intensity: 94, seed: 1770, speed: 150, hue: 40, glow: 80, quality: "high" });
  });

  it("resolves every documented mode name case-insensitively", () => {
    MODES.forEach((mode, index) => {
      expect(parseInstrumentState(`?mode=${mode.toUpperCase()}`).mode).toBe(index);
    });
  });

  it("falls back to defaults for unknown or hostile values", () => {
    const state = parseInstrumentState("?mode=chartreuse&intensity=NaN&seed=&speed=x&quality=ultra9");
    expect(state).toEqual(DEFAULT_STATE);
  });

  it("clamps out-of-range values rather than rejecting the link", () => {
    const state = parseInstrumentState("?intensity=9999&seed=-5&speed=99999");
    expect(state.intensity).toBe(MAX_INTENSITY);
    expect(state.seed).toBe(0);
    expect(state.speed).toBe(MAX_SPEED);
  });

  it("still reads links minted before speed and quality existed", () => {
    const state = parseInstrumentState("?mode=solar&intensity=80&seed=42");
    expect(state.mode).toBe(1);
    expect(state.speed).toBe(DEFAULT_STATE.speed);
    expect(state.hue).toBe(DEFAULT_STATE.hue);
    expect(state.quality).toBe(DEFAULT_STATE.quality);
  });
});

describe("normaliseState", () => {
  it("repairs an out-of-range mode", () => {
    expect(normaliseState({ ...DEFAULT_STATE, mode: 99 }).mode).toBe(DEFAULT_STATE.mode);
    expect(normaliseState({ ...DEFAULT_STATE, mode: -1 }).mode).toBe(DEFAULT_STATE.mode);
    expect(normaliseState({ ...DEFAULT_STATE, mode: 1.5 }).mode).toBe(DEFAULT_STATE.mode);
  });

  it("accepts every mode the interface offers", () => {
    MODES.forEach((_, index) => {
      expect(normaliseState({ ...DEFAULT_STATE, mode: index }).mode).toBe(index);
    });
  });

  it("clamps intensity, seed, and speed", () => {
    const state = normaliseState({
      mode: 0,
      intensity: -100,
      seed: MAX_SEED + 5000,
      speed: -20,
      hue: -40,
      glow: 900,
      quality: "auto"
    });
    expect(state.hue).toBe(0);
    expect(state.glow).toBe(100);
    expect(state.intensity).toBe(MIN_INTENSITY);
    expect(state.seed).toBe(MAX_SEED);
    expect(state.speed).toBe(0);
  });
});

describe("normaliseQuality", () => {
  it("accepts every declared tier and rejects anything else", () => {
    QUALITY_TIERS.forEach((tier) => expect(normaliseQuality(tier)).toBe(tier));
    expect(normaliseQuality("HIGH")).toBe("high");
    expect(normaliseQuality("cinematic")).toBe(DEFAULT_STATE.quality);
    expect(normaliseQuality(undefined)).toBe(DEFAULT_STATE.quality);
    expect(normaliseQuality(null)).toBe(DEFAULT_STATE.quality);
  });
});

describe("instrumentSearchParams", () => {
  it("round-trips through the parser", () => {
    const state = { mode: 6, intensity: 111, seed: 9090, speed: 175, hue: 90, glow: 12, quality: "ultra" as const };
    expect(parseInstrumentState(`?${instrumentSearchParams(state).toString()}`)).toEqual(state);
  });

  it("round-trips every preset", () => {
    PRESETS.forEach((preset) => {
      const state = normaliseState({ ...DEFAULT_STATE, ...preset.state });
      expect(parseInstrumentState(`?${instrumentSearchParams(state).toString()}`)).toEqual(state);
    });
  });

  it("omits defaulted speed and quality so short links stay short", () => {
    const params = instrumentSearchParams(DEFAULT_STATE);
    expect(params.has("speed")).toBe(false);
    expect(params.has("quality")).toBe(false);
    expect(params.has("hue")).toBe(false);
    expect(params.has("glow")).toBe(false);
    expect(params.get("mode")).toBe("aurora");
  });
});

describe("presets", () => {
  it("gives every mode a note, a preset and one place in the strip", () => {
    const every = MODES.map((_, mode) => mode);
    expect(MODES).toHaveLength(20);
    expect(MODE_NOTES).toHaveLength(MODES.length);
    expect(PRESETS.map((preset) => preset.state.mode).sort((a, b) => a - b)).toEqual(every);
    expect([...SCENE_ORDER].sort((a, b) => a - b)).toEqual(every);
    expect(MODES[OPENING_MODE]).toBe("Singularity");
  });

  it("never renumbers or renames the modes that shipped before 1.0", () => {
    expect(MODES.slice(0, 12)).toEqual([
      "Aurora", "Solar", "Circuit", "Tunnel", "Nebula", "Lattice",
      "Prism", "Vortex", "Tide", "Pulsar", "Forge", "Eclipse"
    ]);
  });

  it("steps through the strip and wraps at both ends", () => {
    const first = SCENE_ORDER[0];
    const last = SCENE_ORDER[SCENE_ORDER.length - 1];
    expect(neighbourMode(last, 1)).toBe(first);
    expect(neighbourMode(first, -1)).toBe(last);
    expect(neighbourMode(neighbourMode(7, 1), -1)).toBe(7);
  });

  it("declares a unique, in-range composition for each entry", () => {
    const ids = new Set(PRESETS.map((preset) => preset.id));
    expect(ids.size).toBe(PRESETS.length);

    PRESETS.forEach((preset) => {
      expect(normaliseState({ ...DEFAULT_STATE, ...preset.state })).toEqual({
        ...preset.state,
        glow: DEFAULT_STATE.glow,
        quality: DEFAULT_STATE.quality
      });
    });
  });

  it("leaves the viewer's quality choice alone", () => {
    PRESETS.forEach((preset) => {
      expect(preset.state).not.toHaveProperty("quality");
    });
  });
});

describe("resolution ladder", () => {
  it("keeps one aspect ratio across every tier", () => {
    const base = TILE_WIDTH / TILE_HEIGHT;
    ADAPTIVE_SCALES.forEach((scale) => {
      const { width, height } = resolutionForScale(scale);
      expect(width / height).toBeCloseTo(base, 10);
    });
  });

  it("maps every named tier onto an adaptive scale", () => {
    Object.values(TIER_SCALES).forEach((scale) => {
      expect(ADAPTIVE_SCALES).toContain(scale);
    });
  });
});

describe("nextAdaptiveScale", () => {
  const budget = 11;

  it("drops a tier when the engine overruns its budget", () => {
    expect(nextAdaptiveScale(4, 30, budget)).toBe(3);
    expect(nextAdaptiveScale(3, 21, budget)).toBe(2);
  });

  it("never drops below the floor", () => {
    expect(nextAdaptiveScale(2, 500, budget)).toBe(2);
  });

  it("never climbs above the ceiling", () => {
    expect(nextAdaptiveScale(12, 0.5, budget)).toBe(12);
  });

  it("climbs only when the higher tier is projected to fit", () => {
    // Scale 2 -> 3 multiplies pixel count by 2.25, so 4ms projects to 9ms and
    // fits, while 6ms projects to 13.5ms and would immediately be demoted.
    expect(nextAdaptiveScale(2, 4, budget)).toBe(3);
    expect(nextAdaptiveScale(2, 6, budget)).toBe(2);
  });

  it("settles instead of oscillating between neighbouring tiers", () => {
    // A cost that sits inside the budget at its own tier but would overrun the
    // next one up must be a fixed point of the controller.
    let scale = 3;
    for (let i = 0; i < 20; i += 1) {
      scale = nextAdaptiveScale(scale, 9, budget);
    }
    expect(scale).toBe(3);
  });

  it("climbs to Ultra under the pool budget when the pool has made it affordable", () => {
    // Measured in the browser with an 8-worker pool: 640x392 renders in ~6.3ms
    // and 960x588 in ~13ms. The pool budget is 85% of the 45fps frame interval.
    const poolBudget = (1000 / 45) * 0.85;

    expect(nextAdaptiveScale(4, 6.3, poolBudget)).toBe(6);
    // Ultra at 13ms then holds rather than being demoted.
    expect(nextAdaptiveScale(6, 13, poolBudget)).toBe(6);
    // The stricter main-thread budget would have kept the same machine at High.
    expect(nextAdaptiveScale(4, 6.3, budget)).toBe(4);
  });

  it("tells the fixed cost of a frame from the cost of its pixels", () => {
    // 5 ms at 320x196 and 7 ms at 480x294 put the next tier near 9.8 ms. With
    // one measurement the guess is 11 and it stays put.
    expect(nextAdaptiveScale(3, 7, budget)).toBe(3);
    expect(nextAdaptiveScale(3, 7, budget, { 2: 5 })).toBe(4);
  });

  it("does not retry a tier it had to leave until frames get cheaper", () => {
    const costs = { 3: 8, 4: 18 };
    expect(nextAdaptiveScale(3, 8, 13.3, costs)).toBe(3);
    expect(nextAdaptiveScale(3, 5, 13.3, costs)).toBe(4);
  });

  it("recovers from an unknown scale", () => {
    expect(nextAdaptiveScale(99, 8, budget)).toBe(ADAPTIVE_SCALES[0]);
  });
});

describe("held links", () => {
  it("reads the moment, and tells a playing link from one held at zero", () => {
    expect(parseHeldTime("?mode=solar")).toBeNull();
    expect(parseHeldTime("?t=0")).toBe(0);
    expect(parseHeldTime("?t=61234")).toBe(61234);
  });

  it("carries the pointer, so the frame is reproduced exactly", () => {
    const held = heldPointer(0.123456, -0.98765);
    const query = heldSearchParams(DEFAULT_STATE, 1234.4, held).toString();
    expect(parseHeldTime(query)).toBe(1234);
    expect(parseHeldPointer(query)).toEqual(held);
    expect(held).toEqual({ x: 0.123, y: -0.988 });
  });

  it("leaves a centred pointer out and refuses a hostile one", () => {
    expect(heldSearchParams(DEFAULT_STATE, 0, { x: 0, y: -0.0001 }).has("x")).toBe(false);
    expect(parseHeldPointer("?x=1e9&y=-1e9")).toEqual({ x: 2, y: -2 });
    expect(parseHeldPointer("?x=nope&y=NaN")).toEqual({ x: 0, y: 0 });
  });

  it("ignores nonsense and clamps the rest", () => {
    expect(parseHeldTime("?t=soon")).toBeNull();
    expect(parseHeldTime("?t=")).toBeNull();
    expect(parseHeldTime("?t=-5")).toBe(0);
    expect(parseHeldTime("?t=1e99")).toBe(MAX_HELD_MS);
  });
});

describe("export formats", () => {
  it("stay within what the engine accepts and video-safe even sizes", () => {
    for (const { width, height } of EXPORT_FORMATS) {
      expect(Math.max(width, height)).toBeLessThanOrEqual(8192);
      expect((width % 2) + (height % 2)).toBe(0);
    }
  });

  it("falls back to the first for an unknown id", () => {
    expect(exportFormat("4k").width).toBe(3840);
    expect(exportFormat("imax")).toBe(EXPORT_FORMATS[0]);
  });
});

describe("resolutionForBox", () => {
  it("spends a tier's pixels in the shape of the box", () => {
    const { width, height } = resolutionForBox(1200, 300, 4, 2);
    expect(width / height).toBeCloseTo(4, 1);
    expect(width * height).toBeGreaterThan(640 * 392 * 0.98);
    expect(width * height).toBeLessThan(640 * 392 * 1.02);
  });

  it("never renders finer than the screen, or nothing at all", () => {
    expect(resolutionForBox(200, 100, 12, 1)).toEqual({ width: 200, height: 100 });
    expect(resolutionForBox(4000, 1, 2, 1).height).toBe(1);
  });
});

describe("embedMarkup", () => {
  it("carries the link's parameters over as attributes", () => {
    const link = instrumentSearchParams({ ...DEFAULT_STATE, mode: 17, seed: 12, hue: 40 });
    const markup = embedMarkup("https://example.com/starforge-field.js", link);
    expect(markup).toContain('<script type="module" src="https://example.com/starforge-field.js"></script>');
    expect(markup).toContain('mode="titan"');
    expect(markup).toContain('seed="12"');
    expect(markup).toContain('hue="40"');
  });
});
