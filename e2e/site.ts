/** Serves the built site to the tests, under a subpath as GitHub Pages does. */

import { expect, test as base, type Page } from "@playwright/test";
import { readFile } from "node:fs/promises";
import { createServer, type RequestListener } from "node:http";
import type { AddressInfo } from "node:net";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const DIST = fileURLToPath(new URL("../web/dist/", import.meta.url));
const BASE = "/starforge-hyperdrive/";
const TYPES: Record<string, string> = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".wasm": "application/wasm",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".webmanifest": "application/manifest+json"
};

export type Server = { url: string; stop(): Promise<void> };

export async function serve(listener: RequestListener): Promise<Server> {
  const server = createServer(listener);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));

  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
    async stop() {
      server.closeAllConnections();
      await new Promise((resolve) => server.close(resolve));
    }
  };
}

export async function serveSite(): Promise<Server> {
  const server = await serve(async (request, response) => {
    const path = decodeURIComponent(new URL(request.url ?? "/", "http://site").pathname);
    const name = path === BASE ? "index.html" : normalize(path.replace(BASE, ""));

    try {
      const body = await readFile(join(DIST, name));
      response.writeHead(200, {
        "content-type": TYPES[extname(name)] ?? "application/octet-stream",
        "access-control-allow-origin": "*",
        "cache-control": "max-age=600"
      });
      response.end(body);
    } catch {
      response.writeHead(404).end();
    }
  });

  return { ...server, url: server.url + BASE };
}

type Fixtures = {
  /** Console errors the test expects to cause. */
  expected: RegExp | null;
  /** Put a page of HTML on another origin and return its address. */
  guest: (html: string, headers?: Record<string, string>) => Promise<string>;
};

export const test = base.extend<Fixtures, { site: string }>({
  site: [
    async ({}, use) => {
      const server = await serveSite();
      await use(server.url);
      await server.stop();
    },
    { scope: "worker" }
  ],
  expected: [null, { option: true }],
  page: async ({ page, expected }, use) => {
    const problems: string[] = [];
    page.on("pageerror", (error) => problems.push(String(error)));
    page.on("console", (message) => {
      if (message.type() === "error") {
        problems.push(message.text());
      }
    });
    await use(page);
    expect(problems.filter((problem) => !expected?.test(problem))).toEqual([]);
  },
  guest: async ({}, use) => {
    const servers: Server[] = [];
    await use(async (html, headers = {}) => {
      const server = await serve((_request, response) => {
        response.writeHead(200, { "content-type": "text/html", ...headers });
        response.end(`<!doctype html><link rel="icon" href="data:,">${html}`);
      });
      servers.push(server);
      return server.url;
    });
    await Promise.all(servers.map((server) => server.stop()));
  }
});

export { expect };

/** Darkest and brightest of a grid of samples, each 0 to 255. */
export async function contrast(page: Page, png: Buffer) {
  return page.evaluate(async (data) => {
    const bytes = Uint8Array.from(atob(data), (letter) => letter.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const canvas = new OffscreenCanvas(96, 60);
    const context = canvas.getContext("2d");
    context?.drawImage(bitmap, 0, 0, 96, 60);
    const { data: pixels } = context?.getImageData(0, 0, 96, 60) ?? { data: [] };
    let darkest = 255;
    let brightest = 0;

    for (let at = 0; at < pixels.length; at += 4) {
      const light = Math.max(pixels[at], pixels[at + 1], pixels[at + 2]);
      darkest = Math.min(darkest, light);
      brightest = Math.max(brightest, light);
    }

    return { darkest, brightest };
  }, png.toString("base64"));
}
