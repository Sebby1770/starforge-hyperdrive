/**
 * Downloads the engine build this browser can run.
 *
 * There are two, and they draw identical pictures. One shades four pixels at a
 * time with WebAssembly SIMD; the other is for browsers without it.
 */

import { engineFrom, type Engine } from "./engine";
import { MODES } from "./instrument-state";

export type EngineUrls = { simd: string; baseline: string };
export type LoadedEngine = { engine: Engine; module: WebAssembly.Module };

/** A module whose only function needs SIMD: `i8x16.popcnt(i8x16.splat(0))`. */
const SIMD_PROBE = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 5, 1, 96, 0, 1, 123, 3, 2, 1, 0, 10, 10, 1, 8, 0, 65, 0, 253, 15,
  253, 98, 11
]);

export function supportsSimd(): boolean {
  return WebAssembly.validate(SIMD_PROBE);
}

export async function loadEngine(
  urls: EngineUrls,
  simd: boolean = supportsSimd()
): Promise<LoadedEngine> {
  if (simd) {
    try {
      return await download(urls.simd);
    } catch {
      // The other build draws the same pictures, only slower.
    }
  }

  return download(urls.baseline);
}

async function download(url: string): Promise<LoadedEngine> {
  const response = await fetch(url);

  if (!response.ok) {
    throw new Error(`the download failed (${response.status}).`);
  }

  // Compile once and keep the module: every pool worker instantiates it without
  // fetching or validating the bytes again.
  const module = await WebAssembly.compile(await response.arrayBuffer());
  const engine = engineFrom((await WebAssembly.instantiate(module, {})).exports);

  if (engine.mode_count() !== MODES.length) {
    throw new Error(`it has ${engine.mode_count()} scenes and the page expects ${MODES.length}.`);
  }

  return { engine, module };
}
