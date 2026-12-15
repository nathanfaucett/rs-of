import {
  type ApplicationSdk,
  createBrowserApplicationSdk,
  createRoomPhrase,
  type DirectSyncScope,
  type DirectSyncSession,
  deriveRoomId,
  getBrowserPeerStore,
  NodeSetupRequiredError,
  type PeerConnection,
  startDirectSyncSession,
} from "@ofsdk/sdk";
import { resolve } from "$app/paths";
import { env } from "$env/dynamic/public";
import {
  claimVaultSyncMode,
  readVaultSyncMode,
  releaseVaultSyncMode,
  type VaultSyncMode,
} from "$lib/devices/vault-binding";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import { openPrimaryVaultDatabase } from "$lib/vault/storage/shared-database";
import { validateVaultDatabase, vaultHistoryRecords } from "$lib/vault/storage/vault-format";

type Attachment = ReturnType<ApplicationSdk["attachSqlDatabase"]>;
type Database = Awaited<ReturnType<typeof openPrimaryVaultDatabase>>;
type PeerStore = Awaited<ReturnType<typeof getBrowserPeerStore>>;
type Status = "idle" | "connecting" | "syncing" | "synced" | "error";
type Connection = {
  generation: number;
  database?: Database;
  attachment?: Attachment;
  attaching?: Promise<void>;
};
type Direct = {
  session: DirectSyncSession;
  store: PeerStore;
  scope: DirectSyncScope;
  url: string;
};

