/**
 * Chooses how finely to render while playing, from how long frames take.
 */

import { ADAPTIVE_SCALES, nextAdaptiveScale } from "./instrument-state";

/** Frames measured before the resolution may move. */
const SAMPLES = 30;
/** The same, when frames are so late that waiting would be felt. */
const SAMPLES_LATE = 6;

export class Governor {
  /** Tier to render at, for `resolutionForScale`. */
  scale: number = ADAPTIVE_SCALES[0];
  /** Smoothed cost of a frame. */
  frameMs = 0;

  private samples = 0;

  measure(ms: number) {
    this.frameMs = this.frameMs === 0 ? ms : this.frameMs * 0.85 + ms * 0.15;
    this.samples += 1;
  }

  /** Forget the timings, because the next frames will cost something else. */
  reset() {
    this.frameMs = 0;
    this.samples = 0;
  }

  /** Move by one tier at most, towards what fits in the budget. */
  adapt(budgetMs: number) {
    if (this.samples < (this.frameMs > budgetMs * 1.6 ? SAMPLES_LATE : SAMPLES)) {
      return;
    }

    const next = nextAdaptiveScale(this.scale, this.frameMs, budgetMs);
    this.samples = 0;

    if (next !== this.scale) {
      this.scale = next;
      this.reset();
    }
  }
}
