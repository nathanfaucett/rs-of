import {
  type ApplicationSdk,
  createBrowserApplicationSdk,
  type DirectSyncScope,
  type DirectSyncSession,
  type DirectSyncStatus,
  fileSystemPeer,
  getBrowserPeerStore,
  NodeSetupRequiredError,
  type PeerConnection,
  startDirectSyncSession,
  watchFileSystemSync,
} from "@ofsdk/sdk";
import { resolve } from "$app/paths";
import { env } from "$env/dynamic/public";
import {
  claimLoggerSyncMode,
  type LoggerSyncMode,
  readLoggerSyncMode,
} from "$lib/devices/sync-binding";
import { loggerState } from "$lib/state/logger.svelte";
import { getAttachmentsFileSystem } from "$lib/store/attachments";
import { type LoggerStore, loggerHistoryRecords, validateLoggerDatabase } from "$lib/store/logger";

type Attachment = ReturnType<ApplicationSdk["attachSqlDatabase"]>;
type FileSystemWatcher = ReturnType<typeof watchFileSystemSync>;
type PeerStore = Awaited<ReturnType<typeof getBrowserPeerStore>>;
type Status = "idle" | "connecting" | "syncing" | "synced" | "error";
type Connection = {
  generation: number;
  store?: LoggerStore;
  attachment?: Attachment;
  images?: ReturnType<ApplicationSdk["attachFileSystem"]>;
  unwatchImages?: () => void;
  attaching?: Promise<void>;
};
type Direct = {
  session: DirectSyncSession;
  store: PeerStore;
  scope: DirectSyncScope;
  url: string;
  images: { watcher: FileSystemWatcher; stop: AbortController };
  unwatchStore: () => void;
};

