import { defineConfig } from "@playwright/test";
import {
  chainRendezvousOrigin,
  managementPort,
  nodePort,
  passwordManagerOrigin,
  passwordManagerPort,
  repositoryRoot,
} from "./tests/sync-test-config.js";

const chainTrust = process.env.VITE_DIRECT_VAULT_SYNC === "1";
const portlessEnv = { PORTLESS_PORT: process.env.PORTLESS_PORT ?? "1355" };

export default defineConfig({
  testDir: "tests",
  testMatch: "sync.spec.ts",
  grep: chainTrust ? /ChainTrust backup/ : /encrypted vault history/,
  outputDir: "../../.tmp/password-manager-real-sync-results",

  fullyParallel: false,
  workers: 1,
  timeout: 600_000,
  actionTimeout: 30_000,
  expect: { timeout: 15_000 },
  use: {
    baseURL: passwordManagerOrigin,
    browserName: "chromium",
    ignoreHTTPSErrors: true,
  },
  webServer: [
    ...(chainTrust
      ? [
          {
            command: `target/debug/chain-rendezvous ${new URL(chainRendezvousOrigin).host}`,
            cwd: repositoryRoot,
            port: Number(new URL(chainRendezvousOrigin).port),
            reuseExistingServer: false,
          },
        ]
      : []),
    {
      command: `node --input-type=module -e 'import { rm } from "node:fs/promises"; await rm(".tmp/password-manager-real-sync", { recursive: true, force: true });' && exec ${repositoryRoot}/node_modules/.bin/portless run --name unified --app-port ${nodePort} target/debug/unified-server setup --data-dir .tmp/password-manager-real-sync`,
      cwd: repositoryRoot,
      url: `http://127.0.0.1:${nodePort}/setup/node`,
      timeout: 300_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: portlessEnv,
    },
    {
      command: `exec ${repositoryRoot}/node_modules/.bin/portless run --name of --app-port ${managementPort} ./node_modules/.bin/vite dev --host 127.0.0.1`,
      cwd: `${repositoryRoot}/apps/app`,
      url: `http://127.0.0.1:${managementPort}/signin`,
      timeout: 180_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: portlessEnv,
    },
    {
      command: `exec ${repositoryRoot}/node_modules/.bin/portless run --name password-manager --app-port ${passwordManagerPort} ./node_modules/.bin/vite dev --host 127.0.0.1`,
      cwd: `${repositoryRoot}/apps/password-manager`,
      url: `http://127.0.0.1:${passwordManagerPort}/`,
      timeout: 180_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      env: portlessEnv,
    },
  ],
});
