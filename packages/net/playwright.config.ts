import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:8193";

export default defineConfig({
  testDir: "./browser-tests",
  reporter: "list",
  use: { baseURL, browserName: "chromium" },
  webServer: {
    command: "node ../sql/browser-tests/server.mjs",
    env: { PORT: "8193" },
    url: `${baseURL}/browser-tests/index.html`,
  },
});
