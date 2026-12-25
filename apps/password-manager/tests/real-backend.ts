import { randomUUID } from "node:crypto";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import { StorageClient } from "@ofsdk/storage-client";
import type { APIRequestContext, Browser, BrowserContext, Page } from "@playwright/test";
import { expect } from "@playwright/test";

export type CapturedStorageIdentity = {
  clientId?: string;
  subjectToken?: string;
  exchangeCount: number;
};
export type SqlCell = { type: string; value?: unknown };
export type SqlRow = Record<string, SqlCell>;
export type RemoteSnapshot = {
  resourceId: string;
  vaults: SqlRow[];
  protectedKeys: SqlRow[];
  secrets: SqlRow[];
  folders: SqlRow[];
  lockSettings: SqlRow[];
};

export function captureStorageIdentity(
  page: Page | BrowserContext,
  nodeOrigin: string,
  selectionRequests: string[]
): CapturedStorageIdentity {
  const identity: CapturedStorageIdentity = { exchangeCount: 0 };
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (/\/devices\/[^/]+\/selection(?:\/|$)/.test(url.pathname)) {
      selectionRequests.push(`${request.method()} ${url.pathname}`);
    }
    if (url.origin !== new URL(nodeOrigin).origin) return;
    if (!url.pathname.endsWith("/idp/oauth2/token")) return;
    const body = request.postData();
    if (!body) return;
    const values = new URLSearchParams(body);
    if (values.get("grant_type") !== "urn:ietf:params:oauth:grant-type:token-exchange") return;
    identity.exchangeCount++;
    // Some exchanges omit the Client; keep the last exchange that named one.
    const clientId = values.get("client_id");
    if (clientId) identity.clientId = clientId;
    const userToken = values.get("subject_token");
    if (userToken) identity.subjectToken = userToken;
  });
  return identity;
}

function fetchThroughBrowserContext(request: APIRequestContext): typeof fetch {
  return async (input, init) => {
    const body = init?.body;
    const headers = new Headers(init?.headers);
    const data =
      typeof body === "string"
        ? body
        : body instanceof URLSearchParams
          ? body.toString()
          : body instanceof Uint8Array
            ? Buffer.from(body)
            : undefined;
    if (body instanceof URLSearchParams && !headers.has("content-type")) {
      headers.set("content-type", "application/x-www-form-urlencoded;charset=UTF-8");
    }
    const response = await request.fetch(String(input), {
      method: init?.method,
      headers: Object.fromEntries(headers.entries()),
      data,
      timeout: 30_000,
    });
    const responseBody = await response.body();
    return new Response(responseBody.byteLength > 0 ? responseBody.toString("utf8") : null, {
      status: response.status(),
      statusText: response.statusText(),
      headers: response.headers(),
    });
  };
}

export function storageClient(
  context: BrowserContext,
  nodeOrigin: string,
  identity: CapturedStorageIdentity
): StorageClient {
  if (!identity.clientId || !identity.subjectToken) {
    throw new Error("Password Manager did not request a Storage database token");
  }
  return new StorageClient({
    idpBaseUrl: `${nodeOrigin}/idp`,
    storageBaseUrl: `${nodeOrigin}/storage`,
    clientId: identity.clientId,
    bearerToken: () => identity.subjectToken as string,
    fetch: fetchThroughBrowserContext(context.request),
  });
}

export function sqlRows(result: { columns: string[]; rows: unknown[][] }): SqlRow[] {
  return result.rows.map((row) =>
    Object.fromEntries(result.columns.map((column, index) => [column, row[index] as SqlCell]))
  );
}

