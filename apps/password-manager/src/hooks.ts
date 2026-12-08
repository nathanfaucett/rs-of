import type { Reroute } from "@sveltejs/kit";

// The extension popup loads /index.html directly; map it to the SPA root.
export const reroute: Reroute = ({ url }) => {
  if (url.pathname === "/index.html") return "/";
  return undefined;
};
