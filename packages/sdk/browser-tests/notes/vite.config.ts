import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

export default defineConfig({
  root: fileURLToPath(new URL(".", import.meta.url)),
  cacheDir: fileURLToPath(new URL("../../node_modules/.vite-notes", import.meta.url)),
  // Prebundling moves modules away from the WASM files that they load by relative URL.
  optimizeDeps: { exclude: ["@ofsdk/file-system", "@ofsdk/kv", "@ofsdk/sdk", "@ofsdk/sql"] },
  server: { fs: { allow: [fileURLToPath(new URL("../../../..", import.meta.url))] }, hmr: false },
  build: { target: "esnext" },
});
