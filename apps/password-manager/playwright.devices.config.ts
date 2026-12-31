import { resolve } from "node:path";
import { defineConfig } from "@playwright/test";

const { SIGNALING_SERVER, DEVICES_WEB_PORT = "4181", DEVICES_SIGNAL_PORT = "4182" } = process.env;
const url = `http://127.0.0.1:${DEVICES_WEB_PORT}`;
const binary = resolve(SIGNALING_SERVER ?? "../../target/debug/signaling-server");

export default defineConfig({
  testDir: "tests",
  testMatch: "devices.spec.ts",
  outputDir: "../../.tmp/password-manager-devices-results",
  use: { baseURL: url, browserName: "chromium" },
  webServer: [
    {
      command: `"${binary}"`,
      env: { HOST: "127.0.0.1", PORT: DEVICES_SIGNAL_PORT },
      port: Number(DEVICES_SIGNAL_PORT),
    },
    {
      command: `vite preview --host 127.0.0.1 --port ${DEVICES_WEB_PORT} --strictPort`,
      env: {
        PUBLIC_SIGNALING_URL: `ws://127.0.0.1:${DEVICES_SIGNAL_PORT}`,
        PUBLIC_STUN_SERVERS: "none",
      },
      url,
    },
  ],
});
