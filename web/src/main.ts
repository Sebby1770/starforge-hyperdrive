import "./styles.css";
import { initIdleFade, initUiChrome } from "./effects";
import { renderWhole, type Engine, type EngineParams, type RenderedFrame } from "./engine";
import { Governor } from "./governor";
import {
  EXPORT_FORMATS,
  MAX_GLOW,
  MAX_HUE,
  MAX_INTENSITY,
  MAX_SEED,
  MAX_SPEED,
  MIN_GLOW,
  MIN_HUE,
  MIN_INTENSITY,
  MIN_SPEED,
  MODES,
  MODE_NOTES,
  OPENING_MODE,
  PRESETS,
  SCENE_ORDER,
  TILE_HEIGHT,
  TILE_WIDTH,
  TIER_SCALES,
  boundedInteger,
  embedMarkup,
  exportFormat,
  instrumentSearchParams,
  neighbourMode,
  normaliseState,
  heldPointer,
  heldSearchParams,
  parseHeldPointer,
  parseHeldTime,
  parseInstrumentState,
  resolutionForScale,
  type InstrumentState,
  type QualityTier
} from "./instrument-state";
import { isInteractiveShortcutTarget } from "./keyboard";
import { loadEngine } from "./load-engine";
import { createMidi } from "./midi";
import { startRecording, type Recording } from "./recorder";
import { RenderPool, poolSizeFor, type PoolWorker } from "./render-pool";
import { createRenderer, type Look, type RenderMetrics } from "./renderer";
import { createSoundscape, type Pulse, type SoundSource } from "./sound";
import { createVault, localStore } from "./vault";
import baselineUrl from "./wasm/starforge_hyperdrive.wasm?url";
import simdUrl from "./wasm/starforge_hyperdrive_simd.wasm?url";

/**
 * Shortest gap between animation frames.
 *
 * A little under a 60 Hz refresh, so displays at 60 draw every refresh while
 * faster ones settle on a steady divisor. Setting it *at* the interval makes
 * ordinary timer jitter skip refreshes and halve the frame rate.
 */
const MIN_FRAME_MS = 1000 / 60 - 3;

/** Engine cost automatic quality aims for on the main thread, and on the pool. */
const MAIN_BUDGET_MS = 11;
const POOL_BUDGET_MS = (1000 / 60) * 0.8;

/**
 * Tiers for a held frame, which has no frame rate to protect: only the wait
 * after each change. The finer one needs SIMD spread over the pool.
 */
const STILL_SCALE = 6;
const STILL_SCALE_FAST = 12;

const FADE_MS = 700;
const TOUR_MS = 16_000;
const OPENING_MS = 2400;
const UNDO_LIMIT = 50;

const app = element<HTMLElement>("#app");
const canvas = element<HTMLCanvasElement>("#starfield");
const statusLine = element<HTMLElement>("#status");
const panel = element<HTMLElement>("#panel");
const panelToggle = element<HTMLButtonElement>("#panel-toggle");
const seedInput = element<HTMLInputElement>("#seed");
const qualitySelect = element<HTMLSelectElement>("#quality");
const formatSelect = element<HTMLSelectElement>("#format");
const undoButton = element<HTMLButtonElement>("#undo");
const tourButton = element<HTMLButtonElement>("#tour");
const recordButton = element<HTMLButtonElement>("#record");
const exportButton = element<HTMLButtonElement>("#export-png");
const fullscreenButton = element<HTMLButtonElement>("#fullscreen");
const trackInput = element<HTMLInputElement>("#track-file");
const meters = {
  fps: element("#fps"),
  frame: element("#render-ms"),
  resolution: element("#resolution"),
  backend: element("#backend"),
  flux: element("#flux")
};
const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");

const SLIDERS = [
  { key: "intensity", min: MIN_INTENSITY, max: MAX_INTENSITY, unit: "%", spoken: "percent" },
  { key: "speed", min: MIN_SPEED, max: MAX_SPEED, unit: "%", spoken: "percent" },
  { key: "hue", min: MIN_HUE, max: MAX_HUE, unit: "°", spoken: "degrees" },
  { key: "glow", min: MIN_GLOW, max: MAX_GLOW, unit: "%", spoken: "percent" }
] as const;
const sliders = SLIDERS.map((slider) => ({
  ...slider,
  input: element<HTMLInputElement>(`#${slider.key}`),
  output: element<HTMLOutputElement>(`#${slider.key}-output`)
}));

