import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:8092";

export default defineConfig({
  testDir: "./browser-tests",
  projects: [
    { name: "esm", metadata: { root: "", entry: "/esm/index.js" } },
    { name: "browser", metadata: { root: "", entry: "/browser/index.js" } },
    ...["esm", "browser"].map((output) => ({
      name: `packed-${output}`,
      metadata: {
        root: "/artifacts/consumer/node_modules/@ofsdk/kv",
        entry: `/artifacts/consumer/${output}.js`,
      },
    })),
  ],
  use: { baseURL, browserName: "chromium" },
  webServer: {
    command: "node ../sql/browser-tests/server.mjs",
    env: { PORT: "8092" },
    url: `${baseURL}/package.json`,
  },
});