export async function readRemote(
  client: StorageClient,
  resourceId: string
): Promise<RemoteSnapshot> {
  const result = await client.executeSql(
    resourceId,
    {
      statements: [
        {
          sql: "SELECT id, name, created_at, status FROM vaults",
          params: [],
        },
        { sql: "SELECT id, vault_id, ciphertext FROM protected_vault_keys", params: [] },
        {
          sql: "SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM secrets",
          params: [],
        },
        {
          sql: "SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM folders",
          params: [],
        },
        { sql: "SELECT vault_id, ciphertext, nonce, updated_at FROM lock_settings", params: [] },
      ],
    },
    ["read"]
  );
  const [vaults, protectedKeys, secrets, folders, lockSettings] = result.results;
  if (!vaults || !protectedKeys || !secrets || !folders || !lockSettings) {
    throw new Error("Storage returned an incomplete Password Manager SQL snapshot");
  }
  return {
    resourceId,
    vaults: sqlRows(vaults),
    protectedKeys: sqlRows(protectedKeys),
    secrets: sqlRows(secrets),
    folders: sqlRows(folders),
    lockSettings: sqlRows(lockSettings),
  };
}

export function text(row: SqlRow, column: string): string {
  const cell = row[column];
  if (cell?.type !== "text" || typeof cell.value !== "string") {
    throw new Error(`Expected remote SQL text column ${column}`);
  }
  return cell.value;
}

export function assertEnvelope(ciphertext: string, nonce: string) {
  expect(Buffer.from(ciphertext, "base64").byteLength).toBeGreaterThanOrEqual(16);
  expect(Buffer.from(nonce, "base64").byteLength).toBe(12);
}

export function snapshotFingerprint(snapshot: RemoteSnapshot): string {
  const rows = [snapshot.vaults, snapshot.secrets, snapshot.folders, snapshot.lockSettings].map(
    (table) => table.map((row) => JSON.stringify(row)).sort()
  );
  return JSON.stringify(rows);
}

export function changedSecretCiphertext(before: RemoteSnapshot, after: RemoteSnapshot): boolean {
  const previous = new Map(before.secrets.map((row) => [text(row, "id"), text(row, "ciphertext")]));
  return after.secrets.some((row) => {
    const prior = previous.get(text(row, "id"));
    return prior !== undefined && prior !== text(row, "ciphertext");
  });
}

/** Starts a fresh local Node and signs the first User in to the Management application. */
export async function setUpInstallation(
  page: Page,
  origin: string,
  dataRoot: string,
  username: string,
  password: string
) {
  const setupCode = (await readFile(join(dataRoot, "node-admission/state"), "utf8")).trim();
  if (!setupCode) throw new Error("The fresh Node did not write its protected setup code");

  await page.goto(`${origin}/setup`);
  await page.getByText("Start a new Installation", { exact: true }).click();
  await page.getByLabel("Node setup code").fill(setupCode);
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page).toHaveURL(`${origin}/setup/installation`);
  await page.locator('input[autocomplete="username"]').fill(username);
  await page.locator('input[autocomplete="new-password"]').fill(password);
  await page.getByRole("button", { name: "Create", exact: true }).click();
  await expect(page).toHaveURL(`${origin}/signin`, { timeout: 120_000 });
  await page.getByLabel("Username").fill(username);
  await page.getByLabel("Password").fill(password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${origin}/`, { timeout: 60_000 });
}

/** Adds one more User to the Installation, as the signed-in administrator. */
export async function createUser(
  page: Page,
  origin: string,
  name: string,
  email: string,
  password: string
) {
  await page.goto(`${origin}/users`);
  await page.getByRole("button", { name: "Add user" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible();
  await dialog.getByLabel("Name").fill(name);
  await dialog.getByLabel("Email").fill(email);
  await dialog.getByLabel("Password").fill(password);
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("link", { name, exact: true })).toBeVisible();
}

export async function signInFromPasswordManager(
  page: Page,
  origin: string,
  usernameValue: string,
  passwordValue: string
) {
  // Sync sign-in lives in Settings; the vault selector only links there.
  if (new URL(page.url()).pathname !== "/settings") await page.goto(`${origin}/settings`);
  await page.getByRole("button", { name: "Sign in to sync" }).click();
  await page.waitForURL((url) => url.origin !== origin, { timeout: 60_000 });

  await completeAuthorization(page, origin, usernameValue, passwordValue);
  await expect(page).toHaveURL(origin, { timeout: 60_000 });
  await page.getByRole("link", { name: "Sync and device settings" }).click();
  await expect(page.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
  await page.goto(origin);
}

export async function completeAuthorization(
  page: Page,
  origin: string,
  usernameValue: string,
  passwordValue: string
) {
  const returnedToApp = (url: URL) => `${url.protocol}//${url.host}` === origin;
  for (let step = 0; step < 5 && !returnedToApp(new URL(page.url())); step++) {
    const next = await Promise.race([
      page
        .getByLabel("Username", { exact: true })
        .waitFor({ state: "visible", timeout: 60_000 })
        .then(() => "credentials" as const)
        .catch(() => null),
      page
        .getByRole("button", { name: /^Accept$/i })
        .waitFor({ state: "visible", timeout: 60_000 })
        .then(() => "registration" as const)
        .catch(() => null),
      page
        .getByRole("button", { name: /^Allow$/i })
        .waitFor({ state: "visible", timeout: 60_000 })
        .then(() => "consent" as const)
        .catch(() => null),
      page
        .waitForURL(returnedToApp, { timeout: 60_000 })
        .then(() => "returned" as const)
        .catch(() => null),
    ]);

    if (next === "returned") break;
    if (!next) throw new Error(`IdP sign-in stopped at ${page.url()}`);
    const priorUrl = page.url();
    if (next === "credentials") {
      await page.getByLabel("Username", { exact: true }).fill(usernameValue);
      await page.getByLabel("Password", { exact: true }).fill(passwordValue);
      await page.getByRole("button", { name: "Sign in", exact: true }).click();
    } else {
      await page
        .getByRole("button", { name: next === "registration" ? /^Accept$/i : /^Allow$/i })
        .click();
    }
    await page.waitForURL((url) => url.href !== priorUrl, { timeout: 60_000 });
  }
}

