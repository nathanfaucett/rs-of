import staticAdapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";

import extensionAdapter from "./scripts/extension-adapter.mjs";

const { VITE_BASE_PATH, BUILD_TARGET } = process.env;

// Web builds use plain adapter-static. BUILD_TARGET=chrome-extension adds the
// MV3 fixes (external bootstrap script, extension/ assets) into build-extension/.
const isChromeExtension = BUILD_TARGET === "chrome-extension";

/** @type {import('@sveltejs/kit').Config} */
const config = {
  // Consult https://svelte.dev/docs/kit/integrations
  // for more information about preprocessors
  preprocess: vitePreprocess(),
  kit: {
    env: { dir: process.env.OF_APP_ENV_DIR ?? "." },
    // Not "_app": Chrome reserves "_"-prefixed names in extension directories.
    appDir: "app",
    serviceWorker: { register: false },
    // adapter-auto only supports some environments, see https://svelte.dev/docs/kit/adapter-auto for a list.
    // If your environment is not supported, or you settled on a specific environment, switch out the adapter.
    // See https://svelte.dev/docs/kit/adapters for more information about adapters.
    adapter: isChromeExtension
      ? extensionAdapter({
          pages: "build-extension",
          assets: "build-extension",
          fallback: "index.html",
        })
      : staticAdapter({
          fallback: process.env.OF_PAGES_BUILD === "true" ? "404.html" : "index.html",
        }),
    paths: {
      base: VITE_BASE_PATH,
      relative: false,
    },
  },
};

export default config;
