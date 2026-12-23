/**
 * `<starforge-field>`: one live scene, for any web page.
 *
 * Its attributes are the parameters of a share link, so whatever the instrument
 * can link to, a page can embed. Children are laid out on top of the picture.
 *
 * A field usually sits behind someone else's content, so it holds back. Nothing
 * downloads or runs until it is about to scroll into view, it stops once it has
 * left, all fields on a page share one engine, and a system that asks for
 * reduced motion gets a still.
 */

import type { EngineParams, RenderedFrame } from "./engine";
import { Governor } from "./governor";
import {
  DEFAULT_STATE,
  TIER_SCALES,
  parseHeldPointer,
  parseHeldTime,
  parseInstrumentState,
  resolutionForBox
} from "./instrument-state";
import { createRenderer, type Renderer } from "./renderer";

export type FieldEngine = { render(params: EngineParams): Promise<RenderedFrame> };

/** Everything a share link can say. */
const LINKED = ["mode", "intensity", "seed", "speed", "hue", "glow", "quality", "t", "x", "y"];

/** Every scene is under way by now, and some are dark at zero. */
const OPENING_MS = 2400;
const FADE_MS = 700;
const MIN_FRAME_MS = 1000 / 60 - 3;
/** Half a 60 Hz frame, because the page around the field has work to do too. */
const BUDGET_MS = 1000 / 120;
const STILL_SCALE = 6;

const STYLE = `
:host { display: block; position: relative; isolation: isolate; overflow: hidden; min-height: 12rem; background: #050506; }
:host([hidden]) { display: none; }
:host([interactive]) { touch-action: pan-y; }
canvas { position: absolute; inset: 0; z-index: -1; width: 100%; height: 100%; }
`;

