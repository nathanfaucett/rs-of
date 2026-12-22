import { resolve } from "node:path";
import { defineConfig } from "@playwright/test";
import {
  joinedManagementOrigin,
  joinedManagementPort,
  joinedNodeOrigin,
  managementPort,
  nodePort,
  passwordManagerOrigin,
  passwordManagerPort,
  repositoryRoot,
  syncAppEnv,
  syncAppEnvDir,
} from "./tests/sync-test-config.js";

const { OF_EXTENSION_SYNC, OF_NATIVE_VAULT } = process.env;
const extension = OF_EXTENSION_SYNC === "1";
const portlessEnv = { PORTLESS_PORT: process.env.PORTLESS_PORT ?? "1355" };

export default defineConfig({
  testDir: "tests",
  testMatch: extension
    ? "extension-sync.spec.ts"
    : OF_NATIVE_VAULT === "1"
      ? "native-vault*.spec.ts"
      : "sync.spec.ts",
  outputDir: "../../.tmp/password-manager-real-sync-results",

  fullyParallel: false,
  workers: 1,
  timeout: 600_000,
  expect: { timeout: 15_000 },
  use: {
    actionTimeout: 30_000,
    navigationTimeout: 60_000,
    baseURL: passwordManagerOrigin,
    browserName: "chromium",
    ignoreHTTPSErrors: true,
  },
  webServer: [
    ...(extension
      ? [
          {
            command: `node --input-type=module -e 'import { rm } from "node:fs/promises"; await rm(".tmp/password-manager-real-sync", { recursive: true, force: true });' && exec ${repositoryRoot}/node_modules/.bin/portless run --name unified --app-port ${nodePort} ${repositoryRoot}/target/debug/unified-server serve --data-dir .tmp/password-manager-real-sync`,
            cwd: repositoryRoot,
            url: `http://127.0.0.1:${nodePort}/setup/node`,
            timeout: 300_000,
            reuseExistingServer: false,
            gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
            env: portlessEnv,
          } as const,
        ]
      : []),
    {
      command: `exec ${repositoryRoot}/node_modules/.bin/portless run --name management --app-port ${managementPort} ./node_modules/.bin/vite dev --host 127.0.0.1`,
      cwd: `${repositoryRoot}/apps/management`,
      url: `http://127.0.0.1:${managementPort}/signin`,
      timeout: 180_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: portlessEnv,
    },
    ...(OF_NATIVE_VAULT === "1"
      ? [
          {
            command: `exec ${repositoryRoot}/node_modules/.bin/portless run --name joined.management --app-port ${joinedManagementPort} ./node_modules/.bin/vite dev --host 127.0.0.1`,
            cwd: `${repositoryRoot}/apps/management`,
            url: `http://127.0.0.1:${joinedManagementPort}/setup`,
            timeout: 180_000,
            reuseExistingServer: false,
            gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
            env: {
              ...portlessEnv,
              PUBLIC_URL: joinedManagementOrigin,
              PUBLIC_UNIFIED_ORIGIN: joinedNodeOrigin,
              PUBLIC_IDP_BASE_URL: `${joinedNodeOrigin}/idp`,
            },
          } as const,
        ]
      : []),
    {
      command: `node --input-type=module -e 'import { mkdir, writeFile } from "node:fs/promises"; await mkdir(${JSON.stringify(syncAppEnvDir)}, { recursive: true }); await writeFile(${JSON.stringify(resolve(syncAppEnvDir, ".env"))}, ${JSON.stringify(syncAppEnv)});' && exec ${repositoryRoot}/node_modules/.bin/portless run --name password-manager --app-port ${passwordManagerPort} ./node_modules/.bin/vite dev --host 127.0.0.1`,
      cwd: `${repositoryRoot}/apps/password-manager`,
      url: `http://127.0.0.1:${passwordManagerPort}/`,
      timeout: 180_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: { ...portlessEnv, OF_APP_ENV_DIR: syncAppEnvDir },
    },
  ],
});