const sound = createSoundscape();
const vault = createVault(localStore());

let state = readLinkedState();
const linkedMoment = parseHeldTime(window.location.search);
let isPlaying = linkedMoment === null && !reducedMotion.matches;
let clock = linkedMoment ?? (reducedMotion.matches ? OPENING_MS : 0);
/** Pointer in field units, resting at the centre. */
let pointer = {
  ...(linkedMoment === null ? { x: 0, y: 0 } : parseHeldPointer(window.location.search)),
  down: false
};
let pulse: Pulse = { bass: 0, level: 0 };
const undoStack: InstrumentState[] = [];

/** Its tier is kept while a held frame borrows a finer one. */
let governor = new Governor();
let metrics: RenderMetrics = { uploadMs: 0, drawMs: 0 };
let lastFlux = 0;
let framesShown = 0;
let lastFrameAt = 0;
let lastMeterAt = 0;
let animation = 0;
let fadeAnimation = 0;
let quietTimer = 0;
let tourTimer = 0;
let recording: Recording | null = null;

let pool: RenderPool | null = null;
let poolBusy = false;
let poolAgain = false;

const renderer = orFail(
  () => createRenderer(canvas, { fadeMs: FADE_MS, onRestored: () => paint() }),
  "This browser cannot show the picture: it offers neither WebGL2 nor a 2D canvas."
);

let engine: Engine;
let engineModule: WebAssembly.Module;

try {
  ({ engine, module: engineModule } = await loadEngine({ simd: simdUrl, baseline: baselineUrl }));
} catch (error) {
  fail(`The engine could not start: ${describe(error)}`);
  throw error;
}

buildScenes();
buildPresets();
buildFormats();
listen();
offerMidi();
initUiChrome();
initIdleFade(app, () => isPlaying && (document.fullscreenElement === app || tourTimer !== 0));
togglePanel(window.innerWidth > 1180 && window.innerHeight > 700);
syncControls();
syncPlayback();
syncVault();
meters.backend.textContent = backendLabel();
fitCanvas();
writeLink();
paint();
app.setAttribute("aria-busy", "false");

if (isPlaying) {
  startAnimation();
  say("Move to steer. Press and hold to pull harder.");
} else if (linkedMoment !== null) {
  say("Opened on a held frame. Press Play to set it moving.");
} else {
  say("Paused, because your system asks for reduced motion. Press Play to animate.");
}

void startPool().then(saveForOffline);
drawThumbnails();

// --- Setup -------------------------------------------------------------------

function element<T extends Element = HTMLElement>(selector: string): T {
  const found = document.querySelector<T>(selector);

  if (!found) {
    throw new Error(`Starforge UI is missing ${selector}.`);
  }

  return found;
}

function orFail<T>(attempt: () => T, message: string): T {
  try {
    return attempt();
  } catch (error) {
    fail(message);
    throw error;
  }
}

/** Failure here is never fatal: frames simply keep rendering on this thread. */
async function startPool() {
  const size = poolSizeFor(navigator.hardwareConcurrency);

  if (size === 0 || typeof Worker === "undefined") {
    return;
  }

  pool = await RenderPool.create(
    engineModule,
    size,
    () =>
      new Worker(new URL("./render-worker.ts", import.meta.url), {
        type: "module"
      }) as unknown as PoolWorker
  );
  meters.backend.textContent = backendLabel();
  governor.reset();

  // With workers sharing the load the lowest tier is needlessly coarse to open
  // on. A machine that cannot keep up steps back down within a few frames.
  if (pool) {
    governor.scale = Math.max(governor.scale, engine.lane_width() > 1 ? 4 : 3);
  }

  paint();
}

/** Nothing depends on the offline copy, so a browser may refuse to keep it. */
function saveForOffline() {
  if (import.meta.env.PROD && "serviceWorker" in navigator) {
    navigator.serviceWorker.register("./sw.js").catch(() => undefined);
  }
}

function backendLabel() {
  const name = renderer.backend === "webgl" ? "WebGL2" : "Canvas2D";
  const simd = engine.lane_width() > 1 ? " · SIMD" : "";
  return `${name}${simd}${pool ? ` ×${pool.size}` : ""}`;
}

function buildScenes() {
  const strip = element("#scenes");

  for (const mode of SCENE_ORDER) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "mode-button";
    button.dataset.mode = String(mode);
    const picture = document.createElement("canvas");
    picture.setAttribute("aria-hidden", "true");
    button.append(picture, MODES[mode]);
    button.addEventListener("click", () => selectMode(mode));
    strip.append(button);
  }
}