let direct = $state.raw<Direct | undefined>(undefined);
let deviceStartup: Promise<PeerStore> | undefined;
let mode = $state.raw<VaultSyncMode | undefined>(undefined);
let directStatus = $state<Status>("idle");
let owner: "idle" | "syncing" | "synced" | "error" = "idle";
let sdkPromise: Promise<ApplicationSdk> | undefined;
let startup: Promise<void> | undefined;
let connection: Connection | undefined;
let pendingRelease: Connection | undefined;
let sessionCleanup: Promise<void> = Promise.resolve();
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
    onSyncStatus(next) {
      if (connection?.database?.storageName === next.databaseName) status = next.status;
    },
  })
    .then((sdk) => {
      sdk.subscribe((session) => {
        const wasAuthenticated = authenticated;
        authenticated = session.status === "authenticated";
        if (authenticated && connection?.generation === session.generation) return;
        const previous = connection;
        connection = undefined;
        status = "idle";
        if (previous) pendingRelease = previous;
        if (previous || (wasAuthenticated && !authenticated)) {
          sessionCleanup = (async () => {
            try {
              if (previous) {
                await release(previous);
                if (pendingRelease === previous) pendingRelease = undefined;
              }
            } finally {
              await vaultStateModule.showVaultSelector();
            }
          })();
          void sessionCleanup.catch((cause: unknown) => {
            console.error("Could not finish sign-out cleanup", cause);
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

async function release(previous: Connection) {
  try {
    await previous.attaching;
    await previous.attachment?.detach();
  } finally {
    previous.database?.close();
    previous.database = undefined;
  }
}

async function attach(sdk: ApplicationSdk, current: Connection) {
  status = "connecting";
  let database: Database | undefined;
  try {
    await loadSyncMode();
    if (connection !== current || mode?.kind === "direct") return;
    database = await openPrimaryVaultDatabase();
    if (connection !== current || mode?.kind === "direct") {
      database.close();
      return;
    }
    current.database = database;
    current.attachment = sdk.attachSqlDatabase({
      database,
      records: vaultHistoryRecords,
      validate: validateVaultDatabase,
    });
  } catch {
    if (connection === current) status = "error";
    if (current.database === database) current.database = undefined;
    database?.close();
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
  mode = await readVaultSyncMode();
  if (mode?.kind === "direct") await deviceRuntime();
  await syncDirectSettings();
  return mode;
}

/** Runs the SDK session only for the Room this vault database is bound to. */
async function syncDirectSettings() {
  const bound = mode?.kind === "direct" ? mode : undefined;
  if (!bound) {
    stopDirect();
    return;
  }
  const store = await deviceRuntime();
  const { roomId, signalingUrl } = store.settings;
  if (roomId !== bound.roomId || !signalingUrl) {
    stopDirect();
    return;
  }
  if (direct?.session && direct.scope.store === roomId && direct.url === signalingUrl) return;
  stopDirect();
  const scope: DirectSyncScope = {
    protocol: "of/password-manager/vault",
    kind: "sql",
    store: roomId,
    version: 1,
  };
  const session = startDirectSyncSession({
    signalingUrl,
    roomId,
    identity: store.identity,
    approvals: store.approvals,
    scope,
    onTransport: (transport, peer) => syncDirectVault(transport, peer, scope),
    onStatus: () => publishDirectStatus(),
  });
  direct = { session, store, scope, url: signalingUrl };
  publishDirectStatus();
}

function stopDirect() {
  direct?.session.stop();
  direct = undefined;
  owner = "idle";
  publishDirectStatus();
}

/** Reports the last exchange outcome; the session keeps one attempt per approved Peer. */
function publishDirectStatus() {
  const current = direct;
  directStatus = !current
    ? "idle"
    : current.session.status.state === "joining"
      ? "connecting"
      : owner;
}

/** Hands one admitted transport to the validated SQL replica workflow. */
async function syncDirectVault(transport: PeerConnection, peer: string, scope: DirectSyncScope) {
  owner = "syncing";
  publishDirectStatus();
  let database: Database | undefined;
  try {
    database = await openPrimaryVaultDatabase();
    transport.closed.throwIfAborted();
    const { protocol, version, store } = scope;
    await database.syncDirectReplica(transport, {
      scope: `${protocol}/v${version}/${store}`,
      peerKey: peer,
      records: vaultHistoryRecords,
      validate: validateVaultDatabase,
    });
    owner = "synced";
  } catch {
    owner = "error";
  } finally {
    transport.close();
    database?.close();
  }
  publishDirectStatus();
}

function showAuthError(cause: unknown, fallback: string) {
  if (cause instanceof NodeSetupRequiredError) {
    const { PUBLIC_NODE_SETUP_URL = "https://management.localhost:1355/setup" } = env;
    setupUrl = PUBLIC_NODE_SETUP_URL;
    error = "Finish Node setup before signing in to sync. You can still use local vaults.";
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
  allowDirect,
  startNewChain,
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
    if (mode?.kind === "direct") throw new Error("This vault database uses direct sync.");
    await (await getSdk()).handleSigninCallback(url);
    startup = Promise.resolve();
  },
  async signout() {
    let failed = false;
    const retry = pendingRelease;
    try {
      await vaultStateModule.showVaultSelector();
    } catch {
      failed = true;
    }
    try {
      await (await getSdk()).signout();
    } catch {
      failed = true;
    }
    try {
      if (retry) {
        await sessionCleanup.catch(() => {});
        if (pendingRelease === retry) {
          await release(retry);
          pendingRelease = undefined;
          sessionCleanup = Promise.resolve();
        }
      } else {
        await sessionCleanup;
      }
    } catch {
      failed = true;
    }
    if (failed) {
      logoutError = cleanupError;
    } else {
      logoutError = null;
      error = null;
    }
  },
};

/** Stops Storage exchange for this profile's data when that data binds to a direct Room. */
async function detachStorage() {
  const previous = connection;
  connection = undefined;
  status = "idle";
  if (!previous) return;
  try {
    await release(previous);
  } finally {
    if (pendingRelease === previous) pendingRelease = undefined;
  }
}

/**
 * Leaves the bound Room and starts a new sync chain. The durable Room claim is released
 * first, so this vault database binds to the new Room instead of the old one.
 */
async function startNewChain(): Promise<string> {
  await deviceRuntime();
  // A Room replaces Storage exchange for this profile's data; direct sync is never disabled.
  await detachStorage();
  await releaseVaultSyncMode();
  const store = await deviceRuntime();
  const phrase = createRoomPhrase();
  const roomId = await deriveRoomId(phrase);
  await store.saveSettings({ ...store.settings, roomId });
  mode = await claimVaultSyncMode({ kind: "direct", roomId });
  if (mode.kind !== "direct" || mode.roomId !== roomId) {
    throw new Error("This vault database already uses another sync scope.");
  }
  await syncDirectSettings();
  return phrase;
}

async function allowDirect(roomId: string) {
  await deviceRuntime();
  // A Room replaces Storage exchange for this profile's data; direct sync is never disabled.
  await detachStorage();
  const database = await openPrimaryVaultDatabase();
  database.close();
  mode = await claimVaultSyncMode({ kind: "direct", roomId });
  if (mode.kind !== "direct" || mode.roomId !== roomId) {
    throw new Error("This vault database already uses another sync scope.");
  }
  await syncDirectSettings();
}

/**
 * Requests a sync now instead of waiting for a wakeup or a presence hint. A joined session
 * already keeps one attempt per approved Peer, so only a session without a Room restarts.
 */
