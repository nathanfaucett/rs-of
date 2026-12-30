import { paraglideVitePlugin } from "@inlang/paraglide-js";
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
    /^https:\/\/((?:[a-z0-9-]+\.)*)management\.localhost(:[0-9]+)?$/
  );
  if (command === "serve" && !isPreview && portless && PORTLESS_URL) {
    const env: Record<string, string | undefined> = loadEnv(
      mode,
      envDir ?? process.cwd(),
      "PUBLIC_"
    );
    const unified =
      env["PUBLIC_UNIFIED_ORIGIN"] ??
      `https://${portless[1] ?? ""}unified.localhost${portless[2] ?? ""}`;
    const idp = `${unified}/idp`;
    const { PUBLIC_IDP_BASE_URL: configuredIdp } = env;
    if (configuredIdp === undefined || configuredIdp.replace(/\/$/, "") === idp) {
      const defaults = {
        PUBLIC_URL: PORTLESS_URL,
        PUBLIC_IDP_BASE_URL: idp,
        ...(mode === "fixture"
          ? {
              PUBLIC_OIDC_CLIENT_ID: "01a22309-c40d-7a69-be00-aafa0eda997c",
              PUBLIC_REQUIRE_SEEDED_FIXTURE_HEADER: "1",
              PUBLIC_OIDC_APPLICATION_URI: "of:management",
            }
          : { PUBLIC_UNIFIED_ORIGIN: unified }),
        PUBLIC_MANAGEMENT_BASE_URL: `${unified}/management`,
        PUBLIC_DEVICE_BASE_URL: `${unified}/device`,
        PUBLIC_STORAGE_BASE_URL: `${unified}/storage`,
      };
      for (const [key, value] of Object.entries(defaults)) {
        process.env[key] ??= env[key] ?? value;
      }
    }
  }

  const base = process.env["VITE_BASE_PATH"] ?? "/";

  return {
    ...(envDir === undefined ? {} : { envDir }),
    base,
    define: { "import.meta.env.TAURI_MANAGEMENT": Boolean(process.env["TAURI_ENV_PLATFORM"]) },
    plugins: [
      tailwindcss(),
      sveltekit(),
      devtoolsJson(),
      paraglideVitePlugin({
        project: "./project.inlang",
        outdir: "./src/lib/paraglide",
        strategy: ["localStorage", "baseLocale"],
      }),
      VitePWA({
        registerType: "autoUpdate",
        includeAssets: ["favicon.svg"],
        devOptions: {
          enabled: true,
        },
        manifest: {
          name: "Management",
          short_name: "Management",
          description: "Identity and access management",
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
    server: {
      port: parseInteger(PORT, 5173),
      strictPort: true,
    },
    preview: {
      port: parseInteger(PORT, 5173),
      strictPort: true,
    },
  };
});
