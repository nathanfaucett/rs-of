import { basename, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "../../../");
const checkout = basename(repositoryRoot);
const hostPrefix = checkout === "of" ? "" : `${checkout}.`;
const { PORTLESS_PORT, OF_SYNC_PORT_BASE } = process.env;
const proxyPort = PORTLESS_PORT ?? "1355";
const basePort = Number(OF_SYNC_PORT_BASE ?? "18420");

export const nodePort = basePort;
export const managementPort = basePort + 1;
export const passwordManagerPort = basePort + 2;
export const chainRendezvousOrigin = `http://127.0.0.1:${basePort + 3}`;

export function appOrigin(name: string): string {
  return `https://${hostPrefix}${name}.localhost:${proxyPort}`;
}

export const nodeOrigin = appOrigin("unified");
export const managementOrigin = appOrigin("of");
export const passwordManagerOrigin = appOrigin("password-manager");
export const dataRoot = resolve(repositoryRoot, ".tmp/password-manager-real-sync");
