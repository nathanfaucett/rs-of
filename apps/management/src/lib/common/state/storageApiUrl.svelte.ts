import { createStorage } from "@ofsdk/svelte-headless";
import { env } from "$env/dynamic/public";
import { configuredServiceUrl } from "./serviceApi";

const storageApiUrl = createStorage<string | null>(
  "storage-api-url",
  configuredServiceUrl(env["PUBLIC_STORAGE_BASE_URL"] ?? env["PUBLIC_UNIFIED_ORIGIN"], "storage") ??
    null
);

export function getStorageApiUrl(): string | null {
  return storageApiUrl.item;
}
export function setStorageApiUrl(base: string): void {
  storageApiUrl.item = base;
}
