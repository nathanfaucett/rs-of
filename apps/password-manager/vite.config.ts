import { fileURLToPath } from "node:url";

import { sveltekit } from "@sveltejs/kit/vite";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig, loadEnv } from "vite";
import devtoolsJson from "vite-plugin-devtools-json";
import { VitePWA } from "vite-plugin-pwa";

const { OF_APP_ENV_DIR: envDir, OF_CHAIN_RENDEZVOUS_ORIGIN, PORT, PORTLESS_URL } = process.env;

function parseInteger(value: string | undefined, defaultValue: number): number {
  const parsed = Number.parseInt(value ?? "", 10);
  return Number.isNaN(parsed) ? defaultValue : parsed;
}

export default defineConfig(({ command, mode, isPreview }) => {
  const portless = PORTLESS_URL?.match(
    /^https:\/\/((?:[a-z0-9-]+\.)*)password-manager\.localhost(:[0-9]+)?$/
  );
  if (command === "serve" && !isPreview && portless) {
    const env: Record<string, string | undefined> = loadEnv(
      mode,
      envDir ?? fileURLToPath(new URL(".", import.meta.url)),
      "PUBLIC_"
    );
    const suffix = `${portless[2] ?? ""}`;
    const prefix = portless[1] ?? "";
    const unified = `https://${prefix}unified.localhost${suffix}`;
    const defaults = {
      PUBLIC_UNIFIED_ORIGIN: unified,
      PUBLIC_NODE_SETUP_URL: `https://${prefix}of.localhost${suffix}/setup`,
    };
    for (const [key, value] of Object.entries(defaults)) {
      process.env[key] ??= env[key] ?? value;
    }
  }

  const base = process.env.VITE_BASE_PATH ?? "/";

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
        manifest: {
          name: "Password Manager",
          short_name: "Password Manager",
          description: "Secure password manager with local encryption",
          theme_color: [
            { media: "(prefers-color-scheme: light)", color: "#f5f6f8" },
            { media: "(prefers-color-scheme: dark)", color: "#0e1116" },
          ],
          background_color: [
            { media: "(prefers-color-scheme: light)", color: "#f5f6f8" },
            { media: "(prefers-color-scheme: dark)", color: "#0e1116" },
          ],
          display: "standalone",
          scope: base,
          start_url: base,
          icons: [
            {
              src: "icon256x256.png",
              sizes: "256x256",
              type: "image/png",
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
        ],
      },
    },
    preview: {
      port: parseInteger(PORT, 5173),
      strictPort: true,
      ...(OF_CHAIN_RENDEZVOUS_ORIGIN
        ? {
            proxy: {
              "/chain-rendezvous/v1": OF_CHAIN_RENDEZVOUS_ORIGIN,
              "/chain-rendezvous/webrtc/v1": OF_CHAIN_RENDEZVOUS_ORIGIN,
            },
          }
        : {}),
    },
  };
});
