import { defineConfig } from "@playwright/test";
export default defineConfig({
  testDir: ".",
  testMatch: "*.pw.mjs",
  workers: 1,
  use: { baseURL: "http://127.0.0.1:8192" },
  webServer: {
    cwd: "../..",
    command: "node packages/sql/browser-tests/server.mjs",
    env: { PORT: "8192" },
    url: "http://127.0.0.1:8192/packages/sdk/esm/peer-transport.js",
  },
});
