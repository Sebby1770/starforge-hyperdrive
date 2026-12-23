import { expect, serveSite, test } from "./site";

test.use({ serviceWorkers: "allow", expected: /Failed to load resource|net::ERR|WebSocket/ });

test("opens without a network after one visit", async ({ page }) => {
  const server = await serveSite();

  try {
    // Leftovers of an earlier release, and of another project on this origin.
    await page.goto(`${server.url}icon-192.png`);
    await page.evaluate(async () => {
      await caches.open("starforge-hyperdrive-old");
      await caches.open("someone-else");
    });

    await page.goto(server.url);
    await expect(page.locator("#app")).toHaveAttribute("aria-busy", "false");
    await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
    const names = await page.evaluate(() => caches.keys());
    expect(names).toContain("someone-else");
    expect(names.filter((name) => name.startsWith("starforge-hyperdrive-"))).toHaveLength(1);
    expect(names).not.toContain("starforge-hyperdrive-old");
  } finally {
    await server.stop();
  }

  await page.goto(`${server.url}?mode=galaxy&seed=4&t=6000`);
  await expect(page.locator("#app")).toHaveAttribute("aria-busy", "false");
  await expect(page.locator("#scene-name")).toHaveText("Galaxy");
  await expect(page.locator("#backend")).toContainText("×");
});
