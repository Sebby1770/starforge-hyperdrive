import { contrast, expect, test } from "./site";
import type { Page } from "@playwright/test";
import { readFile } from "node:fs/promises";

async function open(page: Page, url: string) {
  await page.goto(url);
  await expect(page.locator("#app")).toHaveAttribute("aria-busy", "false");
}

/** Save the picture as a visitor would, and read the file. */
async function saveImage(page: Page): Promise<Buffer> {
  const [download] = await Promise.all([page.waitForEvent("download"), page.keyboard.press("e")]);
  return readFile(await download.path());
}

const parameter = (page: Page, name: string) => new URL(page.url()).searchParams.get(name);

test("opens on a moving black hole", async ({ page, site }) => {
  await open(page, site);
  await expect(page.locator("#scene-name")).toHaveText("Singularity");
  await expect(page.locator("#fps")).toHaveText(/^\d+$/);

  const canvas = page.locator("#starfield");
  const before = await canvas.screenshot();
  const { darkest, brightest } = await contrast(page, before);
  expect(darkest).toBeLessThan(30);
  expect(brightest).toBeGreaterThan(200);
  expect(before.equals(await canvas.screenshot())).toBe(false);
});

test("shows the scene, settings and moment a link asks for", async ({ page, site }) => {
  await open(page, `${site}?mode=titan&seed=12&hue=40&glow=80&t=2500`);
  await expect(page.locator("#scene-name")).toHaveText("Titan");
  await expect(page.locator("#seed")).toHaveValue("12");
  await expect(page.locator("#hue")).toHaveValue("40");
  await expect(page.locator("#playback-label")).toHaveText("Play");
  expect(parameter(page, "t")).toBe("2500");
});

test.describe("without the SIMD engine", () => {
  test.use({ expected: /Failed to load|simd.*(blocked|failed|access)/i });

  test("falls back to the other one, which saves the same file", async ({ page, site }) => {
    const link = `${site}?mode=supernova&seed=3&t=9000`;
    await open(page, link);
    await expect(page.locator("#backend")).toContainText("SIMD");
    const fast = await saveImage(page);

    await page.route("**/*_simd*.wasm", (route) => route.abort());
    await open(page, link);
    await expect(page.locator("#backend")).not.toContainText("SIMD");
    expect(fast.equals(await saveImage(page))).toBe(true);
  });
});

test("keeps the address in step with the controls, and undoes", async ({ page, site }) => {
  await open(page, `${site}?mode=aurora&seed=5`);
  await page.keyboard.press("]");
  await expect(page.locator("#scene-name")).toHaveText("Solar");
  expect(parameter(page, "mode")).toBe("solar");

  await page.keyboard.press("z");
  await expect(page.locator("#scene-name")).toHaveText("Aurora");

  await page.keyboard.press("p");
  if (await page.locator("#panel").isHidden()) {
    await page.keyboard.press("p");
  }
  await page.locator("#hue").fill("120");
  expect(parameter(page, "hue")).toBe("120");
  await page.locator("#hue").blur();

  await page.keyboard.press("Space");
  await expect(page.locator("#playback-label")).toHaveText("Play");
  expect(Number(parameter(page, "t"))).toBeGreaterThan(0);
});

test("saves an image at the size chosen", async ({ page, site }) => {
  await open(page, `${site}?mode=julia&t=3000`);
  await page.locator("#format").selectOption("4k");
  await page.locator("#format").blur();
  const png = await saveImage(page);
  // Width and height sit in the first chunk of every PNG.
  expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([3840, 2160]);
  expect((await contrast(page, png)).brightest).toBeGreaterThan(100);
});

test("bends a held picture towards a drag, the right way up", async ({ page, site }) => {
  await open(page, `${site}?mode=vortex&t=3000`);
  await page.locator("#panel").evaluate((panel) => (panel.hidden = true));
  const { width, height } = page.viewportSize() ?? { width: 0, height: 0 };
  await page.mouse.move(width * 0.5, height * 0.4);
  await page.mouse.down();
  await page.mouse.move(width * 0.7, height * 0.3, { steps: 4 });
  await page.mouse.up();
  expect(Number(parameter(page, "x"))).toBeGreaterThan(0.2);
  expect(Number(parameter(page, "y"))).toBeLessThan(-0.2);
});

test("fits a phone", async ({ page, site }) => {
  await page.setViewportSize({ width: 375, height: 667 });
  await open(page, site);
  await expect(page.locator("#panel")).toBeHidden();
  expect(await page.evaluate("document.documentElement.scrollWidth")).toBeLessThanOrEqual(375);
  await expect(page.locator("#playback")).toBeInViewport({ ratio: 1 });

  await page.locator("#panel-toggle").click();
  const panel = (await page.locator("#panel").boundingBox()) ?? { x: -1, y: -1, width: 0, height: 0 };
  expect(panel.x).toBeGreaterThanOrEqual(0);
  expect(panel.x + panel.width).toBeLessThanOrEqual(375);
  expect(panel.y + panel.height).toBeLessThanOrEqual(667);

  await page.locator("#copy-embed").scrollIntoViewIfNeeded();
  await expect(page.locator("#copy-embed")).toBeInViewport({ ratio: 1 });
});

test("copies markup that draws the same scene elsewhere", async ({ page, site, guest }) => {
  await page.addInitScript(() => {
    const clipboard = { writeText: async (text: string) => void Object.assign(window, { copied: text }) };
    Object.defineProperty(navigator, "clipboard", { value: clipboard });
  });
  await open(page, `${site}?mode=horizon&seed=77&t=4000`);
  await page.locator("#copy-embed").evaluate((button: HTMLButtonElement) => button.click());
  await expect(page.locator("#status")).toContainText("Embed code copied");
  const markup = String(await page.evaluate("window.copied"));
  expect(markup).toContain('mode="horizon"');

  await page.goto(await guest(markup));
  await expect(page.locator("starforge-field canvas")).toBeVisible();
  await page.waitForTimeout(900);
  const field = await page.locator("starforge-field").screenshot();
  expect((await contrast(page, field)).brightest).toBeGreaterThan(120);
});

test("plays from a MIDI controller", async ({ page, site }) => {
  await page.addInitScript(() => {
    const input = { name: "Test Pads", state: "connected", onmidimessage: null };
    Object.assign(window, { pads: input });
    Object.assign(navigator, {
      requestMIDIAccess: async () => ({ inputs: new Map([["pads", input]]), onstatechange: null })
    });
  });
  const send = (...bytes: number[]) =>
    page.evaluate((data) => (window as any).pads.onmidimessage({ data: Uint8Array.from(data) }), bytes);

  await open(page, `${site}?mode=aurora`);
  await page.locator("#midi-connect").evaluate((button: HTMLButtonElement) => button.click());
  await expect(page.locator("#midi-note")).toContainText("Test Pads");

  await send(0xb0, 21, 127);
  await expect(page.locator("#intensity")).toHaveValue("135");
  await send(0xb0, 22, 0);
  await expect(page.locator("#speed")).toHaveValue("0");
  await send(0x90, 37, 100);
  await expect(page.locator("#scene-name")).toHaveText("Hyperdrive");
});
