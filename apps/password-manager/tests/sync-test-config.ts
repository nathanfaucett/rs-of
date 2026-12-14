import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "../../../");

const { PORTLESS_PORT, OF_SYNC_PORT_BASE } = process.env;
const proxyPort = PORTLESS_PORT ?? "1355";
const basePort = Number(OF_SYNC_PORT_BASE ?? "18420");

export const nodePort = basePort;
export const managementPort = basePort + 1;
export const passwordManagerPort = basePort + 2;

export function appOrigin(name: string): string {
  return execFileSync(resolve(repositoryRoot, "node_modules/.bin/portless"), ["get", name], {
    cwd: repositoryRoot,
    encoding: "utf8",
    env: { ...process.env, PORTLESS_PORT: proxyPort },
  }).trim();
}

export const nodeOrigin = appOrigin("unified");
export const managementOrigin = appOrigin("management");
export const passwordManagerOrigin = appOrigin("password-manager");
export const dataRoot = resolve(repositoryRoot, ".tmp/password-manager-real-sync");