function buildPresets() {
  const list = element("#presets");

  for (const preset of PRESETS) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = preset.name;
    button.dataset.preset = preset.id;
    button.addEventListener("click", () => {
      remember();
      update({ ...state, ...preset.state }, `${preset.name} loaded.`);
    });
    list.append(button);
  }
}

function buildFormats() {
  for (const { id, name, width, height } of EXPORT_FORMATS) {
    formatSelect.append(new Option(`${name}, ${width} × ${height}`, id));
  }
}

/** Fill in the scene pictures one at a time, when the page has a moment. */
function drawThumbnails() {
  const buttons = [...document.querySelectorAll<HTMLButtonElement>(".mode-button")];
  const later: (work: () => void) => void =
    "requestIdleCallback" in window
      ? (work) => window.requestIdleCallback(work, { timeout: 400 })
      : (work) => window.setTimeout(work, 30);

  const step = () => {
    const button = buttons.shift();
    const picture = button?.querySelector("canvas");

    if (button && picture) {
      const mode = Number(button.dataset.mode);
      // The scene's own preset, so the picture shows it at its best.
      const look = PRESETS.find((preset) => preset.state.mode === mode)?.state;
      drawThumbnail(picture, normaliseState({ ...state, hue: 0, ...look, mode }), 6000);
      later(step);
    }
  };

  later(step);
}

function drawThumbnail(target: HTMLCanvasElement, scene: InstrumentState, atMs: number) {
  const { pixels, width, height } = renderWhole(engine, {
    ...engineParams(scene),
    ...resolutionForScale(1),
    pointerX: 0,
    pointerY: 0,
    pointerDown: false,
    elapsedMs: atMs
  });
  target.width = width;
  target.height = height;
  target.getContext("2d")?.putImageData(new ImageData(new Uint8ClampedArray(pixels), width, height), 0, 0);
}

// --- Rendering ---------------------------------------------------------------

/** Engine settings for a composition, before any size, pointer or sound. */
function engineParams(from: InstrumentState) {
  return {
    mode: from.mode,
    intensity: from.intensity / 100,
    hue: from.hue / 360,
    seed: from.seed
  };
}

function frameParams(size: { width: number; height: number }): EngineParams {
  const params = engineParams(state);

  return {
    ...params,
    ...size,
    intensity: params.intensity * (1 + pulse.bass * 0.55),
    pointerX: pointer.x,
    pointerY: pointer.y,
    pointerDown: pointer.down,
    elapsedMs: clock
  };
}

function currentLook(): Look {
  return {
    glow: Math.min(1.6, (state.glow / 100) * (1 + pulse.bass * 1.1)),
    scene: `${state.mode}:${state.seed}`
  };
}

function currentScale(): number {
  if (state.quality !== "auto") {
    return TIER_SCALES[state.quality];
  }

  if (isPlaying) {
    return governor.scale;
  }

  return pool && engine.lane_width() > 1 ? STILL_SCALE_FAST : STILL_SCALE;
}

function paint() {
  const params = frameParams(resolutionForScale(currentScale()));
  const look = currentLook();

  if (!pool) {
    const started = performance.now();
    const frame = renderWhole(engine, params);
    governor.measure(performance.now() - started);
    show(frame, look);
    return;
  }

  // One frame in flight at a time. Requests that arrive meanwhile fold into a
  // single follow-up with whatever the state is by then, so dragging a slider
  // never builds a backlog.
  if (poolBusy) {
    poolAgain = true;
    return;
  }

  poolBusy = true;
  const started = performance.now();
  let failed = false;

  pool
    .render(params)
    .then((frame) => {
      governor.measure(performance.now() - started);
      show(frame, look);
    })
    .catch(() => {
      failed = true;
      abandonPool();
    })
    .finally(() => {
      poolBusy = false;

      if (poolAgain || failed) {
        poolAgain = false;
        paint();
      }
    });
}

function show(frame: RenderedFrame, look: Look) {
  metrics = renderer.draw(frame.pixels, frame.width, frame.height, look);
  lastFlux = frame.flux;
  framesShown += 1;
  meters.resolution.textContent = `${frame.width}×${frame.height}`;

  if (!isPlaying) {
    updateMeters();
    finishFade();
  }
}

