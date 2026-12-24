import staticAdapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";

const { VITE_BASE_PATH } = process.env;

/** @type {import('@sveltejs/kit').Config} */
const config = {
  preprocess: vitePreprocess(),
  kit: {
    env: { dir: process.env.OF_APP_ENV_DIR ?? "." },
    appDir: "app",
    serviceWorker: { register: false },
    adapter: staticAdapter({
      fallback: process.env.OF_PAGES_BUILD === "true" ? "404.html" : "index.html",
    }),
    paths: {
      base: VITE_BASE_PATH,
      relative: false,
    },
  },
};

export default config;
