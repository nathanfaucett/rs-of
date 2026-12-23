import { defineConfig } from "@playwright/test";

const url = "http://127.0.0.1:4173";

export default defineConfig({
  testDir: "tests",
  testMatch: ["offline.spec.ts", "typed-items.spec.ts"],
  outputDir: "../../.tmp/password-manager-offline-results",
  use: { baseURL: url, browserName: "chromium" },
  webServer: {
    command: "vite preview --host 127.0.0.1 --port 4173 --strictPort",
    url,
    reuseExistingServer: false,
  },
});
