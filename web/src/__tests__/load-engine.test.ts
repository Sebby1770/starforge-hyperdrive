import { afterEach, describe, expect, it, vi } from "vitest";
import { MODES } from "../instrument-state";
import { loadEngine, supportsSimd } from "../load-engine";

const URLS = { simd: "simd.wasm", baseline: "baseline.wasm" };

/** Serve named files, and report which were asked for. */
function serve(files: Record<string, Uint8Array | number>) {
  const asked: string[] = [];
  vi.stubGlobal("fetch", async (url: string) => {
    asked.push(url);
    const file = files[url];
    return file instanceof Uint8Array
      ? new Response(file as BodyInit)
      : new Response(null, { status: file ?? 404 });
  });
  return asked;
}

/** The engine's exports, as a module small enough to assemble by hand. */
function tinyEngine(modes: number): Uint8Array {
  const NAMES = [
    "mode_count", "lane_width", "framebuffer_ptr", "max_strip_rows", "set_frame",
    "set_pointer", "set_mode", "set_intensity", "set_hue", "reseed", "render_strip"
  ];
  const text = (value: string) => [value.length, ...new TextEncoder().encode(value)];
  // Lengths are LEB128: seven bits to a byte, low bits first.
  const section = (id: number, body: number[]) => [
    id, (body.length & 127) | 128, body.length >> 7, ...body
  ];
  // Every export is one function, `() => modes`.
  const exports = [
    NAMES.length + 1,
    ...text("memory"), 2, 0,
    ...NAMES.flatMap((name) => [...text(name), 0, 0])
  ];
  return new Uint8Array([
    0, 97, 115, 109, 1, 0, 0, 0,
    1, 5, 1, 96, 0, 1, 127, // type: () => i32
    3, 2, 1, 0, // one function of that type
    5, 3, 1, 0, 1, // one page of memory
    ...section(7, exports),
    10, 6, 1, 4, 0, 65, modes, 11 // i32.const modes
  ]);
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("loadEngine", () => {
  it("asks for the SIMD build alone when the browser can run it", async () => {
    const asked = serve({ "simd.wasm": tinyEngine(MODES.length) });
    const { engine } = await loadEngine(URLS, true);
    expect(engine.mode_count()).toBe(MODES.length);
    expect(asked).toEqual(["simd.wasm"]);
  });

  it("asks for the baseline build alone when it cannot", async () => {
    const asked = serve({ "baseline.wasm": tinyEngine(MODES.length) });
    await loadEngine(URLS, false);
    expect(asked).toEqual(["baseline.wasm"]);
  });

  it("falls back when the SIMD build is missing or does not start", async () => {
    for (const broken of [404, new Uint8Array([1, 2, 3])]) {
      const asked = serve({ "simd.wasm": broken, "baseline.wasm": tinyEngine(MODES.length) });
      await loadEngine(URLS, true);
      expect(asked).toEqual(["simd.wasm", "baseline.wasm"]);
    }
  });

  it("reports the failure when neither build loads", async () => {
    serve({});
    await expect(loadEngine(URLS, true)).rejects.toThrow("404");
  });

  it("refuses an engine with a different set of scenes", async () => {
    serve({ "baseline.wasm": tinyEngine(3) });
    await expect(loadEngine(URLS, false)).rejects.toThrow("3 scenes");
  });
});

describe("supportsSimd", () => {
  it("recognises that this runtime has SIMD", () => {
    expect(supportsSimd()).toBe(true);
  });

  it("follows the runtime's own verdict", () => {
    vi.spyOn(WebAssembly, "validate").mockReturnValue(false);
    expect(supportsSimd()).toBe(false);
    vi.restoreAllMocks();
  });
});
