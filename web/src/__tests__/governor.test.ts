import { describe, expect, it } from "vitest";
import { Governor } from "../governor";
import { ADAPTIVE_SCALES } from "../instrument-state";

function run(governor: Governor, frames: number, ms: number, budgetMs = 10) {
  for (let frame = 0; frame < frames; frame += 1) {
    governor.measure(ms);
    governor.adapt(budgetMs);
  }
}

describe("Governor", () => {
  it("waits for enough frames, then climbs one tier at a time", () => {
    const governor = new Governor();
    run(governor, 29, 1);
    expect(governor.scale).toBe(ADAPTIVE_SCALES[0]);
    run(governor, 1, 1);
    expect(governor.scale).toBe(ADAPTIVE_SCALES[1]);
    run(governor, 30, 1);
    expect(governor.scale).toBe(ADAPTIVE_SCALES[2]);
  });

  it("steps down sooner when frames are very late", () => {
    const governor = new Governor();
    governor.scale = ADAPTIVE_SCALES[2];
    run(governor, 6, 40);
    expect(governor.scale).toBe(ADAPTIVE_SCALES[1]);
  });

  it("judges a tier only by frames measured since the last reset", () => {
    const governor = new Governor();
    governor.scale = ADAPTIVE_SCALES[2];
    governor.measure(500);
    governor.reset();
    expect(governor.frameMs).toBe(0);
    run(governor, 30, 1);
    expect(governor.scale).toBe(ADAPTIVE_SCALES[3]);
  });
});
