import { defineConfig, devices } from "@playwright/test";

/** Tests the built site in `web/dist`. Run `npm run build` in `web` first. */
export default defineConfig({
  testDir: ".",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  retries: process.env.CI ? 1 : 0,
  // Each page renders on several threads already.
  workers: process.env.CI ? 1 : 3,
  reporter: process.env.CI ? [["github"], ["html", { open: "never" }]] : "list",
  use: {
    actionTimeout: 5_000,
    trace: "retain-on-failure",
    // Only the offline test wants one; elsewhere it would hide requests.
    serviceWorkers: "block"
  },
  projects: [
    {
      name: "chromium",
      use: {
        ...devices["Desktop Chrome"],
        // Nothing here should be heard, and CI machines have no GPU.
        launchOptions: { args: ["--mute-audio", "--enable-unsafe-swiftshader"] }
      }
    },
    { name: "firefox", use: devices["Desktop Firefox"] },
    { name: "webkit", use: devices["Desktop Safari"] }
  ]
});
