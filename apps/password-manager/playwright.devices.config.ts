import { resolve } from "node:path";
import { defineConfig } from "@playwright/test";

const url = "http://127.0.0.1:4181";
const signal = "127.0.0.1:4182";
const { SIGNALING_SERVER } = process.env;
const binary = resolve(SIGNALING_SERVER ?? "../../target/debug/signaling-server");

export default defineConfig({
  testDir: "tests",
  testMatch: "devices.spec.ts",
  outputDir: "../../.tmp/password-manager-devices-results",
  use: { baseURL: url, browserName: "chromium" },
  webServer: [
    { command: `"${binary}"`, env: { SIGNAL_BIND: signal }, port: 4182 },
    { command: "vite preview --host 127.0.0.1 --port 4181 --strictPort", url },
  ],
});
