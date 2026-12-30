import {
  type ApplicationSdk,
  checkNodeHealth,
  createBrowserApplicationSdk,
  createRoomPhrase,
  type DirectSyncScope,
  type DirectSyncSession,
  fileSystemPeer,
  getBrowserPeerStore,
  NodeSetupRequiredError,
  type PeerConnection,
  type PeerStoreSettings,
  type Session,
  type SqlNamedSyncStatus,
  startDirectSyncSession,
  watchFileSystemSync,
} from "@ofsdk/sdk";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { env } from "$env/dynamic/public";
import {
  claimLoggerSyncMode,
  clearLoggerSyncMode,
  type LoggerSyncMode,
  loggerRoomLock,
  readLoggerSyncMode,
  restartLoggerSyncMode,
  saveDeviceSettings,
} from "$lib/devices/sync-binding";
import { attachmentsRoot } from "$lib/domain/attachment";
import { loggerState } from "$lib/state/logger.svelte";
import { notifications } from "$lib/state/notifications.svelte";
import { openAttachmentsFileSystem } from "$lib/store/attachments";
import {
  LOGGER_DATABASE_NAME,
  type LoggerStore,
  loggerHistoryRecords,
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

type WorkspaceSettlement = {
  resolve: () => void;
  reject: (cause: unknown) => void;
};
type Attachment = ReturnType<ApplicationSdk["attachSqlDatabase"]>;
type Status = "idle" | "connecting" | "syncing" | "synced" | "error" | "signaling";
let direct = $state.raw<DirectSyncSession | undefined>(undefined);
let roomEvents: BroadcastChannel | undefined;
let roomRun: AbortController | undefined;
let activeRoom: Promise<void> | undefined;
let workspaceSettled: Promise<void> = Promise.resolve();
let roomNeedsRepair = $state(false);
let mode = $state.raw<LoggerSyncMode | undefined>(undefined);
let directStatus = $state<Status>("idle");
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
let roomRecords = $state<CloudStatus>("idle");
let roomImages = $state<CloudStatus>("idle");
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

function getSdk() {
  const {
    PUBLIC_UNIFIED_ORIGIN,
    PUBLIC_IDP_BASE_URL: idpBaseUrl,
    PUBLIC_STORAGE_BASE_URL,
    PUBLIC_STORAGE_URL = PUBLIC_STORAGE_BASE_URL,
    PUBLIC_OIDC_CLIENT_ID: clientId,
    PUBLIC_OIDC_APPLICATION_URI: applicationUri,
    PUBLIC_OIDC_REDIRECT_URI: redirectUri = new URL(resolve("/callback"), location.origin).href,
    PUBLIC_OIDC_SCOPES: scopes,
  } = env;
  sdkPromise ??= createBrowserApplicationSdk({
    nodeOrigin: resolveNodeOrigin(PUBLIC_UNIFIED_ORIGIN),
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
          !mode &&
          authenticated &&
          session.identity &&
          loggerState.workspace?.account !== undefined &&
          accountScopeOf(session.identity, sdk.storageBaseUrl) !==
            loggerState.workspace.account.scope
        ) {
          loggerState.beginWorkspaceSwitch();
        }
        cloudGeneration = next;
        if (!mode) retryRoom();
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

async function runStorage(signal: AbortSignal, settleWorkspace: WorkspaceSettlement) {
  const session = currentSession;
  if (!authenticated || !sdkPromise) {
    try {
      const previousAccount = loggerState.workspace?.account;
      const workspace = await readActiveWorkspace();
      signal.throwIfAborted();
      const { switched } = await loggerState.openWorkspace(workspace);
      if (switched) applyWorkspaceSwitchUi(previousAccount, workspace.account);
      settleWorkspace.resolve();
    } catch (cause) {
      if (!signal.aborted) settleWorkspace.reject(cause);
    }
    return;
  }
  const sdk = await sdkPromise;
  signal.throwIfAborted();
  if (session?.status !== "authenticated" || !session.identity) {
    if (!signal.aborted) {
      settleWorkspace.reject(new Error("Authenticated session is missing verified identity."));
    }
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
      roomChannel().postMessage("refresh");
    }
    store = opened.store;
    settleWorkspace.resolve();
  } catch (cause) {
    if (!signal.aborted) settleWorkspace.reject(cause);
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
      creationKey: LOGGER_DATABASE_NAME,
      records: loggerHistoryRecords,
      validate: validateLoggerDatabase,
    });
    try {
      const fileSystem = await openAttachmentsFileSystem(store.fileSystemName);
      signal.throwIfAborted();
      images = sdk.attachFileSystem({
        fileSystem,
        name: attachmentsRoot,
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
    await Promise.allSettled([records?.detach(), images?.detach()]);
  }
}

function roomChannel() {
  if (!roomEvents) {
    roomEvents = new BroadcastChannel(loggerRoomLock);
    roomEvents.onmessage = () => retryRoom();
  }
  return roomEvents;
}

async function loadSyncMode() {
  const bound = await readLoggerSyncMode();
  if (!roomRun) {
    mode = bound;
    retryRoom();
  }
  return bound;
}

function retryRoom() {
  cloudDatabase = undefined;
  recordStatus = "idle";
  imageStatus = "idle";
  roomRun?.abort();
  const run = new AbortController();
  roomRun = run;
  let settled = false;
  let resolvePromise = () => {};
  let rejectPromise: (cause: unknown) => void = () => {};
  workspaceSettled = new Promise<void>((resolve, reject) => {
    resolvePromise = resolve;
    rejectPromise = reject;
  });
  workspaceSettled.catch(() => {});
  const settleWorkspace: WorkspaceSettlement = {
    resolve() {
      if (settled) return;
      settled = true;
      resolvePromise();
    },
    reject(cause) {
      if (settled) return;
      settled = true;
      rejectPromise(cause);
    },
  };
  roomChannel();
  void (async () => {
    await navigator.locks.request(
      loggerRoomLock,
      { mode: "shared", signal: run.signal },
      async () => {
        await (activeRoom ?? Promise.resolve());
        run.signal.throwIfAborted();
        const task = runRoom(run.signal, settleWorkspace).catch((cause: unknown) => {
          settleWorkspace.reject(cause);
          if (!run.signal.aborted && mode?.kind === "direct") roomNeedsRepair = true;
        });
        activeRoom = task;
        return task.finally(() => {
          settleWorkspace.resolve();
          activeRoom = undefined;
        });
      }
    );
  })().catch((cause: unknown) => {
    if (!run.signal.aborted) {
      settleWorkspace.reject(cause);
      if (mode?.kind === "direct") roomNeedsRepair = true;
    } else {
      settleWorkspace.resolve();
    }
  });
}

async function changeRoomSettings<T>(change: () => Promise<T>): Promise<T> {
  const channel = roomChannel();
  const wake = () => {
    retryRoom();
    channel.postMessage("refresh");
  };
  try {
    // Queue the writer first. Paused tabs reacquire behind it and read the durable binding.
    const writer = navigator.locks.request(
      loggerRoomLock,
      { signal: AbortSignal.timeout(15_000) },
      change
    );
    wake();
    return await writer;
  } catch (cause) {
    wake();
    if (cause instanceof DOMException && cause.name === "TimeoutError") {
      throw new Error(
        "Logger sync is still active in another tab. Close other Logger tabs and retry."
      );
    }
    throw cause;
  }
}

async function runRoom(signal: AbortSignal, settleWorkspace: WorkspaceSettlement) {
  let bound: LoggerSyncMode | undefined;
  try {
    bound = await readLoggerSyncMode();
  } catch (cause) {
    if (!signal.aborted) roomNeedsRepair = true;
    throw cause;
  }
  signal.throwIfAborted();
  mode = bound;
  roomNeedsRepair = false;
  if (!bound) return runStorage(signal, settleWorkspace);
  const store = await getBrowserPeerStore();
  const settings = await store.reloadSettings();
  if (settings.roomId !== bound.roomId) {
    await store.saveSettings({ ...settings, roomId: bound.roomId });
  }
  if (!settings.signalingUrl) {
    settleWorkspace.resolve();
    return;
  }
  const loggerStore = await loggerState.start();
  settleWorkspace.resolve();
  signal.throwIfAborted();
  const { database } = loggerStore;
  const roomId = bound.roomId;
  const running = new Set<Promise<void>>();
  const scope: DirectSyncScope = {
    protocol: "of/logger/records",
    kind: "sql",
    store: roomId,
    version: 1,
  };
  let records: CloudStatus = "idle";
  let imageRound: CloudStatus = "connecting";
  function publishDirectStatus() {
    if (signal.aborted || direct !== session) return;
    const { signaling, state } = session.status;
    roomRecords = running.size > 0 ? "syncing" : records;
    roomImages = imageRound;
    directStatus =
      signaling === "unreachable"
        ? "signaling"
        : state === "joining"
          ? "connecting"
          : combineStatus(roomRecords, roomImages);
  }
  const imagesStop = new AbortController();
  const session = startDirectSyncSession({
    signalingUrl: settings.signalingUrl,
    roomId,
    identity: store.identity,
    approvals: store.approvals,
    scope,
    watchChanges: (wake) => database.onCommit(wake),
    onTransport(transport, peer) {
      if (signal.aborted) {
        transport.close();
        return;
      }
      records = "syncing";
      publishDirectStatus();
      const task = syncDirectLogger(loggerStore, transport, peer, scope).then(
        () => {
          if (!signal.aborted) records = "synced";
        },
        (cause: unknown) => {
          if (!signal.aborted) records = "error";
          throw cause;
        }
      );
      running.add(task);
      return task.finally(() => {
        running.delete(task);
        publishDirectStatus();
      });
    },
  });
  let unwatchStatus: (() => void) | undefined;
  let images: ReturnType<typeof watchFileSystemSync> | undefined;
  try {
    direct = session;
    unwatchStatus = session.watch(publishDirectStatus);
    const fileSystem = await openAttachmentsFileSystem(loggerStore.fileSystemName).catch(
      (cause: unknown) => {
        if (!signal.aborted) {
          imageRound = "error";
          console.warn("Logger image sync is unavailable", cause);
          publishDirectStatus();
        }
        return undefined;
      }
    );
    signal.throwIfAborted();
    if (fileSystem) {
      images = watchFileSystemSync(
        fileSystem,
        fileSystemPeer({
          room: () => session.room,
          watchRoom: (listener) => session.watch(listener),
          identity: store.identity,
          approvals: store.approvals,
        }),
        {
          store: roomId,
          signal: imagesStop.signal,
          onStatus(next) {
            if (signal.aborted) return;
            imageRound = next.status;
            if (next.status === "synced" || next.status === "error") imageRevision += 1;
            publishDirectStatus();
          },
        }
      );
    }
    await untilStopped(signal);
  } finally {
    // Close transports first, then keep the shared lock until every exchange has settled.
    unwatchStatus?.();
    session.stop();
    imagesStop.abort();
    await Promise.allSettled([images?.close(), ...running]);
    direct = undefined;
    roomRecords = roomImages = "idle";
    directStatus = "idle";
  }
}

/** Hands one admitted transport to the validated SQL history workflow. */
async function syncDirectLogger(
  store: LoggerStore,
  transport: PeerConnection,
  peer: string,
  scope: DirectSyncScope
) {
  try {
    transport.closed.throwIfAborted();
    const { protocol, version, store: roomId } = scope;
    await store.database.syncDirectReplica(transport, {
      scope: `${protocol}/v${version}/${roomId}`,
      peerKey: peer,
      records: loggerHistoryRecords,
      validate: validateLoggerDatabase,
    });
  } finally {
    transport.close();
  }
}

function showAuthError(cause: unknown, fallback: string) {
  if (cause instanceof NodeSetupRequiredError) {
    const { PUBLIC_NODE_SETUP_URL = "https://management.localhost:1355/setup" } = env;
    setupUrl = PUBLIC_NODE_SETUP_URL;
    error = "Finish Node setup before signing in to sync. You can still use local Logs.";
  } else {
    setupUrl = null;
    error = cause instanceof Error ? cause.message : fallback;
  }
}

function restore() {
  startup ??= (async () => {
    if (await loadSyncMode()) return;
    const sdk = await getSdk();
    try {
      await checkNodeHealth(resolveNodeOrigin(env["PUBLIC_UNIFIED_ORIGIN"]));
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
    if (mode) return { Records: roomRecords, Images: roomImages };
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
  get syncMode() {
    return mode;
  },
  get directStatus() {
    return directStatus;
  },
  get directSession() {
    return direct;
  },
  get nodeOrigin() {
    return resolveNodeOrigin(env["PUBLIC_UNIFIED_ORIGIN"]);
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
  },
  resetNodeOrigin() {
    if (authenticated) throw new Error("Sign out before changing the Node URL.");
    clearNodeOrigin();
    sdkPromise = undefined;
    startup = undefined;
    error = null;
    setupUrl = null;
  },
  allowDirect,
  startNewChain,
  resetSyncChain,
  retryRoom,
  get roomNeedsRepair() {
    return roomNeedsRepair;
  },
  saveSettings(settings: PeerStoreSettings) {
    return changeRoomSettings(() => saveDeviceSettings(settings));
  },
  restore,
  async signin() {
    await restore();
    if (mode?.kind === "direct" || logoutError || authenticated || !sdkPromise) return;
    error = null;
    setupUrl = null;
    try {
      if ((await loadSyncMode())?.kind !== "direct") await (await getSdk()).signin();
    } catch (cause) {
      showAuthError(cause, "Could not start sign-in.");
    }
  },
  async handleSigninCallback(url: URL) {
    if (await loadSyncMode()) throw new Error("This browser profile uses direct sync.");
    const sdk = await getSdk();
    await sdk.handleSigninCallback(url);
    if (await readLoggerSyncMode()) {
      await sdk.signout().catch(() => {});
      throw new Error("This browser profile uses direct sync.");
    }
    await workspaceSettled;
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

/** A committed restart succeeds even if derived settings need repair. */
async function startNewChain(expected: LoggerSyncMode | undefined): Promise<string | undefined> {
  if (!expected) throw new Error("Bind Logger to this Room first.");
  const phrase = createRoomPhrase();
  await changeRoomSettings(async () => {
    mode = await restartLoggerSyncMode(expected, phrase);
  });
  return phrase;
}

/** Leaves the Room binding, so this profile can claim a Room again. */
async function resetSyncChain(expected: LoggerSyncMode | undefined): Promise<void> {
  if (!expected) throw new Error("Bind Logger to this Room first.");
  await changeRoomSettings(async () => {
    await clearLoggerSyncMode();
    const store = await getBrowserPeerStore();
    await store.saveSettings({ ...store.settings, roomId: "" });
  });
  roomRun?.abort();
  roomRun = undefined;
  direct = undefined;
  mode = undefined;
  roomNeedsRepair = false;
  retryRoom();
}

async function allowDirect(roomId: string, code: string) {
  await changeRoomSettings(async () => {
    mode = await claimLoggerSyncMode(roomId, code);
  });
}
