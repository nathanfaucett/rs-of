import { resolve } from "node:path";
import { defineConfig } from "@playwright/test";

const url = "http://127.0.0.1:18431";
const rendezvous = 18432;
const binary = resolve(
  process.env.CHAIN_RENDEZVOUS_BINARY ?? "../../target/debug/chain-rendezvous"
);

export default defineConfig({
  testDir: "tests",
  testMatch: "direct-sync.spec.ts",
  outputDir: "../../.tmp/password-manager-direct-results",
  use: {
    baseURL: url,
    browserName: "chromium",
    ...(process.env.CHROMIUM_PATH
      ? { launchOptions: { executablePath: process.env.CHROMIUM_PATH } }
      : {}),
  },
  webServer: [
    {
      command: `"${binary}" 127.0.0.1:${rendezvous}`,
      port: rendezvous,
      reuseExistingServer: false,
    },
    {
      command: "vite preview --host 127.0.0.1 --port 18431 --strictPort",
      env: { OF_CHAIN_RENDEZVOUS_ORIGIN: `http://127.0.0.1:${rendezvous}` },
      url,
      reuseExistingServer: false,
    },
  ],
});
