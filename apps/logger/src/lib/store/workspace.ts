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
const maxAccountLabelLength = 120;
const workspaceNamePattern = /^[A-Za-z0-9](?:[A-Za-z0-9._~-]*[A-Za-z0-9])?$/;
// biome-ignore lint/suspicious/noControlCharactersInRegex: strip ASCII control and Unicode bidi characters from display labels.
const unsafeLabelChars = /[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g;

export function defaultLoggerWorkspace(): LoggerWorkspace {
  return {
    databaseName: LOGGER_DATABASE_NAME,
    fileSystemName: attachmentsRoot,
  };
}

export function accountScopeOf(
  identity: { issuer: string; application: string; subject: string },
  storageBaseUrl: string
): string {
  return JSON.stringify([identity.issuer, storageBaseUrl, identity.application, identity.subject]);
}

function cleanLabelPart(value: string | undefined): string {
  if (!value) return "";
  return value.replace(unsafeLabelChars, "").trim().slice(0, maxAccountLabelLength).trim();
}

export function accountLabelOf(session: {
  userName?: string;
  userEmail?: string;
  identity?: { subject: string };
}): string {
  return (
    cleanLabelPart(session.userName) ||
    cleanLabelPart(session.userEmail) ||
    cleanLabelPart(session.identity?.subject) ||
    "Account"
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

function isAccountScope(scope: string): boolean {
  try {
    const parsed: unknown = JSON.parse(scope);
    return (
      Array.isArray(parsed) &&
      parsed.length > 0 &&
      parsed.every((part) => typeof part === "string" && part.length > 0)
    );
  } catch {
    return false;
  }
}

function parseAccount(value: unknown): LoggerAccountBinding {
  if (
    typeof value === "object" &&
    value !== null &&
    "scope" in value &&
    typeof value.scope === "string" &&
    isAccountScope(value.scope) &&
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
    workspaceNamePattern.test(value.databaseName) &&
    "fileSystemName" in value &&
    typeof value.fileSystemName === "string" &&
    workspaceNamePattern.test(value.fileSystemName)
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

export async function planAccountWorkspace(
  account: LoggerAccountBinding
): Promise<WorkspaceActivation & { changed: boolean }> {
  if (!isAccountScope(account.scope)) throw new Error("Account scope is invalid.");
  const normalized: LoggerAccountBinding = {
    scope: account.scope,
    label: cleanLabelPart(account.label) || "Account",
  };
  // Precompute digest before opening the transaction so awaiting crypto never auto-commits it.
  const isolated = await workspaceNamesForScope(normalized.scope);
  const accountKey = `${accountKeyPrefix}${normalized.scope}`;
  const db = await openDatabase();
  let activeRaw: unknown;
  let existingRaw: unknown;
  try {
    const store = db.transaction(objectStore, "readonly").objectStore(objectStore);
    [activeRaw, existingRaw] = await Promise.all([read(store, activeKey), read(store, accountKey)]);
  } finally {
    db.close();
  }
  const active = parseWorkspace(activeRaw) ?? defaultLoggerWorkspace();
  const existing = parseWorkspace(existingRaw);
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
  const changed =
    switched ||
    active.account?.scope !== next.account?.scope ||
    active.account?.label !== next.account?.label;
  return previousAccount
    ? { workspace: next, previousAccount, switched, changed }
    : { workspace: next, switched, changed };
}

export async function commitAccountWorkspace(workspace: LoggerWorkspace): Promise<void> {
  const parsed = parseWorkspace(workspace);
  if (!parsed?.account) {
    throw new Error("Account binding is required to commit a Logger workspace.");
  }
  const db = await openDatabase();
  try {
    const tx = db.transaction(objectStore, "readwrite", { durability: "strict" });
    const done = committed(tx);
    const store = tx.objectStore(objectStore);
    store.put(parsed, `${accountKeyPrefix}${parsed.account.scope}`);
    store.put(parsed, activeKey);
    await done;
  } finally {
    db.close();
  }
}

export async function activateAccountWorkspace(
  account: LoggerAccountBinding
): Promise<WorkspaceActivation> {
  const plan = await planAccountWorkspace(account);
  await commitAccountWorkspace(plan.workspace);
  return plan.previousAccount
    ? { workspace: plan.workspace, previousAccount: plan.previousAccount, switched: plan.switched }
    : { workspace: plan.workspace, switched: plan.switched };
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