export async function createVaultAndRecords(
  page: Page,
  origin: string,
  masterPassword: string,
  markers: readonly [string, string]
) {
  const [secretMarker, noteMarker] = markers;
  const vaultName = `Acceptance vault ${randomUUID()}`;
  const loginName = `Encrypted login ${randomUUID()}`;
  const noteName = `Encrypted note ${randomUUID()}`;
  const loginUsername = `vault-user-${randomUUID()}`;

  await page.goto(origin);
  await page.getByRole("button", { name: "Create new vault" }).click();
  await page.getByLabel("Vault name").fill(vaultName);
  await page.getByLabel("Master password", { exact: true }).fill(masterPassword);
  await page.getByLabel("Confirm password").fill(masterPassword);
  await page.getByRole("button", { name: "Create vault", exact: true }).click();
  await expect(page).toHaveURL(new URL("/vault", origin).href);

  await page.getByRole("button", { name: "New item" }).click();
  await page.getByRole("menuitem", { name: "New login" }).click();
  await page.getByLabel("Name", { exact: true }).fill(loginName);
  await page.getByLabel("Username", { exact: true }).fill(loginUsername);
  await page.getByLabel("Password", { exact: true }).fill(secretMarker);
  await page.getByLabel("Confirm password", { exact: true }).fill(secretMarker);
  await page.getByRole("button", { name: "Create item", exact: true }).click();
  await expect(page.getByRole("button", { name: loginName, exact: true })).toBeVisible();

  await page.getByRole("button", { name: "New item" }).click();
  await page.getByRole("menuitem", { name: "New secure note" }).click();
  await page.getByLabel("Name", { exact: true }).fill(noteName);
  await page.getByLabel("Notes", { exact: true }).fill(noteMarker);
  await page.getByRole("button", { name: "Create item", exact: true }).click();
  await expect(page.getByRole("button", { name: noteName, exact: true })).toBeVisible();
  return { vaultName, loginName, loginUsername, noteName };
}

export async function createSignedInProfile(
  browser: Browser,
  origin: string,
  nodeOrigin: string,
  username: string,
  password: string,
  selectionRequests: string[],
  contexts: BrowserContext[]
) {
  const context = await browser.newContext({ ignoreHTTPSErrors: true });
  contexts.push(context);
  const page = await context.newPage();
  const identity = captureStorageIdentity(page, nodeOrigin, selectionRequests);
  await page.goto(origin);
  await signInFromPasswordManager(page, origin, username, password);
  await expect.poll(() => identity.subjectToken, { timeout: 30_000 }).toBeTruthy();
  return { context, page, client: storageClient(context, nodeOrigin, identity), identity };
}

