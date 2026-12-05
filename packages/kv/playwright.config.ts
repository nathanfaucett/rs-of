import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:8092";

export default defineConfig({
  testDir: "./browser-tests",
  projects: [{ name: "esm" }, { name: "browser" }],
  use: { baseURL, browserName: "chromium" },
  webServer: {
    command: "node ../sql/browser-tests/server.mjs",
    env: { PORT: "8092" },
    url: `${baseURL}/package.json`,
  },
});
