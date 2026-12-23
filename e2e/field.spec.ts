import { contrast, expect, test } from "./site";
import type { Page } from "@playwright/test";

const COUNT_LOADS = `<script>
  window.loads = 0;
  document.addEventListener("load", (event) => {
    if (event.target.localName === "starforge-field") window.loads += 1;
  }, true);
</script>`;

function embed(site: string, body: string) {
  return `${COUNT_LOADS}<script type="module" src="${site}starforge-field.js"></script>${body}`;
}

async function drawn(page: Page, count = 1) {
  await expect.poll(() => page.evaluate("window.loads")).toBe(count);
}

/** Whether the field looks different a moment later. */
async function moves(page: Page) {
  const field = page.locator("starforge-field").first();
  const before = await field.screenshot();
  await page.waitForTimeout(400);
  return !before.equals(await field.screenshot());
}

test("draws behind the content of a page on another origin", async ({ page, site, guest }) => {
  const field = `<starforge-field mode="titan" seed="12" t="6000" style="height: 360px"><h1>Hello</h1></starforge-field>`;
  await page.goto(await guest(embed(site, field)));
  await drawn(page);

  const { darkest, brightest } = await contrast(page, await page.locator("starforge-field").screenshot());
  expect(darkest).toBeLessThan(30);
  expect(brightest).toBeGreaterThan(180);
  await expect(page.getByRole("heading", { name: "Hello" })).toBeVisible();
  expect(await moves(page)).toBe(false);
});

test("plays, pauses and changes scene", async ({ page, site, guest }) => {
  await page.goto(await guest(embed(site, `<starforge-field mode="hyperdrive"></starforge-field>`)));
  await drawn(page);
  expect(await moves(page)).toBe(true);

  await page.evaluate("document.querySelector('starforge-field').pause()");
  await page.waitForTimeout(200);
  expect(await moves(page)).toBe(false);

  const before = await page.locator("starforge-field").screenshot();
  await page.evaluate("document.querySelector('starforge-field').setAttribute('mode', 'aurora')");
  await page.waitForTimeout(1200);
  expect(before.equals(await page.locator("starforge-field").screenshot())).toBe(false);

  await page.evaluate("document.querySelector('starforge-field').play()");
  expect(await moves(page)).toBe(true);
});

test("does nothing until it is scrolled to, and stops when it is left", async ({ page, site, guest }) => {
  const body = `<div style="height: 4000px"></div><starforge-field mode="galaxy"></starforge-field>`;
  await page.goto(await guest(embed(site, body)));
  await page.waitForTimeout(600);
  expect(page.workers()).toHaveLength(0);

  await page.locator("starforge-field").scrollIntoViewIfNeeded();
  await drawn(page);

  // Count the frames it asks for once it is out of sight again.
  await page.evaluate("scrollTo(0, 0)");
  await page.waitForTimeout(300);
  const frames = await page.evaluate(async () => {
    const ask = window.requestAnimationFrame.bind(window);
    let count = 0;
    window.requestAnimationFrame = (callback) => ((count += 1), ask(callback));
    await new Promise((resolve) => setTimeout(resolve, 300));
    return count;
  });
  expect(frames).toBe(0);
});

test("holds a still for people who ask for reduced motion", async ({ page, site, guest }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(await guest(embed(site, `<starforge-field mode="solar"></starforge-field>`)));
  await drawn(page);
  expect(await page.evaluate("document.querySelector('starforge-field').paused")).toBe(true);
  expect(await moves(page)).toBe(false);

  await page.evaluate("document.querySelector('starforge-field').play()");
  expect(await moves(page)).toBe(true);
});

test("shares one engine, and survives being moved", async ({ page, site, guest }) => {
  const body = `<starforge-field mode="tide"></starforge-field><starforge-field mode="forge"></starforge-field>`;
  await page.goto(await guest(embed(site, body)));
  await drawn(page, 2);
  expect(page.workers().length).toBeLessThanOrEqual(4);

  await page.evaluate("document.body.append(document.querySelector('starforge-field'))");
  await expect
    .poll(() => page.evaluate("document.querySelectorAll('starforge-field')[1].shadowRoot.querySelectorAll('canvas').length"))
    .toBe(1);
  await page.waitForTimeout(300);
  const { brightest } = await contrast(page, await page.locator("starforge-field").nth(1).screenshot());
  expect(brightest).toBeGreaterThan(40);
});

test("follows the pointer only when asked to", async ({ page, site, guest }) => {
  const at = `style="height: 300px" speed="0"`;
  const body = `<starforge-field mode="vortex" ${at}></starforge-field><starforge-field mode="vortex" interactive ${at}></starforge-field>`;
  await page.goto(await guest(embed(site, body)));
  await drawn(page, 2);
  await page.waitForTimeout(900);

  for (const [index, follows] of [false, true].entries()) {
    const field = page.locator("starforge-field").nth(index);
    await page.mouse.move(0, 0);
    await page.waitForTimeout(200);
    const before = await field.screenshot();
    await field.hover({ position: { x: 200, y: 80 } });
    await page.waitForTimeout(200);
    expect(before.equals(await field.screenshot())).toBe(!follows);
  }
});

test.describe("under a strict security policy", () => {
  test.use({ expected: /Content.Security.Policy/ });

  test("draws without workers where a page forbids them", async ({ page, site, guest }) => {
    // What the README tells a site to allow, and nothing else.
    const policy = [
      "default-src 'none'",
      `script-src 'unsafe-inline' 'wasm-unsafe-eval' ${new URL(site).origin}`,
      "connect-src data:",
      "style-src 'unsafe-inline'"
    ].join("; ");
    const html = embed(site, `<starforge-field mode="prism" t="4000"></starforge-field>`);
    await page.goto(await guest(html, { "content-security-policy": policy }));
    await drawn(page);
    expect(page.workers()).toHaveLength(0);
  });
});