let direct = $state.raw<Direct | undefined>(undefined);
const requested = new Map<string, boolean>();
let deviceStartup: Promise<PeerStore> | undefined;
let mode = $state.raw<LoggerSyncMode | undefined>(undefined);
let directStatus = $state<Status>("idle");
let directImageStatus = $state<Status>("idle");
let requesting = $state(false);
let owner: "idle" | "syncing" | "synced" | "error" = "idle";
let sdkPromise: Promise<ApplicationSdk> | undefined;
let startup: Promise<void> | undefined;
let connection: Connection | undefined;
let authenticated = $state(false);
let status = $state<Status>("idle");
let imageStatus = $state<Status>("idle");
let imageRevision = $state(0);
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
      if (connection?.store?.databaseName !== next.databaseName) return;
      status = next.status;
      if (next.status === "error") console.warn("Logger record sync failed", next.error.message);
    },
  })
    .then((sdk) => {
      sdk.subscribe((session) => {
        authenticated = session.status === "authenticated";
        if (authenticated && connection?.generation === session.generation) return;
        const previous = connection;
        connection = undefined;
        status = "idle";
        imageStatus = "idle";
        if (previous) {
          previous.unwatchImages?.();
          // Detach synchronization only. Local Logs, Entries, Attachment
          // metadata, and File System content are never deleted on sign-out.
          void previous.attaching
            ?.then(() => Promise.all([previous.attachment?.detach(), previous.images?.detach()]))
            .catch((cause: unknown) => {
              console.error("Could not detach Logger synchronization", cause);
            });
        }
        if (authenticated && mode?.kind !== "direct") {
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
  let store: LoggerStore;
  try {
    await loadSyncMode();
    if (connection !== current || mode?.kind === "direct") return;
    store = await loggerState.start();
    if (connection !== current) return;
    current.store = store;
    if (connection === current) {
      mode = await claimLoggerSyncMode({ kind: "storage" });
    }
    if (connection !== current || mode?.kind !== "storage") return;
    current.attachment = sdk.attachSqlDatabase({
      database: store.database,
      records: loggerHistoryRecords,
      validate: validateLoggerDatabase,
    });
  } catch {
    if (connection === current) status = "error";
    current.store = undefined;
    return;
  }
  try {
    imageStatus = "connecting";
    const images = sdk.attachFileSystem({
      fileSystem: getAttachmentsFileSystem(),
      onStatus(next) {
        if (connection === current) imageStatus = next.status;
      },
      onSync() {
        if (connection === current) imageRevision++;
      },
    });
    current.images = images;
    current.unwatchImages = store.onChange(images.sync);
  } catch {
    if (connection === current) imageStatus = "error";
  }
}

/** One peer store per origin, shared by this coordinator and the Settings UI. */
function deviceRuntime() {
  deviceStartup ??= getBrowserPeerStore()
    .then((store) => {
      store.watchSettings(() => void syncDirectSettings());
      return store;
    })
    .catch((cause: unknown) => {
      deviceStartup = undefined;
      throw cause;
    });
  return deviceStartup;
}

async function loadSyncMode() {
  mode = await readLoggerSyncMode();
  if (mode?.kind === "direct") await deviceRuntime();
  await syncDirectSettings();
  return mode;
}

/** Runs the direct sessions only for the Room this Logger installation is bound to. */
async function syncDirectSettings() {
  const bound = mode?.kind === "direct" ? mode : undefined;
  if (!bound) {
    stopDirect();
    return;
  }
  const records = await loggerState.start();
  const store = await deviceRuntime();
  const { roomId, signalingUrl } = store.settings;
  if (roomId !== bound.roomId || !signalingUrl) {
    stopDirect();
    return;
  }
  if (direct?.session && direct.scope.store === roomId && direct.url === signalingUrl) return;
  stopDirect();
  const scope: DirectSyncScope = {
    protocol: "of/logger/records",
    kind: "sql",
    store: roomId,
    version: 1,
  };
  const imagesStop = new AbortController();
  const session = startDirectSyncSession({
    signalingUrl,
    roomId,
    identity: store.identity,
    approvals: store.approvals,
    scope,
    onTransport: (transport, peer) => syncDirectLogger(transport, peer, scope),
    onStatus: (next) => {
      resolveRequests(next);
      publishDirectStatus();
    },
  });
  const images = watchFileSystemSync(
    getAttachmentsFileSystem(),
    fileSystemPeer({
      room: () => session.room,
      identity: store.identity,
      approvals: store.approvals,
    }),
    {
      store: roomId,
      signal: imagesStop.signal,
      onStatus: (next) => {
        directImageStatus = next.status === "error" ? "error" : next.status;
      },
    }
  );
  direct = {
    session,
    store,
    scope,
    url: signalingUrl,
    images: { watcher: images, stop: imagesStop },
    // New records reference new content paths, so wake the content exchange too.
    unwatchStore: records.onChange(() => images.sync()),
  };
  publishDirectStatus();
}

function resolveRequests(status: DirectSyncStatus) {
  for (const [key, started] of requested) {
    const attempt = status.peers.find((peer) => peer.publicKey === key)?.attempt;
    if (started && !attempt) {
      requested.delete(key);
      if (owner === "syncing") owner = "error";
    } else if (attempt) {
      requested.set(key, true);
    }
  }
}

function stopDirect() {
  const current = direct;
  current?.session.stop();
  if (current) {
    current.unwatchStore();
    current.images.stop.abort();
    void current.images.watcher.close().catch(() => {});
  }
  direct = undefined;
  owner = "idle";
  directImageStatus = "idle";
  publishDirectStatus();
}

/** Reports the outcome of the last completed sync; the session keeps retrying on its own. */
function publishDirectStatus() {
  const current = direct;
  directStatus = !current
    ? "idle"
    : current.session.status.state === "joining"
      ? "connecting"
      : owner;
}

/** Hands one admitted transport to the validated SQL history workflow. */
async function syncDirectLogger(transport: PeerConnection, peer: string, scope: DirectSyncScope) {
  requested.delete(peer);
  try {
    const store = await loggerState.start();
    transport.closed.throwIfAborted();
    const { protocol, version, store: roomId } = scope;
    await store.database.syncDirectReplica(transport, {
      scope: `${protocol}/v${version}/${roomId}`,
      peerKey: peer,
      records: loggerHistoryRecords,
      validate: validateLoggerDatabase,
    });
    owner = "synced";
  } catch {
    owner = "error";
  } finally {
    transport.close();
    publishDirectStatus();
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
    await loadSyncMode();
    if (mode?.kind === "direct") return;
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
  get imageSyncStatus() {
    return imageStatus;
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
    return direct?.session;
  },
  get directImageStatus() {
    return directImageStatus;
  },
  get requestingDirectSync() {
    return requesting;
  },
  allowDirect,
  syncDirect,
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
    await loadSyncMode();
    if (mode?.kind === "direct") throw new Error("This browser profile uses direct sync.");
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

async function allowDirect(roomId: string) {
  await deviceRuntime();
  if (authenticated) throw new Error("Direct Logger sync is not available while signed in.");
  await loggerState.start();
  mode = await claimLoggerSyncMode({ kind: "direct", roomId });
  if (mode.kind !== "direct" || mode.roomId !== roomId) {
    throw new Error("This Logger installation already uses another sync scope.");
  }
  await syncDirectSettings();
}

/**
 * Requests a sync now instead of waiting for a wakeup or a presence hint. A joined session
 * already keeps one attempt per approved Peer, so only a session without a Room restarts.
 */
async function syncDirect(key: string) {
  const current = direct;
  if (!current || requesting || current.store.approvals.signal(key).aborted) return;
  if (current.session.status.state !== "joined") {
    requesting = true;
    directStatus = "connecting";
    try {
      stopDirect();
      await syncDirectSettings();
    } catch {
      directStatus = "error";
    } finally {
      requesting = false;
    }
    return;
  }
  requested.set(key, false);
  owner = "syncing";
  publishDirectStatus();
  current.images.watcher.sync();
}
