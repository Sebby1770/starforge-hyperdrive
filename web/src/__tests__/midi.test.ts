import { afterEach, describe, expect, it, vi } from "vitest";
import { createMidi, type KnobValues } from "../midi";

type Input = { name: string; state: string; onmidimessage: ((event: unknown) => void) | null };

/** A controller on a desk, and everything the instrument heard from it. */
async function desk(store = new Map<string, string>()) {
  const inputs = new Map<string, Input>();
  const access = { inputs, onstatechange: null as (() => void) | null };
  const plug = (name: string, state = "connected") => {
    inputs.set(name, { name, state, onmidimessage: null });
    access.onstatechange?.();
  };
  plug("Desk");
  vi.stubGlobal("navigator", { requestMIDIAccess: async () => access });

  const heard = {
    knobs: [] as KnobValues[],
    paired: [] as string[],
    notes: [] as number[],
    inputs: [] as string[][]
  };
  const frames: Array<() => void> = [];
  const midi = createMidi(
    {
      onKnobs: (values) => heard.knobs.push(values),
      onPaired: (target) => heard.paired.push(target),
      onNote: (offset) => heard.notes.push(offset),
      onInputs: (names) => heard.inputs.push(names)
    },
    {
      getItem: (key) => store.get(key) ?? null,
      setItem: (key, value) => void store.set(key, value)
    },
    (flush) => void frames.push(flush)
  );
  await midi.connect();

  return {
    midi,
    heard,
    plug,
    store,
    send: (bytes: number[], from = "Desk") =>
      inputs.get(from)?.onmidimessage?.({ data: Uint8Array.from(bytes) }),
    nextFrame: () => frames.splice(0).forEach((flush) => flush())
  };
}

afterEach(() => vi.unstubAllGlobals());

describe("createMidi", () => {
  it("hands the sliders to the first four knobs turned, and ignores a fifth", async () => {
    const { heard, send } = await desk();
    [21, 22, 74, 7, 50].forEach((number) => send([0xb0, number, 64]));
    expect(heard.paired).toEqual(["intensity", "speed", "hue", "glow"]);
  });

  it("reports only where each knob ended up, once a frame", async () => {
    const { heard, send, nextFrame } = await desk();
    send([0xb0, 21, 10]);
    send([0xb0, 21, 127]);
    send([0xb0, 22, 0]);
    expect(heard.knobs).toEqual([]);
    nextFrame();
    expect(heard.knobs).toEqual([{ intensity: 1, speed: 0 }]);
    nextFrame();
    expect(heard.knobs).toHaveLength(1);
  });

  it("does not take housekeeping messages for knobs", async () => {
    const { heard, send } = await desk();
    [0, 32, 98, 99, 100, 101, 120, 121, 123, 127].forEach((number) => send([0xb0, number, 1]));
    send([0xf8]);
    send([0xe0, 0, 64]);
    expect(heard.paired).toEqual([]);
  });

  it("tells knobs on different channels apart", async () => {
    const { heard, send } = await desk();
    send([0xb0, 21, 1]);
    send([0xb1, 21, 1]);
    expect(heard.paired).toEqual(["intensity", "speed"]);
  });

  it("remembers the pairing until told to forget it", async () => {
    const first = await desk();
    first.send([0xb0, 30, 1]);

    const second = await desk(first.store);
    second.send([0xb0, 40, 1]);
    second.send([0xb0, 30, 1]);
    expect(second.heard.paired).toEqual(["speed"]);

    second.midi.forget();
    second.send([0xb0, 40, 1]);
    expect(second.heard.paired).toEqual(["speed", "intensity"]);
  });

  it("starts afresh when the saved pairing is unreadable", async () => {
    const { heard, send } = await desk(new Map([["starforge.midi.v1", "{not json"]]));
    send([0xb0, 40, 1]);
    expect(heard.paired).toEqual(["intensity"]);
  });

  it("counts notes from the lowest pad and skips releases", async () => {
    const { heard, send } = await desk();
    send([0x90, 36, 100]);
    send([0x95, 40, 1]);
    send([0x90, 35, 90]);
    send([0x90, 36, 0]);
    send([0x80, 36, 64]);
    expect(heard.notes).toEqual([0, 4, -1]);
  });

  it("hears a controller plugged in later, and notices one that leaves", async () => {
    const { heard, plug, send } = await desk();
    plug("Pads");
    send([0x90, 37, 100], "Pads");
    expect(heard.notes).toEqual([1]);
    plug("Pads", "disconnected");
    expect(heard.inputs).toEqual([["Desk"], ["Desk", "Pads"], ["Desk"]]);
  });
});
