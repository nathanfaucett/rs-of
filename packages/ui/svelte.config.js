import adapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";

function basePath(value) {
  if (!value) return "";
  const prefixed = value.startsWith("/") ? value : `/${value}`;
  const trimmed = prefixed.endsWith("/") ? prefixed.slice(0, -1) : prefixed;
  return trimmed === "/" ? "" : trimmed;
}

/** @type {import('@sveltejs/kit').Config} */
const config = {
  preprocess: vitePreprocess(),

  kit: {
    paths: {
      base: basePath(process.env.VITE_BASE_PATH),
    },
    adapter: adapter({
      fallback: "index.html",
    }),
  },
};

export default config;
