import { sveltekit } from "@sveltejs/kit/vite";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [sveltekit()],
  test: {
    include: [
      "src/lib/common/state/webLoginClient.test.ts",
      "src/lib/common/state/nodeSetup.test.ts",
      "src/lib/common/state/replicaReadiness.test.ts",
      "src/lib/common/state/setupClient.test.ts",
      "src/lib/common/state/serviceApi.test.ts",
      "src/lib/common/state/listDiscovery.test.ts",
      "src/lib/common/state/sessionAccess.test.ts",
      "src/routes/(auth)/authorize/registration.test.ts",
      "src/routes/(auth)/applications/applicationUri.test.ts",
    ],
    environment: "node",
  },
});
