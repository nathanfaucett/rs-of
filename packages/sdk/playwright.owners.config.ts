import { fileURLToPath } from "node:url";
import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:8194";
const root = fileURLToPath(new URL("../..", import.meta.url));

process.env.SIGNALING_SERVER_BIN ??= `${root}/target/debug/signaling-server`;

export default defineConfig({
  testDir: "./browser-tests",
  testMatch: "owners.pw.mjs",
  workers: 1,
  use: { baseURL, browserName: "chromium" },
  webServer: {
    command: "pnpm --filter @ofsdk/sql exec node browser-tests/server.mjs",
    env: { PORT: "8194", TEST_SERVER_ROOT: root },
    url: `${baseURL}/packages/sdk/esm/peer-transport.js`,
  },
});
