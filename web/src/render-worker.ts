/**
 * One strip renderer in the parallel pool.
 *
 * Owns a private engine instance, applies the complete state for every request,
 * and transfers exactly the rows it was asked for. See `render-pool.ts` for why
 * splitting a frame this way is exact.
 */

import { engineFrom, renderStrip, type Engine } from "./engine";
import type { WorkerReply, WorkerRequest } from "./render-pool";

// The project compiles against the DOM lib, whose `self.postMessage` is the
// window form (it takes a target origin). Narrow to the worker shape instead of
// mixing lib files, which conflict.
const scope = self as unknown as {
  postMessage(message: WorkerReply, transfer?: Transferable[]): void;
  onmessage: ((event: MessageEvent<WorkerRequest>) => void) | null;
};

let engine: Engine | null = null;

scope.onmessage = async (event) => {
  const request = event.data;

  if (request.type === "init") {
    try {
      const instance = await WebAssembly.instantiate(request.module, {});
      engine = engineFrom(instance.exports);
      scope.postMessage({ type: "ready" });
    } catch (error) {
      scope.postMessage({ type: "init-error", error: describe(error) });
    }

    return;
  }

  const { id, params, y0, y1 } = request;

  try {
    if (!engine) {
      throw new Error("Render worker used before it was initialised.");
    }

    const strip = renderStrip(engine, params, y0, y1);
    // WebAssembly memory cannot be transferred, but a copy of the rows can, so
    // the main thread receives them without a second copy.
    const bytes = strip.bytes.slice().buffer;
    scope.postMessage({ type: "band", id, y0, y1, sum: strip.sum, bytes }, [bytes]);
  } catch (error) {
    scope.postMessage({ type: "band-error", id, error: describe(error) });
  }
};

function describe(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}
