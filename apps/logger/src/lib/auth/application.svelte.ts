import {
  type ApplicationSdk,
  checkNodeHealth,
  createBrowserApplicationSdk,
  type DeviceSync,
  type DeviceSyncStatus,
  defaultSignalingUrl,
  NodeSetupRequiredError,
  parseStunServers,
  type Session,
  type SqlNamedSyncStatus,
} from "@ofsdk/sdk";
import { deviceChannelStatus, unifiedSignalingUrl } from "@ofsdk/ui";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { env } from "$env/dynamic/public";
import { app, imagesName, recordsName } from "$lib/app";
import { loggerState } from "$lib/state/logger.svelte";
import { notifications } from "$lib/state/notifications.svelte";
import { openAttachmentsFileSystem } from "$lib/store/attachments";
import {
  type LoggerStore,
  loggerHistoryRecords,
  migrateLoggerDatabase,
  validateLoggerDatabase,
} from "$lib/store/logger";
import {
  accountLabelOf,
  accountScopeOf,
  commitAccountWorkspace,
  type LoggerAccountBinding,
  planAccountWorkspace,
  readActiveWorkspace,
} from "$lib/store/workspace";
import {
  clearNodeOrigin,
  loadNodeOrigin,
  nodeOrigin as resolveNodeOrigin,
  saveNodeOrigin,
} from "./node-origin";

type Attachment = ReturnType<ApplicationSdk["attachSqlDatabase"]>;
/** Settles when the latest run has opened its workspace. */
type WorkspaceSettlement = PromiseWithResolvers<void> & { settled: boolean };

let deviceStatus = $state.raw<DeviceSyncStatus | undefined>(undefined);
let settlement = newSettlement();
/** Tells other tabs that this profile uses another workspace. */
const workspaceTabs = new BroadcastChannel(app.name("workspace"));
workspaceTabs.onmessage = () => restartSync();
let sdkPromise: Promise<ApplicationSdk> | undefined;
let startup: Promise<void> | undefined;
let cloudGeneration: number | undefined;
let cloudDatabase: string | undefined;
let currentSession = $state.raw<Session | undefined>(undefined);
let authenticated = $state(false);
let accountSwitchNotice = $state<string | null>(null);
const workspaceAccount = $derived(loggerState.workspace?.account);
const activeAccountLabel = $derived(
  authenticated && currentSession
    ? currentSession.identity
      ? accountLabelOf(currentSession)
      : workspaceAccount?.label
    : undefined
);
type CloudStatus = SqlNamedSyncStatus["status"];
let recordStatus = $state<CloudStatus>("idle");
let imageStatus = $state<CloudStatus>("idle");
const syncError = $derived(
  recordStatus === "error"
    ? imageStatus === "error"
      ? "Records and images need sync"
      : "Records need sync"
    : imageStatus === "error"
      ? "Images need sync"
      : undefined
);
function combineStatus(records: CloudStatus, images: CloudStatus): CloudStatus {
  if (records === "error" || images === "error") return "error";
  if (records === "syncing" || images === "syncing") return "syncing";
  if (records === "connecting" || images === "connecting") return "connecting";
  if (records === "synced" && images === "synced") return "synced";
  return "idle";
}

const syncStatus = $derived(combineStatus(recordStatus, imageStatus));
let imageRevision = $state(0);
let error = $state<string | null>(null);
let logoutError = $state<string | null>(null);
let setupUrl = $state<string | null>(null);

/** The server that the User saved or that this build supplies. */
function configuredOrigin() {
  return resolveNodeOrigin(env["PUBLIC_UNIFIED_ORIGIN"]);
}

