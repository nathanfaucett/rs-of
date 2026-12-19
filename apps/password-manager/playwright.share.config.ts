import { resolve } from "node:path";
import { defineConfig } from "@playwright/test";
import {
  appEnvContents,
  managementPort,
  nodePort,
  passwordManagerOrigin,
  passwordManagerPort,
  repositoryRoot,
  shareAppEnvDir,
  shareDataRoot,
} from "./tests/share-test-config.js";

const portlessEnv = { PORTLESS_PORT: process.env.PORTLESS_PORT ?? "1355" };
const unifiedServer = resolve(repositoryRoot, "target/debug/unified-server");

export default defineConfig({
  testDir: "tests",
  testMatch: "share.spec.ts",
  outputDir: "../../.tmp/password-manager-share-results",

  fullyParallel: false,
  workers: 1,
  timeout: 600_000,
  expect: { timeout: 15_000 },
  use: {
    actionTimeout: 30_000,
    baseURL: passwordManagerOrigin,
    browserName: "chromium",
    ignoreHTTPSErrors: true,
  },
  webServer: [
    {
      command: `node --input-type=module -e 'import { rm } from "node:fs/promises"; await rm(${JSON.stringify(shareDataRoot)}, { recursive: true, force: true });' && exec ${repositoryRoot}/node_modules/.bin/portless run --name unified --app-port ${nodePort} ${unifiedServer} serve --data-dir ${shareDataRoot}`,
      cwd: repositoryRoot,
      url: `http://127.0.0.1:${nodePort}/setup/node`,
      timeout: 300_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: portlessEnv,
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
      command: `node --input-type=module -e 'import { mkdir, writeFile } from "node:fs/promises"; await mkdir(${JSON.stringify(shareAppEnvDir)}, { recursive: true }); await writeFile(${JSON.stringify(resolve(shareAppEnvDir, ".env"))}, ${JSON.stringify(appEnvContents)});' && exec ${repositoryRoot}/node_modules/.bin/portless run --name password-manager --app-port ${passwordManagerPort} ./node_modules/.bin/vite dev --host 127.0.0.1`,
      cwd: `${repositoryRoot}/apps/password-manager`,
      url: `http://127.0.0.1:${passwordManagerPort}/`,
      timeout: 180_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: { ...portlessEnv, OF_APP_ENV_DIR: shareAppEnvDir },
    },
  ],
});
