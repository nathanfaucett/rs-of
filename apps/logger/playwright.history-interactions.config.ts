import { defineConfig } from "@playwright/test";

const url = "http://127.0.0.1:4189";

export default defineConfig({
  testDir: "tests",
  testMatch: "history-interactions.spec.ts",
  outputDir: "../../.tmp/logger-history-interactions-results",
  use: { baseURL: url, browserName: "chromium", locale: "en-US", timezoneId: "UTC" },
  projects: [
    { name: "desktop", use: { viewport: { width: 1280, height: 720 } } },
    {
      name: "mobile",
      use: { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true },
    },
  ],
  webServer: {
    command: "vite preview --host 127.0.0.1 --port 4189 --strictPort",
    url,
    reuseExistingServer: false,
  },
});