export async function unlockExistingVault(
  page: Page,
  origin: string,
  vaultName: string,
  masterPassword: string
) {
  const vault = page.getByRole("button", { name: vaultName, exact: true });
  await expect(vault).toHaveCount(1, { timeout: 60_000 });
  await vault.click();
  await page.getByLabel("Master password", { exact: true }).fill(masterPassword);
  await page.getByRole("button", { name: "Unlock", exact: true }).click();
  await expect(page).toHaveURL(new URL("/vault", origin).href);
}

export async function editLoginPassword(
  page: Page,
  origin: string,
  loginName: string,
  newPassword: string
) {
  await page.getByRole("button", { name: loginName, exact: true }).click();
  await page.getByRole("button", { name: "Edit", exact: true }).last().click();
  await expect(page.getByLabel("Password", { exact: true })).toBeVisible();
  await page.getByLabel("Password", { exact: true }).fill(newPassword);
  await page.getByLabel("Confirm password", { exact: true }).fill(newPassword);
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(page).toHaveURL(new URL("/vault", origin).href);
  await expect(page.getByRole("button", { name: loginName, exact: true })).toBeVisible();
}

export async function verifyLoginPassword(page: Page, loginName: string, password: string) {
  await page.getByRole("button", { name: loginName, exact: true }).click();
  await page.getByRole("button", { name: "Show Password", exact: true }).click();
  await expect(page.getByText(password, { exact: true })).toBeVisible();
}

export async function verifySecureNote(page: Page, noteName: string, note: string) {
  const close = page.getByRole("button", { name: "Close details", exact: true });
  if (await close.count()) await close.click();
  await page.getByRole("button", { name: noteName, exact: true }).click();
  await page.getByRole("button", { name: "Show Notes", exact: true }).click();
  await expect(page.getByText(note, { exact: true })).toBeVisible();
}

export async function persistenceFiles(directory: string): Promise<Buffer[]> {
  const entries = await readdir(directory, { withFileTypes: true });
  const nested = await Promise.all(
    entries.map(async (entry) => {
      const path = join(directory, entry.name);
      return entry.isDirectory()
        ? persistenceFiles(path)
        : entry.isFile()
          ? [await readFile(path)]
          : [];
    })
  );
  return nested.flat();
}

export async function waitForRemote(
  client: StorageClient,
  resourceId: string,
  predicate: (snapshot: RemoteSnapshot) => boolean,
  outcome: string
): Promise<RemoteSnapshot> {
  let latest: RemoteSnapshot | undefined;
  let lastState = "No authorized read completed";
  try {
    await expect
      .poll(
        async () => {
          try {
            latest = await readRemote(client, resourceId);
            lastState = `Resource ${latest.resourceId} has ${latest.secrets.length} secret rows`;
            return predicate(latest);
          } catch (cause) {
            lastState = cause instanceof Error ? `${cause.name}: ${cause.message}` : String(cause);
            return false;
          }
        },
        { timeout: 180_000, intervals: [250, 500, 1000] }
      )
      .toBe(true);
  } catch (cause) {
    throw new Error(`${outcome}. Last authorized read: ${lastState}`, { cause });
  }
  if (!latest) throw new Error(`${outcome}: Storage returned no Resource`);
  return latest;
}

export async function linkLocalVault(page: Page, origin: string, password: string) {
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  const link = page.getByRole("button", { name: "Link vault to account", exact: true });
  await expect(link).toBeEnabled();
  await page.getByLabel("Account master password", { exact: true }).fill(password);
  const confirmation = page.getByLabel("Confirm account master password", { exact: true });
  if (await confirmation.isVisible()) await confirmation.fill(password);
  await link.click();
  await expect(page).toHaveURL(`${origin}/vault`);
}
