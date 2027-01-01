import { fileURLToPath } from "node:url";
import { sveltekit } from "@sveltejs/kit/vite";
import { playwright } from "@vitest/browser-playwright";
import { defineConfig } from "vitest/config";

const source = (path: string) => fileURLToPath(new URL(path, import.meta.url));
export default defineConfig({
  cacheDir: ".svelte-kit/vitest-cache",
  plugins: [sveltekit()],
  optimizeDeps: {
    // Loaded on demand. Without this, Vite finds them late and reloads a running test.
    include: ["@zxcvbn-ts/core", "@zxcvbn-ts/language-common", "@zxcvbn-ts/language-en"],
  },
  server: {
    fs: {
      allow: [
        source("../../"),
        fileURLToPath(new URL(".", import.meta.resolve("@ofsdk/sql/package.json"))),
      ],
    },
  },

  resolve: {
    conditions: ["browser"],
    alias: [
      { find: "$lib", replacement: source("./src/lib") },
      // Each test creates or unlocks vaults, and the production cost dominates the run time.
      { find: /^\.\/kdf\.ts$/, replacement: source("./src/test/kdf.ts") },
    ],
  },
  test: {
    include: ["src/**/*.test.ts"],
    setupFiles: ["./src/test-setup.ts"],
    // Tests run on real browser storage, where one of them can take over 30 seconds on a slow machine.
    testTimeout: 90_000,
    hookTimeout: 90_000,
    browser: {
      enabled: true,
      provider: playwright(),
      instances: [{ browser: "chromium" }],
      headless: true,
    },
  },
});
