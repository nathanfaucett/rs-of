import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "../../../");

const { OF_SYNC_PORT_BASE } = process.env;
// Logger uses its own default port range so it never collides with the
// Password Manager sync suite (18420).
const basePort = Number(OF_SYNC_PORT_BASE ?? "18430");

export const nodePort = basePort;
export const managementPort = basePort + 1;
export const loggerPort = basePort + 2;

function appOrigin(name: string): string {
  const portless = resolve(repositoryRoot, "node_modules/.bin/portless");
  return execFileSync(portless, ["get", name], { cwd: repositoryRoot, encoding: "utf8" }).trim();
}

export const nodeOrigin = appOrigin("unified");
export const managementOrigin = appOrigin("management");
export const loggerOrigin = appOrigin("logger");
export const dataRoot = resolve(repositoryRoot, ".tmp/logger-real-sync");
