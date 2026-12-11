import {
  type ApplicationSdk,
  createBrowserApplicationSdk,
  NodeSetupRequiredError,
} from "@ofsdk/sdk";
import { resolve } from "$app/paths";
import { env } from "$env/dynamic/public";
import { LoggerStore, loggerHistoryRecords, validateLoggerDatabase } from "$lib/store/logger";
import {
  attachFileSystemSync,
  detachFileSystemSync,
  type FileSystemSyncStatus,
  fileSystemSyncStatus,
} from "$lib/sync/file-system";

type Attachment = ReturnType<ApplicationSdk["attachSqlDatabase"]>;
type Status = "idle" | "connecting" | "syncing" | "synced" | "error";
type Connection = {
  generation: number;
  store?: LoggerStore;
  attachment?: Attachment;
  attaching?: Promise<void>;
};

let sdkPromise: Promise<ApplicationSdk> | undefined;
let startup: Promise<void> | undefined;
let connection: Connection | undefined;
let authenticated = $state(false);
let status = $state<Status>("idle");
let error = $state<string | null>(null);
let logoutError = $state<string | null>(null);
let setupUrl = $state<string | null>(null);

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
    name: "Logger",
    onSyncStatus(next) {
      if (connection?.store?.databaseName === next.databaseName) status = next.status;
    },
  })
    .then((sdk) => {
      sdk.subscribe((session) => {
        authenticated = session.status === "authenticated";
        if (authenticated && connection?.generation === session.generation) return;
        const previous = connection;
        connection = undefined;
        status = "idle";
        if (previous) {
          // Detach synchronization only. Local Logs, Entries, Attachment
          // metadata, and File System content are never deleted on sign-out.
          void previous.attaching
            ?.then(() => previous.attachment?.detach())
            .catch((cause: unknown) => {
              console.error("Could not detach Logger synchronization", cause);
            });
          void detachFileSystemSync().catch((cause: unknown) => {
            console.error("Could not detach Logger File System synchronization", cause);
          });
        }
        if (authenticated) {
          const next: Connection = { generation: session.generation };
          connection = next;
          next.attaching = attach(sdk, next);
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

async function attach(sdk: ApplicationSdk, current: Connection) {
  status = "connecting";
  let store: LoggerStore | undefined;
  try {
    store = await LoggerStore.open();
    if (connection !== current) {
      store.close();
      return;
    }
    current.store = store;
    current.attachment = sdk.attachSqlDatabase({
      database: store.database,
      records: loggerHistoryRecords,
      validate: validateLoggerDatabase,
    });
    const subject = sdk.session.identity?.subject;
    if (subject) void attachFileSystemSync(sdk, subject);
  } catch {
    if (connection === current) status = "error";
    if (current.store === store) current.store = undefined;
    store?.close();
  }
}

function showAuthError(cause: unknown, fallback: string) {
  if (cause instanceof NodeSetupRequiredError) {
    const { PUBLIC_NODE_SETUP_URL = "https://of.localhost:1355/setup" } = env;
    setupUrl = PUBLIC_NODE_SETUP_URL;
    error = "Finish Node setup before signing in to sync. You can still use local Logs.";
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
  get fileSystemSyncStatus(): FileSystemSyncStatus {
    return fileSystemSyncStatus();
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
    let failed = false;
    try {
      await (await getSdk()).signout();
    } catch {
      failed = true;
    }
    if (failed) {
      logoutError =
        "Sign-out is incomplete. Check browser storage and retry sign-out. Local Logs are still available.";
    } else {
      logoutError = null;
      error = null;
    }
  },
};
