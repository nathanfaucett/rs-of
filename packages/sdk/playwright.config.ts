import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:8093";

export default defineConfig({
  testDir: "./browser-tests",
  timeout: 60000,
  workers: 1,
  reporter: "list",
  use: {
    baseURL,
    ignoreHTTPSErrors: false,
    launchOptions: process.env.BROWSER_PATH ? { executablePath: process.env.BROWSER_PATH } : {},
  },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: {
    command: "node browser-tests/server.mjs",
    url: `${baseURL}/packages/sdk/browser-tests/index.html`,
    timeout: 10000,
    reuseExistingServer: false,
  },
});
