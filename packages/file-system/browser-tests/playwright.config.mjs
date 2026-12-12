// biome-ignore lint/correctness/noUndeclaredDependencies: Playwright is declared at the workspace root.
import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: ".",
  testMatch: "*.pw.mjs",
  outputDir: "../../../.tmp/file-system-browser-results",
  use: { baseURL: "http://127.0.0.1:8196", browserName: "chromium" },
  webServer: {
    cwd: "../../..",
    command: "node packages/sql/browser-tests/server.mjs",
    env: { PORT: "8196" },
    url: "http://127.0.0.1:8196/packages/file-system/esm/index.js",
  },
});