/** Build the element class around whatever starts the engine. */
export function fieldElement(start: () => Promise<FieldEngine>): CustomElementConstructor {
  let started: Promise<FieldEngine> | null = null;
  const sharedEngine = () => (started ??= start());

  return class StarforgeField extends HTMLElement {
    static readonly observedAttributes = [...LINKED, "paused"];

    readonly #reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
    readonly #governor = new Governor();
    #engine: FieldEngine | null = null;
    #canvas: HTMLCanvasElement | null = null;
    #renderer: Renderer | null = null;
    /** Aborted when the field leaves the page, taking its listeners along. */
    #stay = new AbortController();

    #state = DEFAULT_STATE;
    #clock = OPENING_MS;
    #pointer = { x: 0, y: 0, down: false };
    #mayMove = !this.#reducedMotion.matches;
    #visible = false;
    #starting = false;
    #shown = false;
    #busy = false;
    #again = false;
    #animation = 0;
    #lastFrameAt = 0;

    constructor() {
      super();
      const style = document.createElement("style");
      style.textContent = STYLE;
      this.attachShadow({ mode: "open" }).append(style, document.createElement("slot"));
    }

    /** Whether the picture is held, by an attribute or by reduced motion. */
    get paused(): boolean {
      return !this.#mayMove || this.hasAttribute("paused") || this.hasAttribute("t");
    }

    /** Animate from the moment on show, even where reduced motion is asked for. */
    play() {
      this.#mayMove = true;
      this.removeAttribute("paused");
      this.removeAttribute("t");
      this.#sync();
    }

    pause() {
      this.setAttribute("paused", "");
    }

    connectedCallback() {
      this.#stay = new AbortController();
      const { signal } = this.#stay;
      this.#read();

      const seen = new IntersectionObserver(
        (entries) => {
          this.#visible = entries.at(-1)?.isIntersecting ?? false;
          this.#sync();
        },
        { rootMargin: "20%" }
      );
      const sized = new ResizeObserver(() => this.#fit());
      seen.observe(this);
      sized.observe(this);
      signal.addEventListener("abort", () => {
        seen.disconnect();
        sized.disconnect();
      });

      this.#reducedMotion.addEventListener(
        "change",
        (event) => {
          this.#mayMove = !event.matches;
          this.#sync();
        },
        { signal }
      );

      for (const type of ["pointermove", "pointerdown", "pointerup"] as const) {
        this.addEventListener(type, (event) => this.#steer(event), { signal });
      }
      for (const type of ["pointerleave", "pointercancel"] as const) {
        this.addEventListener(type, () => this.#release(), { signal });
      }
    }

    disconnectedCallback() {
      this.#stay.abort();
      this.#visible = false;
      cancelAnimationFrame(this.#animation);
      // Browsers cap live GPU contexts, so a removed field gives its own back.
      this.#renderer?.destroy();
      this.#renderer = null;
      this.#canvas?.remove();
      this.#canvas = null;
    }

    attributeChangedCallback(_name: string, before: string | null, after: string | null) {
      if (this.isConnected && before !== after) {
        this.#read();
        this.#sync();
      }
    }

    /** Take the composition from the attributes, exactly as from a link. */
    #read() {
      const link = new URLSearchParams();

      for (const name of LINKED) {
        const value = this.getAttribute(name);

        if (value !== null) {
          link.set(name, value);
        }
      }

      const search = link.toString();
      const next = parseInstrumentState(search);
      const heldAt = parseHeldTime(search);

      if (next.mode !== this.#state.mode) {
        this.#governor.reset();
      }
      if (heldAt !== null) {
        this.#clock = heldAt;
        this.#pointer = { ...parseHeldPointer(search), down: false };
      }

      this.#state = next;
    }

    /** Start, stop or redraw, whichever the current state calls for. */
    #sync() {
      cancelAnimationFrame(this.#animation);

      if (!this.#visible) {
        return;
      }

      if (!this.#renderer) {
        void this.#start();
      } else if (this.paused) {
        void this.#paint();
      } else {
        this.#lastFrameAt = performance.now();
        this.#animation = requestAnimationFrame((now) => this.#tick(now));
      }
    }

    async #start() {
      if (this.#starting) {
        return;
      }

      this.#starting = true;

      try {
        this.#engine = await sharedEngine();

        if (this.isConnected) {
          this.#canvas = document.createElement("canvas");
          this.#canvas.setAttribute("aria-hidden", "true");
          this.#renderer = createRenderer(this.#canvas, {
            fadeMs: FADE_MS,
            onRestored: () => void this.#paint()
          });
          this.shadowRoot?.prepend(this.#canvas);
          this.#fit();
          this.#sync();
        }
      } catch {
        this.#fail();
      } finally {
        this.#starting = false;
      }
    }

    #fail() {
      cancelAnimationFrame(this.#animation);
      this.dispatchEvent(new Event("error"));
    }

    #tick(now: number) {
      this.#animation = requestAnimationFrame((next) => this.#tick(next));
      const delta = now - this.#lastFrameAt;

      if (delta >= MIN_FRAME_MS) {
        // Capped, so a field that was hidden resumes instead of leaping.
        this.#clock += Math.min(delta, 100) * (this.#state.speed / 100);
        this.#lastFrameAt = now;
        void this.#paint();
        this.#governor.adapt(BUDGET_MS);
      }
    }

    /** Draw the current moment. Requests during a frame fold into one more. */
    async #paint() {
      const { width, height } = this.#box();

      if (!this.#engine || !this.#renderer || width * height === 0) {
        return;
      }
      if (this.#busy) {
        this.#again = true;
        return;
      }

      this.#busy = true;
      const { mode, seed, intensity, hue, glow } = this.#state;
      const started = performance.now();

      try {
        const frame = await this.#engine.render({
          ...resolutionForBox(width, height, this.#scale(), window.devicePixelRatio || 1),
          mode,
          seed,
          intensity: intensity / 100,
          hue: hue / 360,
          pointerX: this.#pointer.x,
          pointerY: this.#pointer.y,
          pointerDown: this.#pointer.down,
          elapsedMs: this.#clock
        });
        this.#governor.measure(performance.now() - started);
        this.#show(frame, glow / 100, `${mode}:${seed}`);
      } catch {
        this.#fail();
      }

      this.#busy = false;

      if (this.#again) {
        this.#again = false;
        void this.#paint();
      }
    }

    #show(frame: RenderedFrame, glow: number, scene: string) {
      // The field may have left the page while the frame was being drawn.
      if (!this.#renderer) {
        return;
      }

      this.#renderer.draw(frame.pixels, frame.width, frame.height, { glow, scene });

      if (!this.#shown) {
        this.#shown = true;
        this.dispatchEvent(new Event("load"));
      }
      if (this.paused) {
        this.#finishFade();
      }
    }

    /** Playback redraws anyway; a held picture has to run its own crossfade. */
    #finishFade() {
      cancelAnimationFrame(this.#animation);
      this.#animation = requestAnimationFrame(() => {
        if (this.#renderer?.present()) {
          this.#finishFade();
        }
      });
    }

    #scale(): number {
      if (this.#state.quality !== "auto") {
        return TIER_SCALES[this.#state.quality];
      }

      return this.paused ? STILL_SCALE : this.#governor.scale;
    }

    #box() {
      return { width: this.clientWidth, height: this.clientHeight };
    }

    #fit() {
      const { width, height } = this.#box();

      if (this.#renderer && width * height > 0) {
        const density = Math.min(window.devicePixelRatio || 1, 2, 2560 / Math.max(width, height));
        this.#renderer.setOutputSize(Math.ceil(width * density), Math.ceil(height * density));
        this.#renderer.present();
        void this.#paint();
      }
    }

    #steer(event: PointerEvent) {
      const box = this.getBoundingClientRect();

      if (this.hasAttribute("interactive") && !this.paused && box.width * box.height > 0) {
        this.#pointer = {
          x: ((event.clientX - box.left - box.width / 2) / box.height) * 2,
          y: ((event.clientY - box.top - box.height / 2) / box.height) * 2,
          down: event.buttons !== 0
        };
      }
    }

    #release() {
      if (!this.paused) {
        this.#pointer = { x: 0, y: 0, down: false };
      }
    }
  };
}
