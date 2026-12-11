import { createHash, randomUUID } from "node:crypto";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import { StorageClient } from "@ofsdk/storage-client";
import {
  type APIRequestContext,
  type Browser,
  type BrowserContext,
  expect,
  type Page,
  test,
} from "@playwright/test";
import {
  chainRendezvousOrigin,
  dataRoot,
  managementOrigin,
  nodeOrigin,
  passwordManagerOrigin,
} from "./sync-test-config.js";

type CapturedStorageIdentity = {
  clientId?: string;
  subjectToken?: string;
  exchangeCount: number;
};
type SqlCell = { type: string; value?: unknown };
type SqlRow = Record<string, SqlCell>;
type RemoteSnapshot = {
  resourceId: string;
  vaults: SqlRow[];
  secrets: SqlRow[];
  folders: SqlRow[];
  lockSettings: SqlRow[];
};

const storageAudience = "storage:databases";

function captureStorageIdentity(page: Page, selectionRequests: string[]): CapturedStorageIdentity {
  const identity: CapturedStorageIdentity = { exchangeCount: 0 };
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (/\/devices\/[^/]+\/selection(?:\/|$)/.test(url.pathname)) {
      selectionRequests.push(`${request.method()} ${url.pathname}`);
    }
    if (url.origin !== new URL(nodeOrigin).origin || !url.pathname.endsWith("/idp/oauth2/token"))
      return;
    const body = request.postData();
    if (!body) return;
    const values = new URLSearchParams(body);
    if (values.get("grant_type") !== "urn:ietf:params:oauth:grant-type:token-exchange") return;
    identity.exchangeCount++;
    if (values.get("resource") !== storageAudience) return;
    identity.clientId = values.get("client_id") ?? undefined;
    identity.subjectToken = values.get("subject_token") ?? undefined;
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

function storageClient(context: BrowserContext, identity: CapturedStorageIdentity): StorageClient {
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

function sqlRows(result: { columns: string[]; rows: unknown[][] }): SqlRow[] {
  return result.rows.map((row) =>
    Object.fromEntries(result.columns.map((column, index) => [column, row[index] as SqlCell]))
  );
}

async function readRemote(client: StorageClient): Promise<RemoteSnapshot | undefined> {
  const resource = await client.findSqlDatabaseByCreationKey("password-manager");
  if (!resource) return undefined;
  const result = await client.executeSql(
    resource.id,
    {
      statements: [
        { sql: "SELECT id, salt, iv, created_at, authentication, status FROM vaults", params: [] },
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
  const [vaults, secrets, folders, lockSettings] = result.results;
  if (!vaults || !secrets || !folders || !lockSettings) {
    throw new Error("Storage returned an incomplete Password Manager SQL snapshot");
  }
  return {
    resourceId: resource.id,
    vaults: sqlRows(vaults),
    secrets: sqlRows(secrets),
    folders: sqlRows(folders),
    lockSettings: sqlRows(lockSettings),
  };
}

function text(row: SqlRow, column: string): string {
  const cell = row[column];
  if (cell?.type !== "text" || typeof cell.value !== "string") {
    throw new Error(`Expected remote SQL text column ${column}`);
  }
  return cell.value;
}

function assertEnvelope(ciphertext: string, nonce: string) {
  expect(Buffer.from(ciphertext, "base64").byteLength).toBeGreaterThanOrEqual(16);
  expect(Buffer.from(nonce, "base64").byteLength).toBe(12);
}

function assertEncryptedSnapshot(snapshot: RemoteSnapshot, markers: string[]) {
  expect(snapshot.vaults).toHaveLength(1);
  expect(snapshot.secrets.length).toBeGreaterThanOrEqual(2);
  for (const row of snapshot.secrets) {
    assertEnvelope(text(row, "ciphertext"), text(row, "nonce"));
  }
  for (const row of snapshot.folders) {
    assertEnvelope(text(row, "ciphertext"), text(row, "nonce"));
  }
  for (const row of snapshot.lockSettings) {
    assertEnvelope(text(row, "ciphertext"), text(row, "nonce"));
  }
  const vault = snapshot.vaults[0];
  if (!vault) throw new Error("Storage returned no Password Manager vault row");
  const authentication = JSON.parse(text(vault, "authentication")) as {
    version?: number;
    ciphertext?: string;
    nonce?: string;
    accountKeyEnvelope?: unknown;
  };
  expect(authentication.version).toBe(2);
  expect(authentication.accountKeyEnvelope).toBeDefined();
  assertEnvelope(authentication.ciphertext ?? "", authentication.nonce ?? "");

  const remoteText = JSON.stringify(snapshot);
  for (const marker of markers) expect(remoteText).not.toContain(marker);
}

async function persistenceFiles(directory: string): Promise<Buffer[]> {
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

function persistenceFingerprint(files: Buffer[]): string {
  const hash = createHash("sha256");
  for (const file of files.slice().sort(Buffer.compare)) {
    hash.update(String(file.byteLength));
    hash.update(file);
  }
  return hash.digest("hex");
}

async function setUpInstallation(page: Page, username: string, password: string) {
  const setupCode = (await readFile(join(dataRoot, "node-admission/state"), "utf8")).trim();
  if (!setupCode) throw new Error("The fresh Node did not write its protected setup code");

  await page.goto(`${managementOrigin}/setup`);
  await page.getByLabel("Node setup code").fill(setupCode);
  await page.getByRole("button", { name: "Start a new Installation" }).click();
  await expect(page).toHaveURL(`${managementOrigin}/setup/installation`);
  await page.getByLabel("Administrator username").fill(username);
  await page.getByLabel("Administrator password").fill(password);
  await page.getByRole("button", { name: "Create", exact: true }).click();
  await expect(page).toHaveURL(`${managementOrigin}/signin`, { timeout: 120_000 });
  await page.getByLabel("Username").fill(username);
  await page.getByLabel("Password").fill(password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  try {
    await expect(page).toHaveURL(`${managementOrigin}/`, { timeout: 30_000 });
  } catch (cause) {
    const pageText = (await page.locator("body").innerText()).trim();
    throw new Error(`Management sign-in did not complete at ${page.url()}: ${pageText}`, { cause });
  }
}

async function createVaultAndRecords(
  page: Page,
  masterPassword: string,
  markers: readonly [string, string]
) {
  const [secretMarker, noteMarker] = markers;
  const vaultName = `Acceptance vault ${randomUUID()}`;
  const loginName = `Encrypted login ${randomUUID()}`;
  const noteName = `Encrypted note ${randomUUID()}`;

  await page.goto(passwordManagerOrigin);
  await page.getByRole("button", { name: "Create new vault" }).click();
  await page.getByLabel("Vault name").fill(vaultName);
  await page.getByLabel("Master password", { exact: true }).fill(masterPassword);
  await page.getByLabel("Confirm password").fill(masterPassword);
  await page.getByRole("button", { name: "Create vault", exact: true }).click();
  await expect(page).toHaveURL(`${passwordManagerOrigin}/vault`);

  await page.getByRole("button", { name: "New item" }).click();
  await page.getByRole("menuitem", { name: "New login" }).click();
  await page.getByLabel("Name", { exact: true }).fill(loginName);
  await page.getByLabel("Username", { exact: true }).fill(`user-${randomUUID()}`);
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
  return { loginName, noteName };
}

async function signInFromPasswordManager(
  page: Page,
  usernameValue: string,
  passwordValue: string,
  backupOnly = false
) {
  await page.getByRole("link", { name: "Sign in to sync" }).click();
  await page.waitForURL(`${passwordManagerOrigin}/login`, { timeout: 30_000 });
  const loginUrl = page.url();
  await page
    .getByRole("button", {
      name: backupOnly ? "Sign in for ChainTrust backup only" : "Sign in with IdP",
      exact: true,
    })
    .click();
  await page.waitForURL((url) => url.href !== loginUrl, { timeout: 60_000 });

  for (let step = 0; step < 5 && new URL(page.url()).origin !== passwordManagerOrigin; step++) {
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
        .waitForURL((url) => url.origin === passwordManagerOrigin, { timeout: 60_000 })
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

  await expect(page).toHaveURL(passwordManagerOrigin, { timeout: 60_000 });
  await expect(page.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
}

function changedSecretCiphertext(before: RemoteSnapshot, after: RemoteSnapshot): boolean {
  const previous = new Map(before.secrets.map((row) => [text(row, "id"), text(row, "ciphertext")]));
  return after.secrets.some((row) => {
    const prior = previous.get(text(row, "id"));
    return prior !== undefined && prior !== text(row, "ciphertext");
  });
}

function snapshotFingerprint(snapshot: RemoteSnapshot): string {
  const rows = [snapshot.vaults, snapshot.secrets, snapshot.folders, snapshot.lockSettings].map(
    (table) => table.map((row) => JSON.stringify(row)).sort()
  );
  return JSON.stringify(rows);
}

async function waitForRemote(
  client: StorageClient,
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
            latest = await readRemote(client);
            if (!latest) {
              lastState = "The Password Manager Resource is not visible";
              return false;
            }
            lastState = `Resource ${latest.resourceId} has ${latest.secrets.length} secret rows`;
            return predicate(latest);
          } catch (cause) {
            lastState = cause instanceof Error ? `${cause.name}: ${cause.message}` : String(cause);
            return false;
          }
        },
        { timeout: 60_000, intervals: [250, 500, 1000] }
      )
      .toBe(true);
  } catch (cause) {
    throw new Error(`${outcome}. Last authorized read: ${lastState}`, { cause });
  }
  if (!latest) throw new Error(`${outcome}: Storage returned no Resource`);
  return latest;
}

async function createSignedInProfile(
  browser: Browser,
  username: string,
  password: string,
  selectionRequests: string[],
  contexts: BrowserContext[]
) {
  const context = await browser.newContext({ ignoreHTTPSErrors: true });
  contexts.push(context);
  const page = await context.newPage();
  const identity = captureStorageIdentity(page, selectionRequests);
  await page.goto(passwordManagerOrigin);
  await signInFromPasswordManager(page, username, password);
  await expect.poll(() => identity.subjectToken, { timeout: 30_000 }).toBeTruthy();
  return { context, page, client: storageClient(context, identity), identity };
}

async function unlockExistingVault(page: Page, masterPassword: string) {
  const vault = page.getByRole("button", { name: /^Encrypted vault ID:/ });
  await expect(vault).toHaveCount(1, { timeout: 60_000 });
  await vault.click();
  await page.getByLabel("Master password", { exact: true }).fill(masterPassword);
  await page.getByRole("button", { name: "Unlock", exact: true }).click();
  await expect(page).toHaveURL(`${passwordManagerOrigin}/vault`);
}

async function editLoginPassword(page: Page, loginName: string, newPassword: string) {
  await page.getByRole("button", { name: loginName, exact: true }).click();
  await page.getByRole("button", { name: "Edit", exact: true }).last().click();
  await expect(page.getByLabel("Password", { exact: true })).toBeVisible();
  await page.getByLabel("Password", { exact: true }).fill(newPassword);
  await page.getByLabel("Confirm password", { exact: true }).fill(newPassword);
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(page).toHaveURL(`${passwordManagerOrigin}/vault`);
  await expect(page.getByRole("button", { name: loginName, exact: true })).toBeVisible();
}

async function warmLoginEditor(page: Page, loginName: string) {
  await page.getByRole("button", { name: "Close details", exact: true }).click();
  await page.getByRole("button", { name: loginName, exact: true }).click();
  await page.getByRole("button", { name: "Edit", exact: true }).last().click();
  await expect(page.getByLabel("Password", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("button", { name: loginName, exact: true })).toBeVisible();
}

async function moveItemToTrash(page: Page, itemName: string) {
  const item = page.getByRole("button", { name: itemName, exact: true });
  const row = page.getByRole("listitem").filter({ has: item });
  await row.getByRole("button", { name: "Delete", exact: true }).click();
  await page.getByRole("button", { name: "Confirm delete", exact: true }).click();
  await expect(page.getByRole("button", { name: itemName, exact: true })).toHaveCount(0);
}

async function verifyLoginPassword(page: Page, loginName: string, password: string) {
  await page.getByRole("button", { name: loginName, exact: true }).click();
  await page.getByRole("button", { name: "Show Password", exact: true }).click();
  await expect(page.getByText(password, { exact: true })).toBeVisible();
}

async function verifySecureNote(page: Page, noteName: string, note: string) {
  await page.getByRole("button", { name: "Close details", exact: true }).click();
  await page.getByRole("button", { name: noteName, exact: true }).click();
  await page.getByRole("button", { name: "Show Notes", exact: true }).click();
  await expect(page.getByText(note, { exact: true })).toBeVisible();
}

async function verifyMergedVault(
  page: Page,
  masterPassword: string,
  loginName: string,
  loginPassword: string,
  noteName: string
) {
  await unlockExistingVault(page, masterPassword);
  await expect(page.getByRole("button", { name: noteName, exact: true })).toHaveCount(0);
  await verifyLoginPassword(page, loginName, loginPassword);
  await page.getByRole("button", { name: "Trash", exact: true }).click();
  await expect(page.getByRole("listitem").filter({ hasText: noteName })).toBeVisible();
}

test("Password Manager synchronizes, restores, and merges encrypted vault history with a real Node", async ({
  browser,
  page,
}) => {
  const adminName = "owner-boundary-admin";
  const adminPassword = `node-admin-${randomUUID()}`;
  const masterPassword = `vault-master-${randomUUID()}`;
  const markers = [
    `secret-marker-${randomUUID()}`,
    `note-marker-${randomUUID()}`,
    `signed-out-marker-${randomUUID()}`,
    `offline-edit-marker-${randomUUID()}`,
  ] as const;
  const selectionRequests: string[] = [];
  const storageIdentity = captureStorageIdentity(page, selectionRequests);
  const contexts: BrowserContext[] = [];

  try {
    await setUpInstallation(page, adminName, adminPassword);
    const { loginName, noteName } = await createVaultAndRecords(page, masterPassword, [
      markers[0],
      markers[1],
    ]);
    const persistenceBeforeSync = persistenceFingerprint(await persistenceFiles(dataRoot));
    await signInFromPasswordManager(page, adminName, adminPassword);

    await expect.poll(() => storageIdentity.subjectToken, { timeout: 30_000 }).toBeTruthy();
    const client = storageClient(page.context(), storageIdentity);
    const firstUpload = await waitForRemote(
      client,
      (snapshot) => snapshot.secrets.length >= 2,
      "Storage did not expose the uploaded vault"
    );
    await expect(page.getByRole("status")).toHaveText("Sync status: Synced", { timeout: 30_000 });

    assertEncryptedSnapshot(firstUpload, [...markers, masterPassword]);

    const firstPersistence = await persistenceFiles(dataRoot);
    expect(firstPersistence.length).toBeGreaterThan(0);
    expect(persistenceFingerprint(firstPersistence)).not.toBe(persistenceBeforeSync);
    for (const file of firstPersistence) {
      for (const marker of [markers[0], markers[1], masterPassword]) {
        expect(file.includes(Buffer.from(marker))).toBe(false);
      }
    }

    await unlockExistingVault(page, masterPassword);
    await editLoginPassword(page, loginName, markers[2]);
    const onlineEdit = await waitForRemote(
      client,
      (snapshot) => changedSecretCiphertext(firstUpload, snapshot),
      "The later Password Manager edit did not change remote ciphertext"
    );
    await expect(page.getByRole("status")).toHaveText("Sync status: Synced");
    expect(onlineEdit.resourceId).toBe(firstUpload.resourceId);
    assertEncryptedSnapshot(onlineEdit, [...markers, masterPassword]);

    await page.goto(passwordManagerOrigin);
    await expect(page.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(page.getByRole("link", { name: "Sign in to sync" })).toBeVisible();
    const exchangesAfterSignOut = storageIdentity.exchangeCount;
    await page.waitForTimeout(1500);
    expect(storageIdentity.exchangeCount).toBe(exchangesAfterSignOut);

    const beforeSignedOutEdit = await readRemote(client);
    if (!beforeSignedOutEdit) throw new Error("The signed-out Resource disappeared");
    await unlockExistingVault(page, masterPassword);
    await editLoginPassword(page, loginName, markers[3]);
    await page.waitForTimeout(1500);
    const afterSignedOutEdit = await readRemote(client);
    if (!afterSignedOutEdit) throw new Error("The signed-out Resource disappeared");
    expect(snapshotFingerprint(afterSignedOutEdit)).toBe(snapshotFingerprint(beforeSignedOutEdit));
    expect(storageIdentity.exchangeCount).toBe(exchangesAfterSignOut);

    await signInFromPasswordManager(page, adminName, adminPassword);
    await expect
      .poll(() => storageIdentity.exchangeCount, { timeout: 30_000 })
      .toBeGreaterThan(exchangesAfterSignOut);
    const signedInAgain = await waitForRemote(
      client,
      (snapshot) => changedSecretCiphertext(afterSignedOutEdit, snapshot),
      "The signed-out local edit did not synchronize after sign-in"
    );
    expect(signedInAgain.resourceId).toBe(firstUpload.resourceId);
    assertEncryptedSnapshot(signedInAgain, [...markers, masterPassword]);

    const resources = await client.listSqlDatabases();
    expect(
      resources
        .filter((resource) => resource.name === "password-manager")
        .map((resource) => resource.id)
    ).toEqual([firstUpload.resourceId]);

    const profileA = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );

    await unlockExistingVault(profileA.page, masterPassword);
    await verifyLoginPassword(profileA.page, loginName, markers[3]);
    await verifySecureNote(profileA.page, noteName, markers[1]);
    await warmLoginEditor(profileA.page, loginName);

    const profileB = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );

    await unlockExistingVault(profileB.page, masterPassword);
    await verifyLoginPassword(profileB.page, loginName, markers[3]);
    await verifySecureNote(profileB.page, noteName, markers[1]);

    const branchBase = await readRemote(client);
    if (!branchBase) throw new Error("The synchronized Resource disappeared before offline edits");
    await profileA.context.setOffline(true);
    await editLoginPassword(profileA.page, loginName, markers[2]);
    await profileB.context.setOffline(true);
    await moveItemToTrash(profileB.page, noteName);

    await profileA.context.setOffline(false);
    await profileA.page.reload();
    const afterBranchA = await waitForRemote(
      client,
      (snapshot) => changedSecretCiphertext(branchBase, snapshot),
      "The first independent offline edit did not reach Storage"
    );
    assertEncryptedSnapshot(afterBranchA, [...markers, masterPassword]);

    await profileB.context.setOffline(false);
    await profileB.page.reload();
    const afterBranchB = await waitForRemote(
      client,
      (snapshot) => changedSecretCiphertext(afterBranchA, snapshot),
      "The independent offline deletion did not merge into Storage"
    );
    expect(afterBranchB.resourceId).toBe(firstUpload.resourceId);
    assertEncryptedSnapshot(afterBranchB, [...markers, masterPassword]);

    const restored = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    const restoredSnapshot = await waitForRemote(
      restored.client,
      (snapshot) => snapshot.resourceId === firstUpload.resourceId && snapshot.secrets.length >= 2,
      "A clean browser profile did not read the merged Resource"
    );
    assertEncryptedSnapshot(restoredSnapshot, [...markers, masterPassword]);
    await verifyMergedVault(restored.page, masterPassword, loginName, markers[2], noteName);

    expect(selectionRequests).toEqual([]);
    const finalPersistence = await persistenceFiles(dataRoot);
    expect(finalPersistence.length).toBeGreaterThan(0);
    for (const file of finalPersistence) {
      for (const marker of [...markers, masterPassword]) {
        expect(file.includes(Buffer.from(marker))).toBe(false);
      }
    }
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});

test("ChainTrust backup uses explicit consent and restores under a new Endpoint", async ({
  browser,
  page,
}) => {
  const username = "chain-trust-owner";
  const password = `node-admin-${randomUUID()}`;
  const phrase = `separate-recovery-${randomUUID()}`;
  await setUpInstallation(page, username, password);
  await page.goto(passwordManagerOrigin);
  await expect(page.getByText("Service Node ChainTrust backup")).toHaveCount(0);
  async function rendezvous(tab: Page) {
    await tab.route("**/chain-rendezvous/**", async (route) => {
      const target = new URL(new URL(route.request().url()).pathname, chainRendezvousOrigin);
      await route.fulfill({ response: await route.fetch({ url: target.href }) });
    });
  }
  async function inspect(tab: Page, invitation: string) {
    await tab.getByLabel("Peer invitation").fill(invitation);
    await tab.getByRole("button", { name: "Inspect invitation" }).click();
    await expect(tab.getByRole("button", { name: "Approve peer and start" })).toBeVisible();
  }
  async function approve(tab: Page) {
    await tab.getByRole("button", { name: "Approve peer and start" }).click();
  }
  const peerContext = await browser.newContext({ ignoreHTTPSErrors: true });
  const peer = await peerContext.newPage();
  await Promise.all([rendezvous(page), rendezvous(peer), peer.goto(passwordManagerOrigin)]);
  await page.getByRole("button", { name: "Create invitation" }).click();
  const old = await page.getByLabel("Your invitation", { exact: true }).inputValue();
  await inspect(peer, old);
  const peerInvitation = await peer.getByLabel("Your invitation", { exact: true }).inputValue();
  await inspect(page, peerInvitation);
  await Promise.all([approve(page), approve(peer)]);
  await expect(page.getByText("Direct sync complete", { exact: true })).toBeVisible({
    timeout: 55_000,
  });
  await signInFromPasswordManager(page, username, password);
  await page.getByText("Service Node ChainTrust backup").click();
  await expect(page.getByText(/already bound to a different sync scope/)).toBeVisible();
  const upload = page.getByRole("button", { name: "Upload trust backup" });
  await page.getByLabel("Your direct sync invitation").fill(old);
  await page.getByLabel("Recovery phrase", { exact: true }).fill(phrase);
  await page.getByLabel("Confirm recovery phrase").fill(phrase);
  await expect(upload).toBeDisabled();
  await page.getByRole("checkbox", { name: /I consent/ }).check();
  await upload.click();
  const receiptText = page.getByLabel("Latest recovery receipt");
  await expect(receiptText).toBeVisible();
  const receipt = await receiptText.inputValue();
  expect(receipt).not.toContain(phrase);

  const second = await browser.newContext({ ignoreHTTPSErrors: true });
  try {
    const restored = await second.newPage();
    await rendezvous(restored);
    await restored.goto(passwordManagerOrigin);
    await signInFromPasswordManager(restored, username, password, true);
    await restored.getByText("Service Node ChainTrust backup").click();
    await restored.getByRole("button", { name: "Restore trust", exact: true }).click();
    const restore = async (text: string) => {
      await restored.getByLabel("Recovery receipt", { exact: true }).fill(text);
      await restored.getByLabel("Recovery phrase", { exact: true }).fill(phrase);
      const button = restored.getByRole("button", { name: "Restore trust backup" });
      await expect(button).toBeDisabled();
      await restored.getByRole("checkbox", { name: /I consent/ }).check();
      await button.click();
    };
    await restore(JSON.stringify({ ...JSON.parse(receipt), databaseId: randomUUID() }));
    await expect(
      restored.getByText("Could not restore ChainTrust.", { exact: false })
    ).toBeVisible();
    await restore(
      JSON.stringify({
        ...JSON.parse(receipt),
        invitation: old.replace(/:[0-9a-f]{64}$/, `:${"ab".repeat(32)}`),
      })
    );
    await expect(
      restored.getByText("Could not restore ChainTrust.", { exact: false })
    ).toBeVisible();
    await restore(receipt);
    const invitation = restored.getByLabel("New direct sync invitation");
    await expect(invitation).toBeVisible();
    const fresh = await invitation.inputValue();
    expect(fresh).not.toBe(old);
    expect(fresh.split(":")[1]).toBe(old.split(":")[1]);
    await restored.reload();
    await restored.getByRole("button", { name: "Sign out", exact: true }).click();
    await inspect(restored, peerInvitation);
    await expect(restored.getByLabel("Your invitation", { exact: true })).toHaveValue(fresh);
    await approve(restored);
    await expect(restored.getByText("Waiting for mutual approval", { exact: true })).toBeVisible();
    await expect(restored.getByText("Direct sync complete", { exact: true })).toHaveCount(0);
    await peer.getByRole("button", { name: "Revoke peer and stop" }).click();
    await inspect(peer, fresh);
    await approve(peer);
    await expect(restored.getByText("Direct sync complete", { exact: true })).toBeVisible({
      timeout: 55_000,
    });
  } finally {
    await Promise.all([second.close(), peerContext.close()]);
  }
});
