import { describe, expect, it } from "vitest";
import { DEFAULT_STATE } from "../instrument-state";
import { pickVideoType, videoExtension } from "../recorder";
import { fadeWeight } from "../renderer";
import { createFollower, measureSpectrum, scaleForSeed } from "../sound";
import { VAULT_LIMIT, createVault } from "../vault";

describe("measureSpectrum", () => {
  it("separates bass from the overall level", () => {
    const bins = new Uint8Array(512);
    bins.fill(255, 0, 3);
    const { bass, level } = measureSpectrum(bins, 48_000);
    expect(bass).toBeCloseTo(1, 5);
    expect(level).toBeLessThan(0.01);
  });

  it("reads silence, and an empty spectrum, as zero", () => {
    expect(measureSpectrum(new Uint8Array(512), 48_000)).toEqual({ bass: 0, level: 0 });
    expect(measureSpectrum(new Uint8Array(0), 48_000)).toEqual({ bass: 0, level: 0 });
  });
});

describe("createFollower", () => {
  it("jumps on a hit and lets go gradually", () => {
    const follow = createFollower();
    expect(follow(0.6)).toBe(1);
    const after = follow(0);
    expect(after).toBeLessThan(1);
    expect(after).toBeGreaterThan(0.8);
  });

  it("does not amplify near-silence into a beat", () => {
    const follow = createFollower();
    expect(follow(0.004)).toBeLessThan(0.01);
  });

  it("uses the full range for quiet music too", () => {
    const follow = createFollower();
    follow(0.9);
    for (let i = 0; i < 1500; i += 1) follow(0.15);
    expect(follow(0.15)).toBeGreaterThan(0.9);
  });
});

describe("scaleForSeed", () => {
  it("is deterministic, ascending, and low", () => {
    for (const seed of [0, 1, 1770, 4_294_967_295]) {
      const scale = scaleForSeed(seed);
      expect(scale).toEqual(scaleForSeed(seed));
      expect([...scale].sort((a, b) => a - b)).toEqual(scale);
      expect(scale[0]).toBeGreaterThanOrEqual(55);
      expect(scale[4]).toBeLessThan(220);
    }
  });
});

describe("recorder formats", () => {
  it("prefers MP4 and falls back to WebM", () => {
    expect(videoExtension(pickVideoType(() => true)!)).toBe("mp4");
    expect(videoExtension(pickVideoType((type) => type.includes("webm"))!)).toBe("webm");
    expect(pickVideoType(() => false)).toBeNull();
  });
});

describe("fadeWeight", () => {
  it("runs from 0 to 1 and is already done when there is no fade", () => {
    expect(fadeWeight(0, 700)).toBe(0);
    expect(fadeWeight(350, 700)).toBeCloseTo(0.5, 5);
    expect(fadeWeight(9000, 700)).toBe(1);
    expect(fadeWeight(Infinity, 700)).toBe(1);
    expect(fadeWeight(0, 0)).toBe(1);
  });
});

describe("vault", () => {
  function memoryStore(initial: string | null = null) {
    let value = initial;
    return { getItem: () => value, setItem: (_: string, next: string) => void (value = next) };
  }

  it("brings compositions back after a reload, newest first", () => {
    const store = memoryStore();
    createVault(store).add({ ...DEFAULT_STATE, mode: 13, glow: 80 }, 1234.6);
    createVault(store).add({ ...DEFAULT_STATE, mode: 17 }, 0);
    const [newest, older] = createVault(store).list();
    expect(newest.state.mode).toBe(17);
    expect(older).toMatchObject({ heldMs: 1235, state: { mode: 13, glow: 80 } });
  });

  it("keeps one copy of a repeat and caps the total", () => {
    const vault = createVault(memoryStore());
    vault.add(DEFAULT_STATE, 5);
    vault.add(DEFAULT_STATE, 5);
    expect(vault.list()).toHaveLength(1);
    for (let seed = 0; seed < 40; seed += 1) vault.add({ ...DEFAULT_STATE, seed }, 0);
    expect(vault.list()).toHaveLength(VAULT_LIMIT);
    expect(vault.list()[0].state.seed).toBe(39);
  });

  it("removes the entry it was asked to", () => {
    const vault = createVault(memoryStore());
    vault.add({ ...DEFAULT_STATE, seed: 1 }, 0);
    vault.add({ ...DEFAULT_STATE, seed: 2 }, 0);
    vault.remove(vault.list()[0].query);
    expect(vault.list().map((entry) => entry.state.seed)).toEqual([1]);
  });

  it("survives corrupt, hostile or blocked storage", () => {
    expect(createVault(memoryStore("{nope")).list()).toEqual([]);
    expect(createVault(memoryStore('{"a":1}')).list()).toEqual([]);
    expect(createVault(memoryStore('[1,null,"mode=solar&seed=-9"]')).list()[0].state.seed).toBe(0);

    const blocked = {
      getItem: () => null,
      setItem: () => {
        throw new Error("quota");
      }
    };
    const vault = createVault(blocked);
    expect(vault.add(DEFAULT_STATE, 0)).toBe(false);
    expect(vault.list()).toHaveLength(1);
    expect(createVault(null).add(DEFAULT_STATE, 0)).toBe(false);
  });
});
