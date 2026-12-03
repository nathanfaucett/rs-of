import { defineConfig } from "vitest/config";
import { passwordManagerURL } from "../../e2e/backend.mjs";
import { frontendEnv } from "../../e2e/frontend-env.mjs";
import config from "./vitest.config.ts";

Object.assign(process.env, frontendEnv, {
  VITE_E2E_APPLICATION_URI: frontendEnv.PUBLIC_OIDC_APPLICATION_URI,
  VITE_E2E_CLIENT_ID: frontendEnv.PUBLIC_OIDC_CLIENT_ID,
  VITE_E2E_REDIRECT_URI: frontendEnv.PUBLIC_OIDC_REDIRECT_URI,
});

export default defineConfig({
  ...config,
  test: {
    ...config.test,
    include: ["src/test/*.backend.test.ts"],
    exclude: [],

    browser: {
      ...config.test?.browser,
      instances: [{ browser: "chromium", globalSetup: ["../../e2e/backend.mjs"] }],
      api: {
        host: "127.0.0.1",
        port: Number(new URL(passwordManagerURL).port),
        strictPort: true,
      },
    },
    setupFiles: [],
    testTimeout: 60000,
    fileParallelism: false,
  },
});
