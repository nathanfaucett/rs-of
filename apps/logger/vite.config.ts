import { fileURLToPath } from "node:url";

import { sveltekit } from "@sveltejs/kit/vite";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig, loadEnv } from "vite";
import devtoolsJson from "vite-plugin-devtools-json";
import { VitePWA } from "vite-plugin-pwa";

const { OF_APP_ENV_DIR: envDir, PORT, PORTLESS_URL } = process.env;

function parseInteger(value: string | undefined, defaultValue: number): number {
  const parsed = Number.parseInt(value ?? "", 10);
  return Number.isNaN(parsed) ? defaultValue : parsed;
}

export default defineConfig(({ command, mode, isPreview }) => {
  const portless = PORTLESS_URL?.match(
    /^https:\/\/((?:[a-z0-9-]+\.)*)logger\.localhost(:[0-9]+)?$/
  );
  if (command === "serve" && !isPreview) {
    const env: Record<string, string | undefined> = loadEnv(
      mode,
      envDir ?? fileURLToPath(new URL(".", import.meta.url)),
      "PUBLIC_"
    );
    const suffix = portless ? (portless[2] ?? "") : ":1355";
    const prefix = portless?.[1] ?? "";
    const unified = env["PUBLIC_UNIFIED_ORIGIN"] ?? `https://${prefix}unified.localhost${suffix}`;
    const defaults = {
      PUBLIC_UNIFIED_ORIGIN: unified,
      PUBLIC_NODE_SETUP_URL: `https://${prefix}management.localhost${suffix}/setup`,
    };
    for (const [key, value] of Object.entries(defaults)) {
      process.env[key] ??= env[key] ?? value;
    }
  }

  const base = process.env["VITE_BASE_PATH"] ?? "/";

  return {
    ...(envDir === undefined ? {} : { envDir }),
    base,
    plugins: [
      tailwindcss(),
      sveltekit(),
      devtoolsJson(),
      VitePWA({
        registerType: "autoUpdate",
        includeAssets: ["favicon.svg"],
        devOptions: {
          enabled: true,
        },
        manifest: {
          name: "Logger",
          short_name: "Logger",
          description: "Local-first personal logging with optional synchronization",
          theme_color: "#f5f6f8",
          // A transparent splash background shows no solid block behind the app icon.
          background_color: "transparent",
          display: "standalone",
          scope: base,
          start_url: base,
          icons: [
            {
              src: "icon192x192.png",
              sizes: "192x192",
              type: "image/png",
              purpose: "any",
            },
            {
              src: "icon512x512.png",
              sizes: "512x512",
              type: "image/png",
              purpose: "any",
            },
            {
              src: "icon-maskable-512x512.png",
              sizes: "512x512",
              type: "image/png",
              purpose: "maskable",
            },
          ],
        },
        workbox: {
          maximumFileSizeToCacheInBytes: 20 * 1024 * 1024,
        },
      }),
    ],
    ssr: {
      external: ["lucide-svelte"],
    },
    build: {
      rolldownOptions: {
        external: ["lucide-svelte"],
      },
    },
    server: {
      port: parseInteger(PORT, 5173),
      strictPort: true,
      fs: {
        allow: [
          fileURLToPath(new URL(".", import.meta.url)),
          fileURLToPath(new URL("../../", import.meta.url)),
          fileURLToPath(new URL(".", import.meta.resolve("@ofsdk/sql/package.json"))),
          fileURLToPath(new URL(".", import.meta.resolve("@ofsdk/file-system/package.json"))),
        ],
      },
    },
    preview: {
      port: parseInteger(PORT, 5173),
      strictPort: true,
    },
  };
});
