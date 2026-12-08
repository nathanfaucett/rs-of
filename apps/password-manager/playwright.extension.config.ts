import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "tests",
  testMatch: "extension.spec.ts",
  outputDir: "../../.tmp/password-manager-extension-results",
  use: { browserName: "chromium" },
  workers: 1,
});
