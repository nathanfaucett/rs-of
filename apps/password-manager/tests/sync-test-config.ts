import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "../../../");

const { PORTLESS_PORT, OF_SYNC_PORT_BASE, OF_NATIVE_VAULT } = process.env;
const proxyPort = PORTLESS_PORT ?? "1355";
const basePort = Number(OF_SYNC_PORT_BASE ?? "18420");

export const nodePort = basePort;
export const managementPort = basePort + 1;
export const passwordManagerPort = basePort + 2;
export const joinedNodePort = basePort + 3;
export const joinedManagementPort = basePort + 4;

export function appOrigin(name: string): string {
  return execFileSync(resolve(repositoryRoot, "node_modules/.bin/portless"), ["get", name], {
    cwd: repositoryRoot,
    encoding: "utf8",
    env: { ...process.env, PORTLESS_PORT: proxyPort },
  }).trim();
}

export const nodeOrigin = appOrigin("unified");
export const joinedNodeOrigin = appOrigin("unified-joined");
export const managementOrigin = appOrigin("management");
export const joinedManagementOrigin = appOrigin("joined.management");
export const passwordManagerOrigin = appOrigin("password-manager");
export const dataRoot = resolve(repositoryRoot, ".tmp/password-manager-real-sync");

export const syncAppEnvDir = resolve(repositoryRoot, ".tmp/password-manager-real-sync-env");
export const syncAppEnv = [
  `PUBLIC_UNIFIED_ORIGIN=${nodeOrigin}`,
  ...(OF_NATIVE_VAULT === "1"
    ? []
    : [
        `PUBLIC_IDP_BASE_URL=${nodeOrigin}/idp`,
        `PUBLIC_DEVICE_BASE_URL=${nodeOrigin}/device`,
        `PUBLIC_STORAGE_BASE_URL=${nodeOrigin}/storage`,
        `PUBLIC_STORAGE_URL=${nodeOrigin}/storage`,
      ]),
].join("\n");
