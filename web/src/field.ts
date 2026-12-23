/**
 * Entry point of `starforge-field.js`, the one file that other sites load.
 *
 * Both engines and the render worker are inlined. The file then works from any
 * origin, or copied to one's own, with nothing else to host.
 */

import { renderWhole } from "./engine";
import { fieldElement, type FieldEngine } from "./field-element";
import { loadEngine } from "./load-engine";
import { RenderPool, poolSizeFor, type PoolWorker } from "./render-pool";
import RenderWorker from "./render-worker.ts?worker&inline";
import baseline from "./wasm/starforge_hyperdrive.wasm?url&inline";
import simd from "./wasm/starforge_hyperdrive_simd.wasm?url&inline";

/** A guest should not take every core. */
const MAX_WORKERS = 4;

async function start(): Promise<FieldEngine> {
  const { engine, module } = await loadEngine({ simd, baseline });
  const size = Math.min(MAX_WORKERS, poolSizeFor(navigator.hardwareConcurrency));
  let pool = await RenderPool.create(module, size, () => new RenderWorker() as unknown as PoolWorker);

  return {
    async render(params) {
      try {
        if (pool) {
          return await pool.render(params);
        }
      } catch {
        pool?.dispose();
        pool = null;
      }

      return renderWhole(engine, params);
    }
  };
}

if (!customElements.get("starforge-field")) {
  customElements.define("starforge-field", fieldElement(start));
}
