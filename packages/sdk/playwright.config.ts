import { fileURLToPath } from "node:url";
import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:8192";
const root = fileURLToPath(new URL("../..", import.meta.url));

process.env.SIGNALING_SERVER_BIN ??= `${root}/target/debug/signaling-server`;

export default defineConfig({
  testDir: "./browser-tests",
  testMatch: ["peer.pw.mjs", "owners.pw.mjs", "session-manager.test.ts", "device-sync.test.ts"],
  timeout: 60000,
  workers: 1,
  reporter: "list",
  use: {
    baseURL,
    browserName: "chromium",
    launchOptions: process.env.BROWSER_PATH ? { executablePath: process.env.BROWSER_PATH } : {},
  },
  webServer: [
    {
      command: "pnpm --filter @ofsdk/sql exec node browser-tests/server.mjs",
      env: { PORT: "8192", TEST_SERVER_ROOT: root },
      url: `${baseURL}/packages/sdk/browser-tests/index.html`,
      timeout: 10000,
      reuseExistingServer: false,
    },
    {
      command:
        "vite --config browser-tests/notes/vite.config.ts --host 127.0.0.1 --port 8193 --strictPort",
      url: "http://127.0.0.1:8193/sdk.html",
      timeout: 60000,
      reuseExistingServer: false,
    },
  ],
});
