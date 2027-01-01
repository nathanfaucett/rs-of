import { defineConfig } from "@playwright/test";

const url = "http://127.0.0.1:4173";

export default defineConfig({
  testDir: "tests",
  testMatch: ["offline.spec.ts", "reminders.spec.ts", "mixed-templates.spec.ts", "fields.spec.ts"],
  outputDir: "../../.tmp/logger-offline-results",
  use: { baseURL: url, browserName: "chromium" },
  webServer: {
    command: "node ../pages/tests/server.mjs",
    env: { PORT: "4173", ROOT_APP: "logger" },
    url,
    reuseExistingServer: false,
  },
});
