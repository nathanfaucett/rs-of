import type { Identity, Session } from "@ofsdk/sdk";
import { attachmentsRoot } from "$lib/domain/attachment";
import { LOGGER_DATABASE_NAME } from "./schema";

export type LoggerAccountBinding = Readonly<{
  scope: string;
  label: string;
}>;

export type LoggerWorkspace = Readonly<{
  databaseName: string;
  fileSystemName: string;
  account?: LoggerAccountBinding;
}>;

export type WorkspaceActivation = Readonly<{
  workspace: LoggerWorkspace;
  previousAccount?: LoggerAccountBinding;
  switched: boolean;
}>;

const databaseName = "logger-workspaces";
const objectStore = "local";
const activeKey = "active";
const accountKeyPrefix = "account:";

export function defaultLoggerWorkspace(): LoggerWorkspace {
  return {
    databaseName: LOGGER_DATABASE_NAME,
    fileSystemName: attachmentsRoot,
  };
}

export function accountScopeOf(identity: Identity): string {
  return JSON.stringify([identity.issuer, identity.application, identity.subject]);
}

export function accountLabelOf(session: Session): string {
  return (
    session.userName?.trim() || session.userEmail?.trim() || session.identity?.subject || "Account"
  );
}

export async function workspaceNamesForScope(
  scope: string
): Promise<{ databaseName: string; fileSystemName: string }> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(scope));
  const suffix = Array.from(new Uint8Array(digest), (byte) =>
    byte.toString(16).padStart(2, "0")
  ).join("");
  return {
    databaseName: `${LOGGER_DATABASE_NAME}-${suffix}`,
    fileSystemName: `${attachmentsRoot}-${suffix}`,
  };
}

function openDatabase(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(databaseName, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(objectStore);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function read<T>(store: IDBObjectStore, key: string): Promise<T | undefined> {
  return new Promise((resolve, reject) => {
    const request = store.get(key);
    request.onsuccess = () => resolve(request.result as T | undefined);
    request.onerror = () => reject(request.error);
  });
}

function committed(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onabort = () => reject(tx.error ?? new Error("Logger workspace transaction aborted."));
  });
}

function parseAccount(value: unknown): LoggerAccountBinding {
  if (
    typeof value === "object" &&
    value !== null &&
    "scope" in value &&
    typeof value.scope === "string" &&
    value.scope.length > 0 &&
    "label" in value &&
    typeof value.label === "string" &&
    value.label.trim().length > 0
  ) {
    return { scope: value.scope, label: value.label };
  }
  throw new Error("Could not read Logger workspace account.");
}

function parseWorkspace(value: unknown): LoggerWorkspace | undefined {
  if (value === undefined) return undefined;
  if (
    typeof value === "object" &&
    value !== null &&
    "databaseName" in value &&
    typeof value.databaseName === "string" &&
    value.databaseName.length > 0 &&
    "fileSystemName" in value &&
    typeof value.fileSystemName === "string" &&
    value.fileSystemName.length > 0
  ) {
    const account =
      "account" in value && value.account !== undefined ? parseAccount(value.account) : undefined;
    return account
      ? { databaseName: value.databaseName, fileSystemName: value.fileSystemName, account }
      : { databaseName: value.databaseName, fileSystemName: value.fileSystemName };
  }
  throw new Error("Could not read Logger workspace.");
}

export async function readActiveWorkspace(): Promise<LoggerWorkspace> {
  const db = await openDatabase();
  try {
    return (
      parseWorkspace(await read(db.transaction(objectStore).objectStore(objectStore), activeKey)) ??
      defaultLoggerWorkspace()
    );
  } finally {
    db.close();
  }
}

export async function activateAccountWorkspace(
  account: LoggerAccountBinding
): Promise<WorkspaceActivation> {
  const normalized: LoggerAccountBinding = {
    scope: account.scope,
    label: account.label.trim() || "Account",
  };
  if (!normalized.scope) throw new Error("Account scope is required.");
  // Precompute digest before opening the transaction so awaiting crypto never auto-commits it.
  const isolated = await workspaceNamesForScope(normalized.scope);
  const accountKey = `${accountKeyPrefix}${normalized.scope}`;
  const db = await openDatabase();
  const tx = db.transaction(objectStore, "readwrite", { durability: "strict" });
  const done = committed(tx);
  const store = tx.objectStore(objectStore);
  const activeRequest = store.get(activeKey);
  const accountRequest = store.get(accountKey);
  let activation: WorkspaceActivation | undefined;
  let failure: unknown;
  accountRequest.onsuccess = () => {
    try {
      const active = parseWorkspace(activeRequest.result) ?? defaultLoggerWorkspace();
      const existing = parseWorkspace(accountRequest.result);
      let next: LoggerWorkspace;
      let previousAccount: LoggerAccountBinding | undefined;
      if (existing) {
        next = {
          databaseName: existing.databaseName,
          fileSystemName: existing.fileSystemName,
          account: normalized,
        };
        previousAccount =
          active.account && active.account.scope !== normalized.scope ? active.account : undefined;
      } else if (!active.account || active.account.scope === normalized.scope) {
        next = {
          databaseName: active.databaseName,
          fileSystemName: active.fileSystemName,
          account: normalized,
        };
      } else {
        next = {
          databaseName: isolated.databaseName,
          fileSystemName: isolated.fileSystemName,
          account: normalized,
        };
        previousAccount = active.account;
      }
      const switched =
        active.databaseName !== next.databaseName || active.fileSystemName !== next.fileSystemName;
      store.put(next, accountKey);
      store.put(next, activeKey);
      activation = previousAccount
        ? { workspace: next, previousAccount, switched }
        : { workspace: next, switched };
    } catch (cause) {
      failure = cause;
      tx.abort();
    }
  };
  try {
    await done;
  } catch (cause) {
    if (failure !== undefined) throw failure;
    throw cause;
  } finally {
    db.close();
  }
  if (!activation) throw new Error("Could not activate Logger workspace.");
  return activation;
}

export async function clearLoggerWorkspaces(): Promise<void> {
  const db = await openDatabase();
  try {
    const tx = db.transaction(objectStore, "readwrite", { durability: "strict" });
    const done = committed(tx);
    tx.objectStore(objectStore).clear();
    await done;
  } finally {
    db.close();
  }
}
