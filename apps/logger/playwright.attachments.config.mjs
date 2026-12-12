import { defineConfig } from "@playwright/test";

// Serve the built browser packages without starting the Logger app.
export default defineConfig({
  testDir: "tests",
  testMatch: "attachments-gate.pw.mjs",
  outputDir: "../../.tmp/logger-attachments-gate-results",
  workers: 1,
  timeout: 480_000,
  use: { browserName: "chromium", baseURL: "http://127.0.0.1:8195" },
  webServer: {
    cwd: "../..",
    command: "node packages/sql/browser-tests/server.mjs",
    env: { PORT: "8195" },
    url: "http://127.0.0.1:8195/packages/sdk/esm/fs-sync.js",
    reuseExistingServer: false,
  },
});
