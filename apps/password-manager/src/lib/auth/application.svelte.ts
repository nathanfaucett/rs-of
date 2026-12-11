import {
  type ApplicationSdk,
  acceptPeerTransport,
  createBrowserApplicationSdk,
  NodeSetupRequiredError,
  openPeerTransport,
  type PeerTransportOptions,
} from "@ofsdk/sdk";
import { SignalingRoom } from "@ofsdk/signaling-client";
import { resolve } from "$app/paths";
import { env } from "$env/dynamic/public";
import {
  claimVaultSyncMode,
  type DeviceSettings,
  getDeviceConfig,
  readVaultSyncMode,
  type VaultSyncMode,
} from "$lib/devices/device-config";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import { openSharedDatabase } from "$lib/vault/storage/shared-database";
import { validateVaultDatabase, vaultHistoryRecords } from "$lib/vault/storage/vault-format";

type Attachment = ReturnType<ApplicationSdk["attachSqlDatabase"]>;
type Database = Awaited<ReturnType<typeof openSharedDatabase>>;
type Status = "idle" | "connecting" | "syncing" | "synced" | "error";
type Connection = {
  generation: number;
  database?: Database;
  attachment?: Attachment;
  attaching?: Promise<void>;
};

type DeviceConfig = Awaited<ReturnType<typeof getDeviceConfig>>;
type Attempt = { cancel: AbortController; done: Promise<void>; exchanging: boolean };
type Direct = {
  config: DeviceConfig;
  scope: PeerTransportOptions["scope"];
  url: string;
  stop: AbortController;
  attempts: Map<string, Attempt>;
  room?: Promise<SignalingRoom>;
};