function getSdk() {
  // A session in progress keeps its server, also after another tab removes the saved one.
  if (sdkPromise) return sdkPromise;
  const nodeOrigin = configuredOrigin();
  if (!nodeOrigin) {
    return Promise.reject(new Error("Save a Sync Server URL in Settings, then sign in."));
  }
  const {
    PUBLIC_IDP_BASE_URL: idpBaseUrl,
    PUBLIC_STORAGE_BASE_URL,
    PUBLIC_STORAGE_URL = PUBLIC_STORAGE_BASE_URL,
    PUBLIC_OIDC_CLIENT_ID: clientId,
    PUBLIC_OIDC_APPLICATION_URI: applicationUri,
    PUBLIC_OIDC_REDIRECT_URI: redirectUri = new URL(resolve("/callback"), location.origin).href,
    PUBLIC_OIDC_SCOPES: scopes,
  } = env;
  sdkPromise = createBrowserApplicationSdk({
    nodeOrigin,
    ...(idpBaseUrl === undefined ? {} : { idpBaseUrl }),
    ...(PUBLIC_STORAGE_URL === undefined ? {} : { storageBaseUrl: PUBLIC_STORAGE_URL }),
    ...(clientId === undefined ? {} : { clientId }),
    ...(applicationUri === undefined ? {} : { applicationUri }),
    ...(scopes === undefined ? {} : { scopes }),
    redirectUri,
    name: "Logger",
    onSyncStatus(next) {
      if (cloudDatabase !== next.databaseName) return;
      recordStatus = next.status;
      if (next.status === "error") console.warn("Logger record sync failed", next.error.message);
    },
  })
    .then((sdk) => {
      sdk.subscribe((session) => {
        currentSession = session;
        authenticated = session.status === "authenticated";
        if (!authenticated) accountSwitchNotice = null;
        const next = authenticated ? session.generation : undefined;
        if (cloudGeneration === next) return;
        if (
          !deviceStatus?.room &&
          authenticated &&
          session.identity &&
          loggerState.workspace?.account !== undefined &&
          accountScopeOf(session.identity, sdk.storageBaseUrl) !==
            loggerState.workspace.account.scope
        ) {
          loggerState.beginWorkspaceSwitch();
        }
        cloudGeneration = next;
        if (!deviceStatus?.room) restartSync();
      });
      return sdk;
    })
    .catch((cause: unknown) => {
      sdkPromise = undefined;
      throw cause;
    });
  return sdkPromise;
}

function untilStopped(signal: AbortSignal): Promise<void> {
  if (signal.aborted) return Promise.resolve();
  return new Promise((resolve) =>
    signal.addEventListener("abort", () => resolve(), { once: true })
  );
}

function applyWorkspaceSwitchUi(
  previousAccount: LoggerAccountBinding | undefined,
  nextAccount: LoggerAccountBinding | undefined
) {
  imageRevision += 1;
  if (previousAccount && nextAccount && previousAccount.scope !== nextAccount.scope) {
    const from = previousAccount.label;
    const to = nextAccount.label;
    accountSwitchNotice = `Switched local data from ${from} to ${to}. ${from}’s local logs and images remain stored separately in this browser.`;
    notifications.add("Account switched", accountSwitchNotice, "info");
  } else {
    accountSwitchNotice = null;
  }
  if (typeof location !== "undefined" && location.pathname.startsWith(resolve("/logs/"))) {
    void goto(resolve("/"), { replaceState: true });
  }
}

