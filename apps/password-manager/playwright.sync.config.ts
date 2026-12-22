import { defineConfig } from "@playwright/test";
import {
  joinedManagementOrigin,
  joinedManagementPort,
  joinedNodeOrigin,
  managementOrigin,
  managementPort,
  nodeConfig,
  nodeOrigin,
  nodePort,
  passwordManagerOrigin,
  passwordManagerPort,
  repositoryRoot,
  syncAppEnv,
} from "./tests/sync-test-config.js";

const { OF_EXTENSION_SYNC, OF_NATIVE_VAULT } = process.env;
const extension = OF_EXTENSION_SYNC === "1";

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
            command: `node --input-type=module -e 'import { rm } from "node:fs/promises"; await rm(".tmp/password-manager-real-sync", { recursive: true, force: true });' && exec "${repositoryRoot}/target/debug/unified-server" --config "${nodeConfig}" serve --host 127.0.0.1 --port ${nodePort} --data-dir .tmp/password-manager-real-sync`,
            cwd: repositoryRoot,
            url: `http://127.0.0.1:${nodePort}/setup/node`,
            timeout: 300_000,
            reuseExistingServer: false,
            gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
            env: { PUBLIC_BASE_URL: nodeOrigin, UI_PUBLIC_URI: managementOrigin },
          } as const,
        ]
      : []),
    {
      command: `exec ./node_modules/.bin/vite dev --host 127.0.0.1 --port ${managementPort}`,
      cwd: `${repositoryRoot}/apps/management`,
      url: `http://127.0.0.1:${managementPort}/signin`,
      timeout: 180_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: { PUBLIC_URL: managementOrigin, PUBLIC_UNIFIED_ORIGIN: nodeOrigin },
    },
    ...(OF_NATIVE_VAULT === "1"
      ? [
          {
            command: `exec ./node_modules/.bin/vite dev --host 127.0.0.1 --port ${joinedManagementPort}`,
            cwd: `${repositoryRoot}/apps/management`,
            url: `http://127.0.0.1:${joinedManagementPort}/setup`,
            timeout: 180_000,
            reuseExistingServer: false,
            gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
            env: {
              PUBLIC_URL: joinedManagementOrigin,
              PUBLIC_UNIFIED_ORIGIN: joinedNodeOrigin,
              PUBLIC_IDP_BASE_URL: `${joinedNodeOrigin}/idp`,
            },
          } as const,
        ]
      : []),
    {
      command: `exec ./node_modules/.bin/vite dev --host 127.0.0.1 --port ${passwordManagerPort}`,
      cwd: `${repositoryRoot}/apps/password-manager`,
      url: `http://127.0.0.1:${passwordManagerPort}/`,
      timeout: 180_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: syncAppEnv,
    },
  ],
});
