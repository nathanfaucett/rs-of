import {
  type ApplicationSdk,
  createBrowserApplicationSdk,
  NodeSetupRequiredError,
} from "@ofsdk/sdk";
import { resolve } from "$app/paths";
import { env } from "$env/dynamic/public";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import { vaultHistoryRecords } from "$lib/vault/history-records";
import { openSharedDatabase, SHARED_DB_NAME } from "$lib/vault/storage/shared-database";
import { validateVaultDatabase } from "$lib/vault/storage/validate-vault-database";

type Attachment = ReturnType<ApplicationSdk["attachSqlDatabase"]>;
type Database = Awaited<ReturnType<typeof openSharedDatabase>>;
type Status = "idle" | "connecting" | "syncing" | "synced" | "error";
type Connection = { generation: number; database?: Database; attachment?: Attachment };

let sdkPromise: Promise<ApplicationSdk> | undefined;
let startup: Promise<void> | undefined;
let connection: Connection | undefined;
let authenticated = $state(false);
let status = $state<Status>("idle");
let error = $state<string | null>(null);
let logoutError = $state<string | null>(null);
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
  })
    .then((sdk) => {
      sdk.subscribe((session) => {
        authenticated = session.status === "authenticated";
        if (authenticated && connection?.generation === session.generation) return;
        const previous = connection;
        connection = undefined;
        status = "idle";
        if (previous) {
          void release(previous);
          void vaultStateModule.showVaultSelector();
        }
        if (authenticated) {
          const next = { generation: session.generation };
          connection = next;
          void attach(sdk, next);
        }
      });
      return sdk;
    })
    .catch((cause: unknown) => {
      sdkPromise = undefined;
      throw cause;
    });
  return sdkPromise;
}

async function release(previous: Connection) {
  try {
    await previous.attachment?.detach();
  } catch (cause) {
    console.error("Could not detach vault sync", cause);
  } finally {
    previous.database?.close();
  }
}

async function attach(sdk: ApplicationSdk, current: Connection) {
  status = "connecting";
  try {
    const database = await openSharedDatabase();
    if (connection !== current) {
      database.close();
      return;
    }
    current.database = database;
    current.attachment = sdk.attachSqlDatabase({
      database,
      name: SHARED_DB_NAME,
      records: vaultHistoryRecords,
      validate: validateVaultDatabase,
      onStatus(next) {
        if (connection === current) status = next.status;
      },
      onLocalChange() {
        if (connection === current) vaultStateModule.refreshAfterSync();
      },
    });
  } catch {
    if (connection === current) status = "error";
    await release(current);
  }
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
  get syncStatus() {
    return status;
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
  async signin() {
    await restore();
    if (logoutError || authenticated || !sdkPromise) return;
    error = null;
    setupUrl = null;
    try {
      await (await getSdk()).signin();
    } catch (cause) {
      showAuthError(cause, "Could not start sign-in.");
    }
  },
  async handleSigninCallback(url: URL) {
    await (await getSdk()).handleSigninCallback(url);
    startup = Promise.resolve();
  },
  async signout() {
    try {
      await (await getSdk()).signout();
      logoutError = null;
      error = null;
    } catch {
      logoutError = cleanupError;
    }
  },
};