let direct: Direct | undefined;
let deviceStartup: Promise<DeviceConfig> | undefined;
let mode = $state.raw<VaultSyncMode>();
let directStatus = $state<Status>("idle");
let requesting = $state(false);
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
    database = await openSharedDatabase();
    if (connection === current) {
      mode = await claimVaultSyncMode({ kind: "storage" });
    }
    if (connection !== current || mode?.kind !== "storage") {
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

async function loadSyncMode() {
  mode = await readVaultSyncMode();
  if (mode?.kind === "direct")
    void loadDirectSettings().catch(() => {
      directStatus = "error";
    });
  return mode;
}

function loadDirectSettings() {
  deviceStartup ??= getDeviceConfig()
    .then((config) => {
      config.watchSettings(({ roomId, signalingUrl }) => {
        if (direct?.url === signalingUrl && direct.scope.store === roomId) return;
        direct?.stop.abort();
        direct = undefined;
        if (mode?.kind !== "direct" || mode.roomId !== roomId || !signalingUrl) return;
        startDirect(config, roomId, signalingUrl);
      });
      return config;
    })
    .catch((cause: unknown) => {
      deviceStartup = undefined;
      throw cause;
    });
  return deviceStartup;
}

async function joinDeviceRoom(
  config: DeviceConfig,
  { roomId, signalingUrl }: DeviceSettings,
  signal: AbortSignal
) {
  if ((await readVaultSyncMode())?.kind === "direct") {
    if (mode?.kind !== "direct") await loadSyncMode();
    return loadDirectSettings().then(() => {
      if (!direct || direct.scope.store !== roomId || direct.url !== signalingUrl) {
        throw new Error("Direct Room is unavailable");
      }
      return joinDirect(direct);
    });
  }
  return SignalingRoom.join(signalingUrl, roomId, { publicKey: config.identity.publicKey }, signal);
}

function startDirect(config: DeviceConfig, roomId: string, url: string) {
  const current: Direct = {
    config,
    scope: { protocol: "of/password-manager/vault", kind: "sql", store: roomId, version: 1 },
    url,
    stop: new AbortController(),
    attempts: new Map(),
  };
  direct = current;
  directStatus = "idle";
  const wake = () => void joinDirect(current).catch(() => {});
  window.addEventListener("online", wake, { signal: current.stop.signal });
  wake();
}

function joinDirect(current: Direct): Promise<SignalingRoom> {
  const { config, scope, stop, url } = current;
  stop.signal.throwIfAborted();
  if (current.room !== undefined) return current.room;
  const reconnect = () => {
    current.room = undefined;
    if (!stop.signal.aborted) {
      setTimeout(() => {
        if (!stop.signal.aborted) void joinDirect(current).catch(() => {});
      }, 2000);
    }
  };
  current.room = SignalingRoom.join(
    url,
    scope.store,
    { publicKey: config.identity.publicKey },
    stop.signal
  )
    .then((room) => {
      room.closed.throwIfAborted();
      const unwatch = config.approvals.watch((keys) => {
        for (const key of keys) listenDirect(current, room, key);
      });
      room.closed.addEventListener(
        "abort",
        () => {
          unwatch();
          reconnect();
        },
        { once: true }
      );
      return room;
    })
    .catch((cause: unknown) => {
      reconnect();
      throw cause;
    });
  return current.room;
}

function listenDirect(current: Direct, room: SignalingRoom, key: string) {
  if (
    !room.closed.aborted &&
    !current.stop.signal.aborted &&
    !current.config.approvals.signal(key).aborted &&
    !current.attempts.has(key)
  ) {
    exchangeDirect(current, room, key, false);
  }
}

function exchangeDirect(current: Direct, room: SignalingRoom, key: string, opening: boolean) {
  const { identity, approvals } = current.config;
  const cancel = new AbortController();
  const attempt: Attempt = { cancel, exchanging: opening, done: run() };
  current.attempts.set(key, attempt);
  void attempt.done.finally(() => {
    if (current.attempts.get(key) !== attempt) return;
    current.attempts.delete(key);
    const joined = current.room;
    if (joined !== undefined) {
      void joined.then((active) => listenDirect(current, active, key)).catch(() => {});
    }
  });
  return attempt;

  async function run() {
    try {
      const transport = await (opening ? openPeerTransport : acceptPeerTransport)({
        room,
        peer: key,
        identity,
        approvals,
        scope: current.scope,
        signal: AbortSignal.any([cancel.signal, current.stop.signal]),
      });
      attempt.exchanging = true;
      try {
        if (direct === current) directStatus = "syncing";
        const database = await openSharedDatabase();
        try {
          transport.closed.throwIfAborted();
          const { protocol, version, store } = current.scope;
          await database.syncDirectReplica(transport, {
            scope: `${protocol}/v${version}/${store}`,
            peerKey: key,
            records: vaultHistoryRecords,
            validate: validateVaultDatabase,
          });
        } finally {
          database.close();
        }
        if (direct === current) directStatus = "synced";
      } finally {
        transport.close();
      }
    } catch {
      if (direct === current && (opening || attempt.exchanging)) directStatus = "error";
    }
  }
}

async function syncDirect(key: string) {
  const current = direct;
  if (!current || requesting || current.config.approvals.signal(key).aborted) return;
  requesting = true;
  directStatus = "connecting";
  try {
    const room = await joinDirect(current);
    const pending = current.attempts.get(key);
    if (pending?.exchanging) {
      await pending.done;
    } else {
      pending?.cancel.abort();
      // The SDK releases the listening attempt synchronously on abort.
      await exchangeDirect(current, room, key, true).done;
    }
  } catch {
    if (direct === current) directStatus = "error";
  } finally {
    requesting = false;
  }
}

async function allowDirect(roomId: string) {
  await getDeviceConfig();
  if (authenticated) throw new Error("Direct vault sync is not available while signed in.");
  const database = await openSharedDatabase();
  database.close();
  mode = await claimVaultSyncMode({ kind: "direct", roomId });
  if (mode.kind !== "direct" || mode.roomId !== roomId) {
    throw new Error("This vault database already uses another sync scope.");
  }
  await loadDirectSettings();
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
  get requestingDirectSync() {
    return requesting;
  },
  allowDirect,
  joinDeviceRoom,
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
