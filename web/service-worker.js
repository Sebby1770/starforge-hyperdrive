/**
 * Keeps the instrument working without a network.
 *
 * `scripts/write-service-worker.mjs` fills in the two lines below after every
 * build and saves the result as `sw.js`, so each release gets its own cache.
 */

const VERSION = "__VERSION__";
const FILES = ["__FILES__"];

// Other projects may share this origin, so only touch caches with our name.
const PREFIX = "starforge-hyperdrive-";
const CACHE = PREFIX + VERSION;

/** Longest to wait on a poor connection before opening the saved page. */
const PATIENCE_MS = 3000;

self.addEventListener("install", (event) => {
  event.waitUntil(save().then(() => self.skipWaiting()));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(dropOldReleases().then(() => self.clients.claim()));
});

self.addEventListener("fetch", (event) => {
  const { method, mode, url } = event.request;
  const path = url.split(/[?#]/, 1)[0];

  if (method !== "GET" || !path.startsWith(self.registration.scope)) {
    return;
  }

  const name = path.slice(self.registration.scope.length) || "index.html";

  if (mode === "navigate" && name === "index.html") {
    event.respondWith(page(event.request));
  } else if (FILES.includes(name)) {
    event.respondWith(file(event.request, name));
  }
});

async function save() {
  const cache = await caches.open(CACHE);
  // Past the browser's own cache, which may still hold the last release.
  await cache.addAll(FILES.map((name) => new Request(name, { cache: "reload" })));
}

async function dropOldReleases() {
  const names = await caches.keys();
  const old = names.filter((name) => name.startsWith(PREFIX) && name !== CACHE);
  await Promise.all(old.map((name) => caches.delete(name)));
}

/** The newest page if the site sends it in time, otherwise the saved one. */
async function page(request) {
  const saved = await caches.match("index.html", { cacheName: CACHE });
  const fresh = fetch(request);

  if (!saved) {
    return fresh;
  }

  return Promise.race([
    fresh.then(
      (response) => (response.ok ? response : saved),
      () => saved
    ),
    new Promise((resolve) => setTimeout(resolve, PATIENCE_MS, saved))
  ]);
}

async function file(request, name) {
  return (await caches.match(name, { cacheName: CACHE })) ?? fetch(request);
}