/** Opens the account workspace, then syncs it with Storage until the signal aborts. */
async function runStorage(signal: AbortSignal) {
  const session = currentSession;
  if (!authenticated || !sdkPromise) {
    try {
      const previousAccount = loggerState.workspace?.account;
      const workspace = await readActiveWorkspace();
      signal.throwIfAborted();
      const { switched } = await loggerState.openWorkspace(workspace);
      if (switched) applyWorkspaceSwitchUi(previousAccount, workspace.account);
      settle(signal);
    } catch (cause) {
      settle(signal, cause);
    }
    return;
  }
  const sdk = await sdkPromise;
  signal.throwIfAborted();
  if (session?.status !== "authenticated" || !session.identity) {
    settle(signal, new Error("Authenticated session is missing verified identity."));
    return;
  }
  if (sdk.session.status !== "authenticated" || sdk.session.generation !== session.generation) {
    return;
  }
  let store: LoggerStore;
  try {
    const planned = await planAccountWorkspace({
      scope: accountScopeOf(session.identity, sdk.storageBaseUrl),
      label: accountLabelOf(session),
    });
    signal.throwIfAborted();
    const previousAccount =
      planned.previousAccount ??
      (loggerState.workspace?.account?.scope !== planned.workspace.account?.scope
        ? loggerState.workspace?.account
        : undefined);
    const opened = await loggerState.openWorkspace(planned.workspace);
    signal.throwIfAborted();
    if (sdk.session.status !== "authenticated" || sdk.session.generation !== session.generation) {
      return;
    }
    await commitAccountWorkspace(planned.workspace);
    if (planned.switched || opened.switched) {
      applyWorkspaceSwitchUi(previousAccount, planned.workspace.account);
    }
    if (planned.changed) {
      workspaceTabs.postMessage("refresh");
    }
    store = opened.store;
    settle(signal);
  } catch (cause) {
    settle(signal, cause);
    return;
  }
  let records: Attachment | undefined;
  let images: ReturnType<ApplicationSdk["attachFileSystem"]> | undefined;
  recordStatus = "connecting";
  imageStatus = "connecting";
  try {
    signal.throwIfAborted();
    cloudDatabase = store.databaseName;
    records = sdk.attachSqlDatabase({
      database: store.database,
      creationKey: recordsName,
      records: loggerHistoryRecords,
      migrate: migrateLoggerDatabase,
      validate: validateLoggerDatabase,
    });
    try {
      const fileSystem = await openAttachmentsFileSystem(store.fileSystemName);
      signal.throwIfAborted();
      images = sdk.attachFileSystem({
        fileSystem,
        name: imagesName,
        onStatus(next) {
          if (signal.aborted) return;
          imageStatus = next.status;
          if (next.status === "error") {
            imageRevision += 1;
            console.warn("Logger image sync failed", next.error.message);
          }
        },
        onSync() {
          if (!signal.aborted) imageRevision += 1;
        },
      });
    } catch (cause) {
      if (!signal.aborted) {
        imageStatus = "error";
        console.warn("Logger image sync is unavailable", cause);
      }
    }
    await untilStopped(signal);
  } catch (cause) {
    if (!signal.aborted) {
      recordStatus = "error";
      imageStatus = "idle";
      console.warn("Logger record sync is unavailable", cause);
    }
  } finally {
    cloudDatabase = undefined;
    if (signal.aborted) {
      recordStatus = "idle";
      imageStatus = "idle";
    }
    await Promise.allSettled([records?.detach(), images?.detach()]);
  }
}

function newSettlement(): WorkspaceSettlement {
  const deferred = Promise.withResolvers<void>();
  deferred.promise.catch(() => {});
  return { ...deferred, settled: false };
}

/** A replaced run leaves the settlement to its successor. */
function settle(signal: AbortSignal | undefined, cause?: unknown) {
  if (signal?.aborted || settlement.settled) return;
  settlement.settled = true;
  if (cause === undefined) settlement.resolve();
  else settlement.reject(cause);
}

function restartSync() {
  if (settlement.settled) settlement = newSettlement();
  deviceSync.refresh();
}

/** Device sync decides which exchange runs: the bound Room, or Storage without one. */
const deviceSync: DeviceSync = app.syncDevices({
  signalingUrl: () =>
    unifiedSignalingUrl(configuredOrigin()) || env["PUBLIC_SIGNALING_URL"] || defaultSignalingUrl,
  stunServers: parseStunServers(env["PUBLIC_STUN_SERVERS"]),
  async open(_room, signal) {
    const store = await loggerState.start();
    settle(signal);
    return {
      sql: [
        {
          database: store.database,
          records: loggerHistoryRecords,
          migrate: migrateLoggerDatabase,
          validate: validateLoggerDatabase,
        },
      ],
      files: [
        {
          name: "images",
          fileSystem: () => openAttachmentsFileSystem(store.fileSystemName),
          onSync() {
            imageRevision += 1;
          },
        },
      ],
    };
  },
  async unpaired(signal) {
    try {
      await runStorage(signal);
    } finally {
      settle(signal);
    }
  },
});
deviceSync.watch((next) => {
  deviceStatus = next;
  if (next.error) settle(undefined, next.error);
});

