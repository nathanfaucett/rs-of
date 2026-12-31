import { app, imagesName, recordsName } from "$lib/app";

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

const keyPrefix = "workspace:";
const activeKey = `${keyPrefix}active`;
const accountKeyPrefix = `${keyPrefix}account:`;
const maxAccountLabelLength = 120;
const workspaceNamePattern = /^[A-Za-z0-9](?:[A-Za-z0-9._~-]*[A-Za-z0-9])?$/;
// biome-ignore lint/suspicious/noControlCharactersInRegex: strip ASCII control and Unicode bidi characters from display labels.
const unsafeLabelChars = /[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g;

export function defaultLoggerWorkspace(): LoggerWorkspace {
  return {
    databaseName: recordsName,
    fileSystemName: imagesName,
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
    databaseName: app.name("records", suffix),
    fileSystemName: app.name("images", suffix),
  };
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
  return parseWorkspace(await app.local.get(activeKey)) ?? defaultLoggerWorkspace();
}

export async function planAccountWorkspace(
  account: LoggerAccountBinding
): Promise<WorkspaceActivation & { changed: boolean }> {
  if (!isAccountScope(account.scope)) throw new Error("Account scope is invalid.");
  const normalized: LoggerAccountBinding = {
    scope: account.scope,
    label: cleanLabelPart(account.label) || "Account",
  };
  const isolated = await workspaceNamesForScope(normalized.scope);
  const [activeRaw, existingRaw] = await Promise.all([
    app.local.get(activeKey),
    app.local.get(`${accountKeyPrefix}${normalized.scope}`),
  ]);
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
  const { account } = parsed;
  await app.local.update(async (settings) => {
    for (const { value } of await settings.scanPrefix(keyPrefix)) {
      const saved = parseWorkspace(value);
      if (
        saved?.account &&
        saved.databaseName === parsed.databaseName &&
        saved.account.scope !== account.scope
      ) {
        throw new Error("Another tab signed in with a different account. Sign in again.");
      }
    }
    await settings.set(`${accountKeyPrefix}${account.scope}`, parsed);
    await settings.set(activeKey, parsed);
  });
}

export async function clearLoggerWorkspaces(): Promise<void> {
  await app.local.update(async (settings) => {
    for (const { key } of await settings.scanPrefix(keyPrefix)) await settings.delete(key);
  });
}
