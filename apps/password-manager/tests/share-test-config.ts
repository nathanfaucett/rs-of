import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "../../../");

const { PORTLESS_PORT, OF_SYNC_PORT_BASE } = process.env;
const proxyPort = PORTLESS_PORT ?? "1355";
const basePort = Number(OF_SYNC_PORT_BASE ?? "18620");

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

/** The composition root. The app env file lives in its own directory, clear of this data. */
export const shareDataRoot = resolve(repositoryRoot, ".tmp/password-manager-real-share");
export const shareAppEnvDir = resolve(repositoryRoot, ".tmp/password-manager-real-share-env");

/** The two Users the Installation gets: the vault owner, and the member it invites. */
export const ownerUsername = "share-owner";
export const memberUsername = "share-member";
export const memberEmail = "share-member@local.test";

/** The service bases the password-manager dev server reads for this composition. */
export const appEnvContents = [
  `PUBLIC_UNIFIED_ORIGIN=${nodeOrigin}`,
  "PUBLIC_STUN_SERVERS=none",
  `PUBLIC_IDP_BASE_URL=${nodeOrigin}/idp`,
  `PUBLIC_DEVICE_BASE_URL=${nodeOrigin}/device`,
  `PUBLIC_STORAGE_BASE_URL=${nodeOrigin}/storage`,
  `PUBLIC_STORAGE_URL=${nodeOrigin}/storage`,
].join("\n");
