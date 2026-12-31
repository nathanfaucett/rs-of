import { resolve } from "node:path";
import { defineConfig } from "@playwright/test";

const binary = resolve(process.env["SIGNALING_SERVER"] ?? "../../target/debug/signaling-server");
const url = "http://127.0.0.1:4191";

export default defineConfig({
  testDir: "tests",
  outputDir: "../../.tmp/pages-origin-results",
  timeout: 180_000,
  expect: { timeout: 20_000 },
  use: { baseURL: url, browserName: "chromium" },
  webServer: [
    { command: `"${binary}"`, env: { HOST: "127.0.0.1", PORT: "4192" }, port: 4192 },
    { command: "node tests/server.mjs", env: { PORT: "4191" }, url: `${url}/logger/` },
  ],
});
