import { homedir } from "node:os";
import { join } from "node:path";
import { defineConfig } from "@playwright/test";
import {
  loggerOrigin,
  loggerPort,
  managementPort,
  nodePort,
  repositoryRoot,
} from "./tests/sync-test-config.js";

const { PORTLESS_PORT = "1355", PORTLESS_STATE_DIR = join(homedir(), ".portless") } = process.env;
const portlessEnv = { PORTLESS_PORT };

export default defineConfig({
  testDir: "tests",
  testMatch: "sync.spec.ts",
  outputDir: "../../.tmp/logger-real-sync-results",

  fullyParallel: false,
  workers: 1,
  timeout: 1_200_000,
  expect: { timeout: 15_000 },
  use: {
    actionTimeout: 30_000,
    baseURL: loggerOrigin,
    browserName: "chromium",
    ignoreHTTPSErrors: true,
  },
  webServer: [
    {
      // The Node allows every local browser application origin by default.
      command: `node --input-type=module -e 'import { rm } from "node:fs/promises"; await rm(".tmp/logger-real-sync", { recursive: true, force: true });' && exec ${repositoryRoot}/node_modules/.bin/portless run --name unified --app-port ${nodePort} target/debug/unified-server serve --data-dir .tmp/logger-real-sync`,
      cwd: repositoryRoot,
      url: `http://127.0.0.1:${nodePort}/setup/node`,
      timeout: 300_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      // The Node calls its own public URL, and the system may not trust the Portless CA.
      env: { ...portlessEnv, SSL_CERT_FILE: join(PORTLESS_STATE_DIR, "ca.pem") },
    },
    {
      command: `exec ${repositoryRoot}/node_modules/.bin/portless run --name management --app-port ${managementPort} ./node_modules/.bin/vite dev --host 127.0.0.1`,
      cwd: `${repositoryRoot}/apps/management`,
      url: `http://127.0.0.1:${managementPort}/signin`,
      timeout: 180_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: portlessEnv,
    },
    {
      command: `exec ${repositoryRoot}/node_modules/.bin/portless run --name logger --app-port ${loggerPort} ./node_modules/.bin/vite dev --host 127.0.0.1`,
      cwd: `${repositoryRoot}/apps/logger`,
      url: `http://127.0.0.1:${loggerPort}/`,
      timeout: 180_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: { ...portlessEnv, PUBLIC_STUN_SERVERS: "none" },
    },
  ],
});