/** Playback redraws every frame anyway; a held frame has to run its own fade. */
function finishFade() {
  cancelAnimationFrame(fadeAnimation);
  const step = () => {
    if (!isPlaying && renderer.present()) {
      fadeAnimation = requestAnimationFrame(step);
    }
  };
  fadeAnimation = requestAnimationFrame(step);
}

function abandonPool() {
  if (pool) {
    pool.dispose();
    pool = null;
    meters.backend.textContent = backendLabel();
    governor.reset();
    say("Parallel rendering stopped, so frames now render on one thread.", true);
  }
}

function startAnimation() {
  cancelAnimationFrame(animation);
  lastFrameAt = performance.now();
  lastMeterAt = lastFrameAt;
  framesShown = 0;
  animation = requestAnimationFrame(tick);
}

function tick(now: number) {
  if (!isPlaying) {
    return;
  }

  const delta = now - lastFrameAt;

  if (delta >= MIN_FRAME_MS) {
    pulse = sound.pulse();
    // Capped, so returning to a background tab resumes instead of leaping.
    clock += Math.min(delta, 100) * (state.speed / 100) * (1 + pulse.bass * 1.4);
    lastFrameAt = now;
    paint();

    if (state.quality === "auto") {
      governor.adapt(pool ? POOL_BUDGET_MS : MAIN_BUDGET_MS);
    }
  }

  if (now - lastMeterAt > 500) {
    meters.fps.textContent = String(Math.round((framesShown * 1000) / (now - lastMeterAt)));
    framesShown = 0;
    lastMeterAt = now;
    updateMeters();
  }

  animation = requestAnimationFrame(tick);
}

function updateMeters() {
  sound.follow(lastFlux, state.seed);
  meters.flux.textContent = `${Math.round((lastFlux / 1.6) * 100)}%`;
  meters.frame.textContent = `${(governor.frameMs + metrics.uploadMs + metrics.drawMs).toFixed(1)} ms`;
}

/** Cover the window, and give the GPU pass real display pixels to draw into. */
function fitCanvas() {
  const cover = Math.max(app.clientWidth / TILE_WIDTH, app.clientHeight / TILE_HEIGHT);
  const width = Math.ceil(TILE_WIDTH * cover);
  const height = Math.ceil(TILE_HEIGHT * cover);
  canvas.style.width = `${width}px`;
  canvas.style.height = `${height}px`;

  // Resizing mid-recording would corrupt or end the clip.
  if (!recording) {
    const density = Math.min(window.devicePixelRatio || 1, 2, 2560 / width);
    renderer.setOutputSize(even(width * density), even(height * density));
    renderer.present();
  }
}

/** Video encoders reject odd dimensions. */
function even(value: number) {
  return Math.max(2, Math.round(value / 2) * 2);
}

// --- State -------------------------------------------------------------------

function readLinkedState(): InstrumentState {
  const linked = parseInstrumentState(window.location.search);
  return new URLSearchParams(window.location.search).has("mode")
    ? linked
    : { ...linked, mode: OPENING_MODE };
}

/** Link to this composition, and to this exact moment when it is held. */
function link(): string {
  const url = new URL(window.location.href);
  url.search = linkParams().toString();
  url.hash = "";
  return url.toString();
}

function linkParams(): URLSearchParams {
  return isPlaying ? instrumentSearchParams(state) : heldSearchParams(state, clock, pointer);
}

function writeLink() {
  // Browsers throttle this call and throw past a limit; the link is a
  // convenience, so a dropped update must not break the control being dragged.
  try {
    window.history.replaceState(null, "", link());
  } catch {
    /* the next change writes it */
  }
}

function update(next: InstrumentState, message?: string) {
  const previous = state;
  state = normaliseState(next);

  if (state.mode !== previous.mode || state.quality !== previous.quality) {
    // Scenes differ widely in cost, so old measurements say nothing.
    governor.reset();
  }

  syncControls();
  writeLink();
  paint();

  if (message) {
    say(message);
  }
}

/** Note the current composition, so a jump away from it can be undone. */
function remember() {
  undoStack.push(state);

  if (undoStack.length > UNDO_LIMIT) {
    undoStack.shift();
  }

  undoButton.disabled = false;
}

function undo() {
  const previous = undoStack.pop();

  if (previous) {
    undoButton.disabled = undoStack.length === 0;
    update({ ...previous, quality: state.quality }, "Back to the previous composition.");
  }
}

