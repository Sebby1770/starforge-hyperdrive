import { defineConfig } from "vite";

/** Builds `starforge-field.js` into the site, beside the instrument. */
export default defineConfig({
  build: {
    target: "es2022",
    emptyOutDir: false,
    copyPublicDir: false,
    rollupOptions: {
      input: "src/field.ts",
      output: { entryFileNames: "starforge-field.js" }
    }
  }
});