function showAuthError(cause: unknown, fallback: string) {
  if (cause instanceof NodeSetupRequiredError) {
    setupUrl = env["PUBLIC_NODE_SETUP_URL"] ?? null;
    error = "Finish Node setup before signing in to sync. You can still use local Logs.";
  } else {
    setupUrl = null;
    error = cause instanceof Error ? cause.message : fallback;
  }
}

function restore() {
  startup ??= (async () => {
    if (await deviceSync.room()) return;
    const origin = configuredOrigin();
    if (!origin) return;
    error = null;
    setupUrl = null;
    const sdk = await getSdk();
    try {
      await checkNodeHealth(origin);
    } catch (cause) {
      // Local records stay usable; report the Node once, without blocking startup.
      notifications.add(
        "Node unreachable",
        cause instanceof Error
          ? cause.message
          : "Could not reach the Node this browser signs in to.",
        "error"
      );
    }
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
  get activeAccountLabel() {
    return activeAccountLabel;
  },
  get workspaceAccount() {
    return workspaceAccount;
  },
  get workspaceReady() {
    return loggerState.workspace !== undefined;
  },
  get accountSwitchNotice() {
    return accountSwitchNotice;
  },
  get syncParts() {
    if (deviceStatus?.room) {
      const state = (kind: "sql" | "files") =>
        deviceStatus?.stores.find((store) => store.kind === kind)?.state ?? "idle";
      return { Records: state("sql"), Images: state("files") };
    }
    return authenticated ? { Records: recordStatus, Images: imageStatus } : undefined;
  },
  get syncStatus() {
    return syncStatus;
  },
  get syncError() {
    return syncError;
  },
  get imageRevision() {
    return imageRevision;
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
  deviceSync,
  /** Whether this profile syncs with devices in a Room instead of with Storage. */
  get usesDevices() {
    return deviceStatus?.room !== undefined;
  },
  get deviceStatus() {
    return deviceChannelStatus(deviceStatus);
  },
  get nodeOrigin() {
    return configuredOrigin();
  },
  get nodeOriginOverridden() {
    return loadNodeOrigin() !== undefined;
  },
  setNodeOrigin(value: string) {
    if (authenticated) throw new Error("Sign out before changing the Node URL.");
    saveNodeOrigin(value);
    sdkPromise = undefined;
    startup = undefined;
    error = null;
    setupUrl = null;
    restartSync();
  },
  resetNodeOrigin() {
    if (authenticated) throw new Error("Sign out before changing the Node URL.");
    clearNodeOrigin();
    sdkPromise = undefined;
    startup = undefined;
    error = null;
    setupUrl = null;
    restartSync();
  },
  retrySync: restartSync,
  restore,
  async signin() {
    await restore();
    if (deviceStatus?.room || logoutError || authenticated || !sdkPromise) return;
    error = null;
    setupUrl = null;
    try {
      if (!(await deviceSync.room())) await (await getSdk()).signin();
    } catch (cause) {
      showAuthError(cause, "Could not start sign-in.");
    }
  },
  async handleSigninCallback(url: URL) {
    if (await deviceSync.room()) throw new Error("This browser profile uses device sync.");
    const sdk = await getSdk();
    await sdk.handleSigninCallback(url);
    if (await deviceSync.room()) {
      await sdk.signout().catch(() => {});
      throw new Error("This browser profile uses device sync.");
    }
    await settlement.promise;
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
      accountSwitchNotice = null;
    }
  },
};