function syncControls() {
  for (const { key, input, output, unit, spoken } of sliders) {
    input.value = String(state[key]);
    output.value = `${state[key]}${unit}`;
    input.setAttribute("aria-valuetext", `${state[key]} ${spoken}`);
  }

  seedInput.value = String(state.seed);
  qualitySelect.value = state.quality;
  element("#scene-name").textContent = MODES[state.mode];
  element("#scene-note").textContent = MODE_NOTES[state.mode];
  canvas.setAttribute(
    "aria-label",
    `${MODES[state.mode]}, seed ${state.seed}. ${MODE_NOTES[state.mode]}.`
  );

  document.querySelectorAll<HTMLButtonElement>(".mode-button").forEach((button) => {
    const active = Number(button.dataset.mode) === state.mode;

    if (active && button.getAttribute("aria-pressed") !== "true") {
      reveal(button);
    }

    button.setAttribute("aria-pressed", String(active));
  });

  document.querySelectorAll<HTMLButtonElement>("[data-preset]").forEach((button) => {
    const preset = PRESETS.find((candidate) => candidate.id === button.dataset.preset);
    const active =
      preset !== undefined &&
      (Object.keys(preset.state) as Array<keyof typeof preset.state>).every(
        (key) => preset.state[key] === state[key]
      );
    button.setAttribute("aria-pressed", String(active));
  });
}

/** Scroll the strip only; `scrollIntoView` could move the whole page. */
function reveal(button: HTMLElement) {
  const strip = element("#scenes");
  strip.scrollTo({
    left: button.offsetLeft - (strip.clientWidth - button.offsetWidth) / 2,
    // Jump on load; glide once the page is in use.
    behavior: reducedMotion.matches || app.ariaBusy === "true" ? "auto" : "smooth"
  });
}

function selectMode(mode: number) {
  if (mode !== state.mode) {
    remember();
    update({ ...state, mode });
  }

  restartTour();
}

function randomSeed(): number {
  return crypto.getRandomValues(new Uint32Array(1))[0];
}

function shuffle() {
  const seed = randomSeed();
  remember();
  update({ ...state, seed }, `Seed ${seed}.`);
}

function applySeed() {
  const seed = boundedInteger(seedInput.value, 0, MAX_SEED, state.seed);

  if (seed !== state.seed) {
    remember();
  }

  update({ ...state, seed });
}

// --- Playback ----------------------------------------------------------------

function setPlaying(next: boolean, message?: string) {
  if (next === isPlaying) {
    return;
  }

  isPlaying = next;
  pulse = { bass: 0, level: 0 };
  governor.restart();

  if (isPlaying) {
    startAnimation();
  } else {
    cancelAnimationFrame(animation);
    meters.fps.textContent = "–";
    stopTour();
    // Settle on what a link can carry, so the held frame and its link match.
    clock = Math.round(clock);
    pointer = { ...heldPointer(pointer.x, pointer.y), down: false };
  }

  paint();
  syncPlayback();
  writeLink();

  if (message) {
    say(message);
  }
}

function syncPlayback() {
  element("#playback-label").textContent = isPlaying ? "Pause" : "Play";
}

function toggleTour() {
  if (tourTimer !== 0) {
    stopTour();
    say("Tour ended.");
    return;
  }

  setPlaying(true);
  tourButton.setAttribute("aria-pressed", "true");
  tourTimer = window.setInterval(tourStep, TOUR_MS);
  tourStep();
  say("Touring every scene. Press T to stop.");
}

function tourStep() {
  const mode = neighbourMode(state.mode, 1);
  update({ ...state, mode, seed: randomSeed(), hue: 0 });
}

function stopTour() {
  window.clearInterval(tourTimer);
  tourTimer = 0;
  tourButton.setAttribute("aria-pressed", "false");
}

/** A scene picked by hand gets its full stay before the tour moves on. */
function restartTour() {
  if (tourTimer !== 0) {
    window.clearInterval(tourTimer);
    tourTimer = window.setInterval(tourStep, TOUR_MS);
  }
}

async function toggleFullscreen() {
  try {
    await (document.fullscreenElement ? document.exitFullscreen() : app.requestFullscreen());
  } catch {
    say("This browser would not change fullscreen.", true);
  }
}

// --- Sound -------------------------------------------------------------------

