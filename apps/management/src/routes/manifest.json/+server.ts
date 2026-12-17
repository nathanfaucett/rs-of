import { json } from "@sveltejs/kit";
import { resolve } from "$app/paths";

export const prerender = true;

export async function GET() {
  return json({
    name: "Local",
    short_name: "local",
    description: "Local",
    version: "1.0",
    manifest_version: 3,
    icons: [
      {
        src: `${resolve("/")}icon192x192.png`,
        sizes: "192x192",
        type: "image/png",
        purpose: "any",
      },
      {
        src: `${resolve("/")}icon512x512.png`,
        sizes: "512x512",
        type: "image/png",
        purpose: "any",
      },
      {
        src: `${resolve("/")}icon-maskable-512x512.png`,
        sizes: "512x512",
        type: "image/png",
        purpose: "maskable",
      },
    ],
    id: `${resolve("/")}?source=pwa`,
    start_url: `${resolve("/")}?source=pwa`,
    scope: resolve("/"),
    display: "standalone",
    background_color: "transparent",
    theme_color: "white",
  });
}
