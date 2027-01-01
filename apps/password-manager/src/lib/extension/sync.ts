import { type ApplicationSdk, createBrowserApplicationSdk } from "@ofsdk/sdk";
import { normalizeNodeOrigin } from "$lib/auth/node-origin";
import { openSyncDatabase, syncDatabaseNames } from "$lib/auth/sync-databases";
import { syncErrorMessage } from "$lib/shared/messages";

import { claimSyncOwner, readSyncSession, saveSyncSession } from "./sync-session-store";

const redirectUri = () => chrome.runtime.getURL("callback.html");
const connections = new Map<
  string,
  {
    database: Awaited<ReturnType<typeof openSyncDatabase>>["database"];
    attachment: ReturnType<ApplicationSdk["attachSqlDatabase"]>;
  }
>();
let current: ApplicationSdk | undefined;
let origin: string | undefined;
let errors: Record<string, string> = {};
let statuses: Record<string, string> = {};
let storageWrites = Promise.resolve();
let queue = Promise.resolve();

function serialize<T>(operation: () => Promise<T>) {
  const result = queue.then(operation);
  queue = result.then(
    () => {},
    () => {}
  );
  return result;
}

function announce() {
  void chrome.runtime.sendMessage({ type: "sync:changed" }).catch(() => {});
}

export function syncState() {
  return { signedIn: current?.session.status === "authenticated", statuses, errors };
}

async function openSdk(node: string, saved: Record<string, string>) {
  const save = () => {
    const snapshot = { node, entries: { ...saved } };
    storageWrites = storageWrites.catch(() => {}).then(() => saveSyncSession(snapshot));
    void storageWrites.catch(() => {});
  };
  const sdk = await createBrowserApplicationSdk({
    nodeOrigin: node,
    redirectUri: redirectUri(),
    applicationUri: `chrome-extension://${chrome.runtime.id}`,
    name: "Password Manager extension",
    oidcStorage: {
      get length() {
        return Object.keys(saved).length;
      },
      key: (index) => Object.keys(saved)[index] ?? null,
      getItem: (key) => saved[key] ?? null,
      setItem(key, value) {
        saved[key] = value;
        save();
      },
      removeItem(key) {
        delete saved[key];
        save();
      },
    },
    onSyncStatus(next) {
      statuses = { ...statuses, [next.databaseName]: next.status };
      if (next.status === "error")
        errors = { ...errors, [next.databaseName]: syncErrorMessage(next.error) };
      else delete errors[next.databaseName];
      announce();
    },
  });
  current = sdk;
  origin = node;
  sdk.subscribe(() => announce());
  return sdk;
}

async function restore() {
  if (current) return current;
  const saved = await readSyncSession();
  if (!saved) return;
  const sdk = await openSdk(normalizeNodeOrigin(saved.node), saved.entries);
  try {
    await sdk.restore();
    return sdk;
  } catch (cause) {
    current = undefined;
    throw cause;
  }
}

async function detach(name: string) {
  const entry = connections.get(name);
  if (!entry) return;
  connections.delete(name);
  try {
    await entry.attachment.detach();
  } finally {
    entry.database.close();
  }
  delete statuses[name];
  delete errors[name];
}

async function exchange() {
  const sdk = await restore();
  if (sdk?.session.status !== "authenticated") {
    if (connections.size) {
      await Promise.all([...connections.keys()].map(detach));
      announce();
    }
    return;
  }
  const { sync: wakeError, ...databaseErrors } = errors;
  if (wakeError) {
    errors = databaseErrors;
    announce();
  }
  const { identity, generation } = sdk.session;
  if (
    !identity ||
    !(await claimSyncOwner(
      JSON.stringify([identity.issuer, identity.application, identity.subject])
    ))
  ) {
    await Promise.all([...connections.keys()].map(detach));
    errors = { ...errors, sync: "This extension profile already syncs with another account." };
    announce();
    return;
  }
  for (const name of await syncDatabaseNames()) {
    if (sdk.session.generation !== generation) return;
    const existing = connections.get(name);
    if (existing) {
      existing.attachment.sync();
      continue;
    }
    let options: Awaited<ReturnType<typeof openSyncDatabase>>;
    try {
      options = await openSyncDatabase(name);
    } catch (cause) {
      statuses = { ...statuses, [name]: "error" };
      errors = { ...errors, [name]: syncErrorMessage(cause) };
      announce();
      continue;
    }
    try {
      if (sdk.session.generation !== generation) {
        options.database.close();
        return;
      }
      connections.set(name, {
        database: options.database,
        attachment: sdk.attachSqlDatabase(options),
      });
    } catch (cause) {
      options.database.close();
      throw cause;
    }
  }
}

let pendingWake: Promise<void> | undefined;
function reportSyncFailure() {
  errors = {
    ...errors,
    sync: "Could not start sync. Check your connection, then open Settings to try again.",
  };
  announce();
}

export function wakeSync() {
  pendingWake ??= serialize(() => {
    // A later wake may follow a binding change this pass will not see.
    pendingWake = undefined;
    return exchange().catch(reportSyncFailure);
  });
  return pendingWake;
}

export function startSignIn(node: string) {
  return serialize(async () => {
    const normalized = normalizeNodeOrigin(node);
    const previous = await restore();
    if (previous?.session.status === "authenticated") return;
    if (previous && origin !== normalized) await previous.signout();
    const sdk = origin === normalized && previous ? previous : await openSdk(normalized, {});
    const url = await sdk.getAuthorizationUrl();
    await storageWrites;
    await chrome.tabs.create({ url: url.href });
  });
}

export function completeSignIn(url: string) {
  return serialize(async () => {
    const sdk = await restore();
    if (!sdk || sdk.session.status === "authenticated")
      throw new Error("Start sign-in from Settings first.");
    await sdk.handleSigninCallback(new URL(url));
    try {
      await storageWrites;
    } catch {
      await sdk.signout();
      await storageWrites;
      throw new Error("Could not save sign-in in this browser.");
    }
    await exchange().catch(reportSyncFailure);
  });
}

export function signOut() {
  return serialize(async () => {
    // Retire the live SDK before removing its saved session or closing database handles.
    await current?.signout();
    await storageWrites.catch(() => {});
    await saveSyncSession(undefined);
    current = undefined;
    origin = undefined;
    await Promise.all([...connections.keys()].map(detach));
    statuses = {};
    errors = {};
    announce();
  });
}