async function selectSound(source: SoundSource, track?: File) {
  try {
    await sound.select(source, track);
    const follows = (what: string) =>
      isPlaying ? `The picture follows ${what}.` : `Press Play and the picture follows ${what}.`;

    if (sound.source === source) {
      say(
        {
          off: "Sound off.",
          synth: "Synth on, voiced by the seed and the picture.",
          mic: `Listening. ${follows("the microphone")}`,
          track: `Playing ${track?.name ?? "your track"}. ${follows("the bass")}`
        }[source]
      );
    }
  } catch (error) {
    const refused = error instanceof DOMException && error.name === "NotAllowedError";
    say(refused ? "Microphone access was not allowed." : describe(error), true);
  }

  pulse = { bass: 0, level: 0 };
  document.querySelectorAll<HTMLButtonElement>("[data-sound]").forEach((button) => {
    button.setAttribute("aria-pressed", String(button.dataset.sound === sound.source));
  });
}

// --- MIDI --------------------------------------------------------------------

function offerMidi() {
  if (!("requestMIDIAccess" in navigator)) {
    return;
  }

  const button = element<HTMLButtonElement>("#midi-connect");
  const note = element("#midi-note");
  let connected = false;

  const midi = createMidi(
    {
      onKnobs(values) {
        const next = { ...state };

        for (const { key, min, max } of sliders) {
          const value = values[key];

          if (value !== undefined) {
            next[key] = Math.round(min + (max - min) * value);
          }
        }

        update(next);
      },
      onPaired: (target) => say(`That knob now sets ${target}.`),
      onNote(offset) {
        const count = SCENE_ORDER.length;
        selectMode(SCENE_ORDER[((offset % count) + count) % count]);
      },
      onInputs(names) {
        note.textContent =
          names.length > 0
            ? `${names.join(", ")}. The first four knobs you turn set the four sliders above.`
            : "No controller found yet. Plug one in and it will be picked up.";
      }
    },
    localStore()
  );

  button.addEventListener("click", async () => {
    if (connected) {
      midi.forget();
      say("Knobs reset. The next four you turn set the sliders.");
      return;
    }

    try {
      await midi.connect();
      connected = true;
      button.textContent = "Reset knobs";
    } catch {
      say("MIDI access was not allowed.", true);
    }
  });
  element("#midi").hidden = false;
}

// --- Saving ------------------------------------------------------------------

async function copyLink() {
  const url = link();

  try {
    await navigator.clipboard.writeText(url);
    say(isPlaying ? "Link copied." : "Link copied. It opens on this exact frame.");
  } catch {
    writeLink();
    say("The link could not be copied. It is in the address bar.", true);
  }
}

async function copyEmbed() {
  const script = new URL("starforge-field.js", document.baseURI).href;

  try {
    await navigator.clipboard.writeText(embedMarkup(script, linkParams()));
    say("Embed code copied. Paste it into any web page.");
  } catch {
    say("The embed code could not be copied.", true);
  }
}

async function exportImage() {
  if (exportButton.disabled) {
    return;
  }

  const { width, height } = exportFormat(formatSelect.value);
  // Fixed now: the picture keeps moving while a large still renders.
  const params = frameParams({ width, height });
  const look = currentLook();
  const name = `starforge-${MODES[state.mode].toLowerCase()}-${state.seed}-${width}x${height}.png`;
  exportButton.disabled = true;
  say(`Rendering ${width} × ${height}…`);

  try {
    // Let the message paint before any work that might hold this thread.
    await new Promise((resolve) => window.setTimeout(resolve, 20));
    const frame = await renderStill(params);
    save(await finishStill(frame, look), name);
    say(`Saved ${width} × ${height}.`);
  } catch (error) {
    say(`The image could not be saved: ${describe(error)}`, true);
  } finally {
    exportButton.disabled = false;
  }
}

async function renderStill(params: EngineParams): Promise<RenderedFrame> {
  if (pool) {
    try {
      const frame = await pool.render(params);
      // The pool reuses its buffer for the next frame.
      return { ...frame, pixels: frame.pixels.slice() };
    } catch {
      abandonPool();
    }
  }

  return renderWhole(engine, params);
}

/** Put a still through the same bloom and grade as the screen, then encode it. */
async function finishStill(frame: RenderedFrame, look: Look): Promise<Blob> {
  const target = document.createElement("canvas");
  const still = createRenderer(target);

  try {
    still.setOutputSize(frame.width, frame.height);
    still.draw(frame.pixels, frame.width, frame.height, look);
    // Must directly follow the draw: a WebGL canvas may be cleared once this
    // task ends, but `toBlob` captures its pixels before returning.
    return await new Promise<Blob>((resolve, reject) => {
      target.toBlob(
        (blob) => (blob ? resolve(blob) : reject(new Error("the browser returned no image."))),
        "image/png"
      );
    });
  } finally {
    still.destroy();
  }
}

