import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "../../../");

const { OF_SYNC_PORT_BASE, OF_NATIVE_VAULT } = process.env;
const basePort = Number(OF_SYNC_PORT_BASE ?? "18420");

export const nodePort = basePort;
export const managementPort = basePort + 1;
export const passwordManagerPort = basePort + 2;
export const joinedNodePort = basePort + 3;
export const joinedManagementPort = basePort + 4;

function origin(name: string): string {
  const value = process.env[`OF_SYNC_${name}_ORIGIN`];
  if (!value) throw new Error("Start the browser tests with the package test script");
  return value;
}

export const nodeOrigin = origin("NODE");
export const joinedNodeOrigin = origin("JOINED_NODE");
export const managementOrigin = origin("MANAGEMENT");
export const joinedManagementOrigin = origin("JOINED_MANAGEMENT");
export const passwordManagerOrigin = origin("APP");
export const dataRoot = resolve(repositoryRoot, ".tmp/password-manager-real-sync");
export const nodeConfig = resolve(repositoryRoot, "config/unified/config.yaml");

export const syncAppEnv = {
  PUBLIC_UNIFIED_ORIGIN: nodeOrigin,
  PUBLIC_STUN_SERVERS: "none",
  PUBLIC_NODE_SETUP_URL: `${managementOrigin}/setup`,
  ...(OF_NATIVE_VAULT === "1"
    ? {}
    : {
        PUBLIC_IDP_BASE_URL: `${nodeOrigin}/idp`,
        PUBLIC_DEVICE_BASE_URL: `${nodeOrigin}/device`,
        PUBLIC_STORAGE_BASE_URL: `${nodeOrigin}/storage`,
        PUBLIC_STORAGE_URL: `${nodeOrigin}/storage`,
      }),
};
