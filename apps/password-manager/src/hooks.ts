import type { Reroute } from "@sveltejs/kit";
import { base } from "$app/paths";

// The extension popup loads /index.html directly; map it to the SPA root.
export const reroute: Reroute = ({ url }) => {
  if (url.pathname === `${base}/index.html`) return `${base}/`;
  return undefined;
};
