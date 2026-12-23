// Writes web/dist/sw.js: the service worker, told which files this build needs.

import { createHash } from "node:crypto";
import { readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const web = fileURLToPath(new URL("../web/", import.meta.url));
const dist = join(web, "dist");

/** Served for other sites, link previews and installers, not for the page. */
const NOT_NEEDED = new Set(["og.jpg", "icon-512.png", "starforge-field.js", "sw.js"]);

const files = (await readdir(dist, { recursive: true, withFileTypes: true }))
  .filter((entry) => entry.isFile())
  .map((entry) => join(entry.parentPath, entry.name).slice(dist.length + 1).replaceAll("\\", "/"))
  .filter((name) => !NOT_NEEDED.has(name))
  .sort();

for (const needed of ["index.html", "manifest.webmanifest"]) {
  if (!files.includes(needed)) {
    throw new Error(`The build has no ${needed}, so the page would not work offline.`);
  }
}

const source = await readFile(join(web, "service-worker.js"), "utf8");
const digest = createHash("sha256").update(source);

for (const name of files) {
  digest.update(name).update(await readFile(join(dist, name)));
}

const worker = source
  .replace('"__VERSION__"', JSON.stringify(digest.digest("hex").slice(0, 12)))
  .replace('["__FILES__"]', JSON.stringify(files, null, 2));

if (worker.includes("__")) {
  throw new Error("web/service-worker.js no longer has the placeholders this script fills in.");
}

await writeFile(join(dist, "sw.js"), worker);
console.log(`Wrote sw.js, which keeps ${files.length} files for offline use.`);
