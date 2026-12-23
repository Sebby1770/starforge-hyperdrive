import { afterEach, describe, expect, it, vi } from "vitest";
import source from "../../service-worker.js?raw";

const SCOPE = "https://example.test/starforge/";

/** The installed worker, asked for things while the network behaves as told. */
function installed(network: () => Promise<Response>) {
  const listeners = new Map<string, (event: unknown) => void>();
  const worker = source.replace('["__FILES__"]', '["index.html", "assets/app.js"]');
  new Function("self", "caches", "fetch", worker)(
    {
      registration: { scope: SCOPE },
      addEventListener: (type: string, listener: () => void) => listeners.set(type, listener)
    },
    { match: async (name: string) => new Response(`saved ${name}`) },
    network
  );

  return (path: string, { method = "GET", mode = "navigate" } = {}) => {
    let answer: Promise<Response> | null = null;
    listeners.get("fetch")?.({
      request: { url: new URL(path, SCOPE).href, method, mode },
      respondWith: (response: Promise<Response>) => (answer = response)
    });
    return (answer as Promise<Response> | null)?.then((response) => response.text()) ?? null;
  };
}

afterEach(() => vi.useRealTimers());

describe("service worker", () => {
  it("opens the newest page while the site answers", async () => {
    const open = installed(async () => new Response("fresh"));
    expect(await open("")).toBe("fresh");
    expect(await open("?mode=titan&t=5")).toBe("fresh");
  });

  it("opens the saved page when the network fails or the site is broken", async () => {
    const offline = installed(() => Promise.reject(new TypeError("offline")));
    expect(await offline("?mode=titan")).toBe("saved index.html");
    const broken = installed(async () => new Response("sorry", { status: 503 }));
    expect(await broken("")).toBe("saved index.html");
  });

  it("does not wait long for a poor connection", async () => {
    vi.useFakeTimers();
    const opened = installed(() => new Promise(() => undefined))("");
    await vi.advanceTimersByTimeAsync(3000);
    expect(await opened).toBe("saved index.html");
  });

  it("takes the build's own files from the cache", async () => {
    const open = installed(() => Promise.reject(new TypeError("offline")));
    expect(await open("assets/app.js", { mode: "cors" })).toBe("saved assets/app.js");
  });

  it("stays out of everything else", () => {
    const open = installed(async () => new Response("fresh"));
    expect(open("starforge-field.js", { mode: "cors" })).toBeNull();
    expect(open("../another-project/")).toBeNull();
    expect(open("", { method: "POST" })).toBeNull();
  });
});