function save(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = name;
  anchor.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

async function toggleRecording() {
  if (recording) {
    recording.stop();
    return;
  }

  try {
    recording = startRecording(canvas, sound.recordingTracks());
  } catch (error) {
    say(describe(error), true);
    return;
  }

  const label = recordButton.querySelector("[data-label]");
  const started = performance.now();
  const showTime = () => {
    if (label) {
      label.textContent = `Stop, ${Math.round((performance.now() - started) / 1000)} s`;
    }
  };
  const timer = window.setInterval(showTime, 500);
  const name = `starforge-${MODES[state.mode].toLowerCase()}-${state.seed}`;
  showTime();
  recordButton.setAttribute("aria-pressed", "true");
  setPlaying(true);
  say("Recording, for up to a minute. Press V to stop.");

  try {
    const { blob, extension } = await recording.done;
    save(blob, `${name}.${extension}`);
    say("Video saved.");
  } catch (error) {
    say(`The recording failed: ${describe(error)}`, true);
  } finally {
    window.clearInterval(timer);
    recording = null;
    recordButton.setAttribute("aria-pressed", "false");
    if (label) {
      label.textContent = "Record video";
    }
    fitCanvas();
  }
}

function keep() {
  const saved = vault.add(state, clock, pointer);
  syncVault();
  say(
    saved
      ? `${MODES[state.mode]} kept in the vault.`
      : "Kept for this visit only: this browser is blocking storage.",
    !saved
  );
}

function syncVault() {
  const list = element("#vault");
  const entries = vault.list();
  element("#vault-empty").hidden = entries.length > 0;
  list.replaceChildren(
    ...entries.map((entry) => {
      const name = `${MODES[entry.state.mode]}, seed ${entry.state.seed}`;
      const item = document.createElement("li");
      const open = document.createElement("button");
      open.type = "button";
      open.className = "open";
      open.title = name;
      open.setAttribute("aria-label", `Open ${name}`);
      const picture = document.createElement("canvas");
      drawThumbnail(picture, entry.state, entry.heldMs);
      open.append(picture);
      open.addEventListener("click", () => {
        remember();
        clock = entry.heldMs;
        pointer = { ...entry.pointer, down: false };
        update({ ...entry.state, quality: state.quality }, `${name}.`);
      });

      const remove = document.createElement("button");
      remove.type = "button";
      remove.className = "remove";
      remove.textContent = "×";
      remove.setAttribute("aria-label", `Remove ${name} from the vault`);
      remove.addEventListener("click", () => {
        vault.remove(entry.query);
        syncVault();
        element<HTMLButtonElement>("#keep").focus();
      });
      item.append(open, remove);
      return item;
    })
  );
}

// --- Input -------------------------------------------------------------------

function listen() {
  window.addEventListener("resize", fitCanvas, { passive: true });
  window.addEventListener("popstate", () => update(readLinkedState()));

  canvas.addEventListener("pointermove", (event) => steer(event));
  canvas.addEventListener("pointerdown", (event) => {
    canvas.setPointerCapture(event.pointerId);
    steer(event, true);
  });
  canvas.addEventListener("pointerup", (event) => steer(event, false));
  canvas.addEventListener("pointercancel", releasePointer);
  canvas.addEventListener("pointerleave", () => {
    if (!pointer.down) {
      releasePointer();
    }
  });

  for (const { key, input, min, max } of sliders) {
    input.addEventListener("input", () => {
      update({ ...state, [key]: boundedInteger(input.value, min, max, state[key]) });
    });
  }

  seedInput.addEventListener("change", applySeed);
  qualitySelect.addEventListener("change", () => {
    governor = new Governor();
    update({ ...state, quality: qualitySelect.value as QualityTier });
  });

  const clicks: Record<string, () => void> = {
    "#panel-toggle": () => togglePanel(),
    "#previous": () => selectMode(neighbourMode(state.mode, -1)),
    "#next": () => selectMode(neighbourMode(state.mode, 1)),
    "#playback": () => setPlaying(!isPlaying),
    "#shuffle": shuffle,
    "#undo": undo,
    "#tour": toggleTour,
    "#fullscreen": () => void toggleFullscreen(),
    "#export-png": () => void exportImage(),
    "#record": () => void toggleRecording(),
    "#copy-link": () => void copyLink(),
    "#copy-embed": () => void copyEmbed(),
    "#keep": keep
  };

  for (const [selector, action] of Object.entries(clicks)) {
    element(selector).addEventListener("click", action);
  }

  document.querySelectorAll<HTMLButtonElement>("[data-sound]").forEach((button) => {
    button.addEventListener("click", () => {
      const source = button.dataset.sound as SoundSource;

      if (source === "track") {
        trackInput.click();
      } else {
        void selectSound(source);
      }
    });
  });
  trackInput.addEventListener("change", () => {
    const file = trackInput.files?.[0];
    // Cleared so that choosing the same file again still counts as a change.
    trackInput.value = "";

    if (file) {
      void selectSound("track", file);
    }
  });

  // A mouse click leaves focus on the button, where the shortcuts would stay
  // suspended and Space would press it again. Keyboard activation (detail 0)
  // keeps focus where it is.
  app.addEventListener("click", (event) => {
    if (event.detail > 0 && event.target instanceof Element) {
      event.target.closest<HTMLButtonElement>("button")?.blur();
    }
  });

  document.addEventListener("fullscreenchange", () => {
    const full = document.fullscreenElement === app;
    element("#fullscreen-label").textContent = full ? "Exit" : "Fullscreen";
    fullscreenButton.setAttribute("aria-pressed", String(full));
    fitCanvas();
  });
  document.addEventListener("keydown", handleShortcut);

  reducedMotion.addEventListener("change", (event) => {
    if (event.matches) {
      setPlaying(false, "Paused, because your system now asks for reduced motion.");
    }
  });
}

/**
 * Map a pointer position to the engine's field units.
 *
 * A held frame only follows a drag. Otherwise reaching for a button would
 * change the picture you paused to save.
 */
function steer(event: PointerEvent, down = pointer.down) {
  const box = canvas.getBoundingClientRect();

  if (box.width === 0 || box.height === 0) {
    return;
  }

  const x = ((event.clientX - box.left) / box.width - 0.5) * 2 * (TILE_WIDTH / TILE_HEIGHT);
  const y = ((event.clientY - box.top) / box.height - 0.5) * 2;

  if (isPlaying) {
    pointer = { x, y, down };
    return;
  }

  if (event.buttons !== 0) {
    pointer = { ...heldPointer(x, y), down: false };
    paint();
  } else if (event.type === "pointerup") {
    writeLink();
  }
}

/** The pointer has gone: a moving picture drifts home, a held one stays put. */
function releasePointer() {
  if (isPlaying) {
    pointer = { x: 0, y: 0, down: false };
  }
}

function togglePanel(open = panel.hidden) {
  panel.hidden = !open;
  panelToggle.setAttribute("aria-expanded", String(open));
}

function handleShortcut(event: KeyboardEvent) {
  if (event.key === "Escape" && !panel.hidden && panel.contains(document.activeElement)) {
    togglePanel(false);
    panelToggle.focus();
    return;
  }

  if (
    event.metaKey ||
    event.ctrlKey ||
    event.altKey ||
    isInteractiveShortcutTarget(event.target) ||
    isInteractiveShortcutTarget(document.activeElement)
  ) {
    return;
  }

  const key = event.key.toLowerCase();
  const scene = "1234567890-=".indexOf(key);
  const actions: Record<string, () => void> = {
    " ": () => setPlaying(!isPlaying),
    "[": () => selectMode(neighbourMode(state.mode, -1)),
    "]": () => selectMode(neighbourMode(state.mode, 1)),
    p: () => togglePanel(),
    r: shuffle,
    z: undo,
    t: toggleTour,
    c: () => void copyLink(),
    e: () => void exportImage(),
    v: () => void toggleRecording(),
    s: keep,
    f: () => void toggleFullscreen(),
    m: () => void selectSound(sound.source === "off" ? "synth" : "off")
  };
  const action = scene >= 0 ? () => selectMode(scene) : actions[key];

  if (action && !event.repeat) {
    event.preventDefault();
    action();
  }
}

// --- Messages ----------------------------------------------------------------

function say(message: string, isError = false) {
  statusLine.textContent = message;
  statusLine.classList.toggle("is-error", isError);
  statusLine.classList.remove("is-quiet");
  window.clearTimeout(quietTimer);
  quietTimer = window.setTimeout(() => statusLine.classList.add("is-quiet"), isError ? 9000 : 4500);
}

function fail(message: string) {
  app.setAttribute("aria-busy", "false");
  app.classList.add("engine-failed");
  statusLine.textContent = message;
  statusLine.classList.add("is-error");
}

function describe(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}
