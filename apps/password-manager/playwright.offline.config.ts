import { defineConfig } from "@playwright/test";

const url = "http://127.0.0.1:4173";
const browserName = process.env["OF_OFFLINE_BROWSER"] ?? "chromium";
if (browserName !== "chromium" && browserName !== "firefox" && browserName !== "webkit") {
  throw new Error("OF_OFFLINE_BROWSER must be chromium, firefox, or webkit");
}

export default defineConfig({
  testDir: "tests",
  testMatch: ["offline.spec.ts", "typed-items.spec.ts"],
  outputDir: "../../.tmp/password-manager-offline-results",
  use: { baseURL: url, browserName },
  webServer: {
    command: "vite preview --host 127.0.0.1 --port 4173 --strictPort",
    url,
    reuseExistingServer: false,
  },
});
