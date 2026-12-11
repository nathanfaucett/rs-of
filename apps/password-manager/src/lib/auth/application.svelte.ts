import {
  type ApplicationSdk,
  createBrowserApplicationSdk,
  NodeSetupRequiredError,
} from "@ofsdk/sdk";
import { resolve } from "$app/paths";
import { env } from "$env/dynamic/public";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import { syncCoordinator } from "$lib/vault/sync-coordinator.svelte";

let sdkPromise: Promise<ApplicationSdk> | undefined;
let startup: Promise<void> | undefined;
let signingOut: Promise<void> | undefined;
let backupLogin = new AbortController();
let authenticated = $state(false);
let error = $state<string | null>(null);
let logoutError = $state<string | null>(null);
const backupOnlyKey = "password-manager:backup-only-sign-in";
let setupUrl = $state<string | null>(null);
const cleanupError =
  "Sign-out is incomplete. Check browser storage and retry sign-out. Local vaults are still available.";

function getSdk() {
  const {
    PUBLIC_UNIFIED_ORIGIN = "https://unified.localhost:1355",
    PUBLIC_IDP_BASE_URL: idpBaseUrl,
    PUBLIC_STORAGE_BASE_URL,
    PUBLIC_STORAGE_URL = PUBLIC_STORAGE_BASE_URL,
    PUBLIC_OIDC_CLIENT_ID: clientId,
    PUBLIC_OIDC_APPLICATION_URI: applicationUri,
    PUBLIC_OIDC_REDIRECT_URI: redirectUri = new URL(resolve("/callback"), location.origin).href,
    PUBLIC_OIDC_SCOPES: scopes,
  } = env;
  sdkPromise ??= createBrowserApplicationSdk({
    nodeOrigin: PUBLIC_UNIFIED_ORIGIN,
    ...(idpBaseUrl === undefined ? {} : { idpBaseUrl }),
    ...(PUBLIC_STORAGE_URL === undefined ? {} : { storageBaseUrl: PUBLIC_STORAGE_URL }),
    ...(clientId === undefined ? {} : { clientId }),
    ...(applicationUri === undefined ? {} : { applicationUri }),
    ...(scopes === undefined ? {} : { scopes }),
    redirectUri,
    name: "Password Manager",
    onSyncStatus: syncCoordinator.reportStorageStatus,
  })
    .then((sdk) => {
      sdk.subscribe((session) => {
        authenticated = session.status === "authenticated";
        if (signingOut !== undefined) return;
        void syncCoordinator
          .updateStorageSession(
            sdk,
            authenticated && localStorage.getItem(backupOnlyKey) !== "1"
              ? session.generation
              : undefined,
            vaultStateModule.showVaultSelector
          )
          .catch((cause: unknown) => {
            console.error("Could not finish synchronization cleanup", cause);
            if (!authenticated) logoutError = cleanupError;
          });
      });
      return sdk;
    })
    .catch((cause: unknown) => {
      sdkPromise = undefined;
      throw cause;
    });
  return sdkPromise;
}

function showAuthError(cause: unknown, fallback: string) {
  if (cause instanceof NodeSetupRequiredError) {
    const { PUBLIC_NODE_SETUP_URL = "https://of.localhost:1355/setup" } = env;
    setupUrl = PUBLIC_NODE_SETUP_URL;
    error = "Finish Node setup before signing in to sync. You can still use local vaults.";
  } else {
    setupUrl = null;
    error = cause instanceof Error ? cause.message : fallback;
  }
}

function restore() {
  startup ??= (async () => {
    const sdk = await getSdk();
    try {
      await sdk.restore();
    } catch (cause) {
      if (sdk.session.status === "ended") {
        logoutError =
          "Could not restore sign-in. Retry sign-out to confirm that saved credentials are clear.";
      }
      throw cause;
    }
  })().catch((cause: unknown) => {
    startup = undefined;
    showAuthError(cause, "Could not restore sign-in.");
  });
  return startup;
}

export const application = {
  get isAuthenticated() {
    return authenticated;
  },
  get syncError() {
    return syncCoordinator.error;
  },
  get syncStatus() {
    return syncCoordinator.status;
  },
  get error() {
    return error;
  },
  get logoutError() {
    return logoutError;
  },
  get setupUrl() {
    return setupUrl;
  },
  restore,
  async signin(backupOnly = false) {
    await restore();
    if (signingOut !== undefined || logoutError || authenticated || !sdkPromise) return;
    error = null;
    setupUrl = null;
    try {
      if (backupOnly) localStorage.setItem(backupOnlyKey, "1");
      else localStorage.removeItem(backupOnlyKey);
      await (await getSdk()).signin();
    } catch (cause) {
      showAuthError(cause, "Could not start sign-in.");
    }
  },
  async handleSigninCallback(url: URL) {
    const sdk = await getSdk();
    if (signingOut !== undefined) throw new Error("Wait for sign-out to finish before signing in.");
    await sdk.handleSigninCallback(url);
    startup = Promise.resolve();
  },
  async chainTrustBackup(
    action: "backup" | "restore",
    input: string,
    phrase: string,
    consent: boolean,
    signal: AbortSignal
  ) {
    if (signingOut !== undefined || !authenticated) throw new Error("Sign in first.");
    const active = AbortSignal.any([signal, backupLogin.signal]);
    const sdk = await getSdk();
    const { runChainTrustBackup } = await import("$lib/vault/chain-trust-backup");
    active.throwIfAborted();
    return runChainTrustBackup(sdk, action, input, phrase, consent, active);
  },
  signout() {
    backupLogin.abort();
    backupLogin = new AbortController();
    signingOut ??= (async () => {
      const clearSession = vaultStateModule.showVaultSelector().finally(async () => {
        await (await getSdk()).signout();
      });
      const results = await Promise.allSettled([clearSession, syncCoordinator.stop()]);
      if (results.some((result) => result.status === "rejected")) {
        logoutError = cleanupError;
      } else {
        logoutError = null;
        error = null;
      }
    })().finally(() => {
      signingOut = undefined;
    });
    return signingOut;
  },
};
