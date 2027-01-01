import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:4375";

export default defineConfig({
  testDir: "tests",
  testMatch: ["controls.spec.ts", "devices.spec.ts"],
  outputDir: "../../.tmp/management-controls",
  use: { baseURL, browserName: "chromium", reducedMotion: "reduce" },
  webServer: {
    command: "vite preview --host 127.0.0.1 --port 4375 --strictPort",
    url: baseURL,
    // Pages that are not prerendered read the public environment from the preview server.
    env: {
      PUBLIC_IDP_BASE_URL: `${baseURL}/idp`,
      PUBLIC_DEVICE_BASE_URL: `${baseURL}/device`,
      PUBLIC_OIDC_CLIENT_ID: "controls",
    },
  },
});
