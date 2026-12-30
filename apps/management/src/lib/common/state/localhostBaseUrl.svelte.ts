import {
  Configuration,
  DefaultApi,
  OwnerSetupApi,
  Configuration as SetupConfiguration,
} from "@ofsdk/idp-client";
import { createStorage } from "@ofsdk/svelte-headless";
import { invoke } from "@tauri-apps/api/core";
import { isManagementHost } from "$lib/common/util/managementHost";

const localhostBaseUrl = createStorage<string | null>("localhost-base-url", null);
let baseUrlLoadPromise: Promise<string | null> | null = null;

const MAX_ATTEMPTS = 300;
const RETRY_DELAY_MS = 100;

function wait(delayMs: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, delayMs));
}

async function isLocalhostListenerAvailable(
  baseUrl: string,
  fetchApi: typeof fetch
): Promise<boolean> {
  try {
    await new DefaultApi(new Configuration({ basePath: `${baseUrl}/idp`, fetchApi })).healthRaw();
    return true;
  } catch {}
  try {
    const status = await new OwnerSetupApi(
      new SetupConfiguration({
        basePath: `${baseUrl}/idp`,
        fetchApi,
      })
    ).ownerSetupStatus();
    return status.stage === "installation";
  } catch {
    return false;
  }
}

export function getLocalhostBaseUrlCached(): string | null {
  return localhostBaseUrl.item;
}

export async function loadLocalhostBaseUrl(fetchApi: typeof fetch = fetch): Promise<string | null> {
  if (!isManagementHost()) {
    return null;
  }

  if (baseUrlLoadPromise !== null) {
    return baseUrlLoadPromise;
  }

  baseUrlLoadPromise = (async () => {
    for (let attempt = 0; attempt < MAX_ATTEMPTS; attempt += 1) {
      try {
        const baseUrl = await invoke<string>("get_localhost_server_base_url");
        const normalized = baseUrl.trim();
        if (normalized && (await isLocalhostListenerAvailable(normalized, fetchApi))) {
          localhostBaseUrl.item = normalized;
          return normalized;
        }
      } catch {
        // Continue retry loop while startup is still in progress.
      }

      await wait(RETRY_DELAY_MS);
    }

    return null;
  })().finally(() => {
    baseUrlLoadPromise = null;
  });

  return baseUrlLoadPromise;
}

export async function ensureLocalhostBaseUrl(fetchApi: typeof fetch = fetch): Promise<string> {
  const baseUrl = await loadLocalhostBaseUrl(fetchApi);
  if (!baseUrl) {
    throw new Error("Localhost server URL is not available yet");
  }
  return baseUrl;
}
