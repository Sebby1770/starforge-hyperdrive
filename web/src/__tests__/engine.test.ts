import { describe, expect, it } from "vitest";
import { STRIP_CAPACITY_BYTES, engineFrom, renderWhole, type Engine, type EngineParams } from "../engine";

const PARAMS: EngineParams = {
  width: 320,
  height: 196,
  mode: 13,
  intensity: 0.8,
  hue: 0.1,
  seed: 7,
  pointerX: 0.2,
  pointerY: -0.3,
  pointerDown: true,
  elapsedMs: 900
};

/** An engine whose pixels are their own row number. */
function fakeEngine() {
  const calls: string[] = [];
  const memory = new WebAssembly.Memory({ initial: Math.ceil(STRIP_CAPACITY_BYTES / 65536) + 1 });
  let width = 0;
  const log =
    (name: string) =>
    (...args: number[]) => {
      calls.push(`${name}(${args.join()})`);
    };
  const engine: Engine = {
    memory,
    mode_count: () => 20,
    lane_width: () => 4,
    framebuffer_ptr: () => 64,
    max_strip_rows: () => Math.floor(STRIP_CAPACITY_BYTES / (width * 4)),
    set_frame: (w) => {
      width = w;
    },
    set_pointer: log("pointer"),
    set_mode: log("mode"),
    set_intensity: log("intensity"),
    set_hue: log("hue"),
    reseed: log("seed"),
    render_strip: (_, y0, y1) => {
      const bytes = new Uint8Array(memory.buffer, 64);
      for (let y = y0; y < y1; y += 1) {
        bytes.fill(y % 251, (y - y0) * width * 4, (y - y0 + 1) * width * 4);
      }
      return (y1 - y0) * width * 0.5;
    }
  };
  return { engine, calls };
}

describe("renderWhole", () => {
  it("states every setting before rendering", () => {
    const { engine, calls } = fakeEngine();
    renderWhole(engine, PARAMS);
    expect(calls.sort()).toEqual([
      "hue(0.1)",
      "intensity(0.8)",
      "mode(13)",
      "pointer(0.2,-0.3,1)",
      "seed(7)"
    ]);
  });

  it("assembles a frame larger than the engine's buffer", () => {
    const { engine } = fakeEngine();
    const frame = renderWhole(engine, { ...PARAMS, width: 3840, height: 2160 });
    expect(frame.flux).toBeCloseTo(0.5, 6);
    for (const y of [0, 260, 261, 262, 1500, 2159]) {
      expect(frame.pixels[y * 3840 * 4]).toBe(y % 251);
    }
  });
});

describe("engineFrom", () => {
  it("names the export that is missing", () => {
    const { engine } = fakeEngine();
    const { render_strip: _, ...rest } = engine;
    expect(() => engineFrom(rest as unknown as WebAssembly.Exports)).toThrow("render_strip");
    expect(() => engineFrom({})).toThrow("memory");
  });
});
