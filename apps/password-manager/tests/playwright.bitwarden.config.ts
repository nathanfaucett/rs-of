import { fileURLToPath } from "node:url";
import { defineConfig } from "@playwright/test";
import offline from "../playwright.offline.config";

export default defineConfig({
  ...offline,
  testDir: ".",
  testMatch: "bitwarden-transfer.spec.ts",
  outputDir: "../../../.tmp/password-manager-bitwarden-results",
  webServer: {
    ...offline.webServer,
    command: "vite preview --host 127.0.0.1 --port 4173 --strictPort",
    cwd: fileURLToPath(new URL("..", import.meta.url)),
  },
  workers: 1,
  retries: 0,
  timeout: 180_000,
  use: { ...offline.use, trace: "off", screenshot: "off", video: "off" },
});
