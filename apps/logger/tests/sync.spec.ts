import { createHash, randomUUID } from "node:crypto";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import type { ApplicationSdk } from "@ofsdk/sdk";
import { StorageClient } from "@ofsdk/storage-client";
import {
  type APIRequestContext,
  type Browser,
  type BrowserContext,
  type WebSocket as BrowserSocket,
  expect,
  type Page,
  test,
} from "@playwright/test";
import { expectFiles, writeImages } from "./photo-corpus.js";
import {
  dataRoot,
  loggerOrigin,
  managementOrigin,
  nodeOrigin,
  repositoryRoot,
} from "./sync-test-config.js";

declare global {
  interface Window {
    gateSdk: ApplicationSdk;
    gateStatus: { status: string; message?: string };
  }
}

type CapturedStorageIdentity = {
  clientId?: string;
  subjectToken?: string;
  exchangeCount: number;
};
type SqlCell = { type: string; value?: unknown };
type SqlRow = Record<string, SqlCell>;
type RemoteSnapshot = {
  resourceId: string;
  logs: SqlRow[];
  fields: SqlRow[];
  entries: SqlRow[];
  summaries: SqlRow[];
  attachments: SqlRow[];
};

const storageAudience = "storage:databases";

/** Anything that can query by role: a whole page or one part of it. */
type NoteScope = Pick<Page, "getByRole">;

/** A card with several items keeps the free text of each item behind one note icon. */
async function expandNotes(scope: NoteScope) {
  const show = scope.getByRole("button", { name: "Show notes" });
  for (let count = await show.count(); count > 0; count--) {
    await show.nth(0).click();
  }
}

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
    throw new Error("Logger did not request a Storage database token");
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
  const resource = await client.findSqlDatabaseByCreationKey("logger.records");
  if (!resource) return undefined;
  const result = await client.executeSql(
    resource.id,
    {
      statements: [
        {
          sql: "SELECT id, name, time_zone, grouping, schedule, created_at, updated_at FROM logs",
          params: [],
        },
        { sql: "SELECT id, log_id, kind, label, config FROM fields", params: [] },
        {
          sql: "SELECT id, log_id, occurred_at, values, created_at, updated_at FROM entries",
          params: [],
        },
        { sql: "SELECT id, log_id, occurred_at, text FROM summaries", params: [] },
        {
          sql: "SELECT id, log_id, entry_id, path, media_type, size_bytes FROM attachments",
          params: [],
        },
      ],
    },
    ["read"]
  );
  const [logs, fields, entries, summaries, attachments] = result.results;
  if (!logs || !fields || !entries || !summaries || !attachments) {
    throw new Error("Storage returned an incomplete Logger SQL snapshot");
  }
  return {
    resourceId: resource.id,
    logs: sqlRows(logs),
    fields: sqlRows(fields),
    entries: sqlRows(entries),
    summaries: sqlRows(summaries),
    attachments: sqlRows(attachments),
  };
}

function text(row: SqlRow, column: string, type: "text" | "uuid" = "text"): string {
  const cell = row[column];
  if (cell?.type !== type || typeof cell.value !== "string") {
    throw new Error(`Expected remote SQL ${type} column ${column}`);
  }
  return cell.value;
}

function entryTexts(snapshot: RemoteSnapshot): string[] {
  return snapshot.entries.map((row) => text(row, "values"));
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
  await page.getByRole("button", { name: "Continue", exact: true }).click();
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

async function createDiaryLogAndEntry(page: Page, marker: string) {
  await page.goto(loggerOrigin);
  await page.waitForLoadState("networkidle");
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: "Diary" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();

  await page.getByRole("button", { name: "Add Entry" }).click();
  await expect(page.getByRole("heading", { name: "New Entry" })).toBeVisible();
  await page.getByLabel("Date & Time").fill("2026-06-15T20:00");
  const entry = page.getByLabel("Entry", { exact: true });
  await entry.fill(marker);
  await expect(entry).toHaveValue(marker);
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await expect(page.getByText(marker, { exact: true })).toBeVisible();
}

async function openDiaryLog(page: Page) {
  await page.goto(loggerOrigin);
  await page.waitForLoadState("networkidle");
  await page.getByRole("main").getByRole("link", { name: /Diary/ }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
}

async function addEntry(page: Page, occurredAt: string, marker: string) {
  await page.getByRole("button", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill(occurredAt);
  await page.getByLabel("Entry", { exact: true }).fill(marker);
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await expect(page.getByText(marker, { exact: true })).toBeVisible();
}

async function editEntryText(page: Page, marker: string, from?: string) {
  // A record opens its details dialog first; Edit lives inside it.
  await page
    .getByRole("button", { name: new RegExp(from ?? marker) })
    .first()
    .click();
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await page.getByLabel("Entry", { exact: true }).fill(marker);
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await expect(page.getByText(marker, { exact: true })).toBeVisible();
}

async function warmEntryRoutes(page: Page, text: string) {
  // Dev-mode SvelteKit lazy-loads route chunks from the dev server, which an
  // offline context cannot reach. Pre-visit the edit and new-entry routes so
  // offline client-side navigation stays in memory (same trick as the
  // password-manager sync suite's warmLoginEditor).
  await page
    .getByRole("button", { name: new RegExp(text) })
    .first()
    .click();
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(page.getByLabel("Entry", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await page.getByRole("dialog").getByRole("button", { name: "Close" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("button", { name: "Add Entry" }).click();
  await expect(page.getByLabel("Date & Time")).toBeVisible();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
}

async function signInFromLogger(page: Page, usernameValue: string, passwordValue: string) {
  const settingsLink = page
    .getByRole("navigation", { name: "Primary" })
    .getByRole("link", { name: "Settings", exact: true });
  await page.goto(loggerOrigin);
  await page.waitForLoadState("networkidle");
  await settingsLink.click();
  await page.getByRole("button", { name: "Sign in to sync" }).click();
  await page.waitForURL((url) => url.origin !== new URL(loggerOrigin).origin, { timeout: 60_000 });

  for (let step = 0; step < 5 && new URL(page.url()).origin !== loggerOrigin; step++) {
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
        .waitForURL((url) => url.origin === loggerOrigin, { timeout: 60_000 })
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

  await expect(page).toHaveURL(loggerOrigin, { timeout: 60_000 });
  await settingsLink.click();
  await expect(page.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
}

function changedEntryValues(before: RemoteSnapshot, after: RemoteSnapshot): boolean {
  const previous = new Map(
    before.entries.map((row) => [text(row, "id", "uuid"), text(row, "values")])
  );
  return after.entries.some((row) => {
    const prior = previous.get(text(row, "id", "uuid"));
    return prior !== undefined && prior !== text(row, "values");
  });
}

function snapshotFingerprint(snapshot: RemoteSnapshot): string {
  const rows = [
    snapshot.logs,
    snapshot.fields,
    snapshot.entries,
    snapshot.summaries,
    snapshot.attachments,
  ].map((table) => table.map((row) => JSON.stringify(row)).sort());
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
              lastState = "The Logger Resource is not visible";
              return false;
            }
            lastState = `Resource ${latest.resourceId} has ${latest.entries.length} entry rows`;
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
  contexts: BrowserContext[],
  prepare?: (page: Page) => Promise<void>
) {
  const context = await browser.newContext({ ignoreHTTPSErrors: true });
  contexts.push(context);
  const page = await context.newPage();
  const identity = captureStorageIdentity(page, selectionRequests);
  await prepare?.(page);
  await page.goto(loggerOrigin);
  await signInFromLogger(page, username, password);
  await expect.poll(() => identity.subjectToken, { timeout: 30_000 }).toBeTruthy();
  return { context, page, client: storageClient(context, identity), identity };
}

const adminName = "logger-boundary-admin";
const adminPassword = `node-admin-${randomUUID()}`;

test.describe.configure({ mode: "serial" });
test.beforeAll(async ({ browser }) => {
  const setup = await browser.newPage({ ignoreHTTPSErrors: true });
  try {
    await setUpInstallation(setup, adminName, adminPassword);
  } finally {
    await setup.close();
  }
});

test("Logger synchronizes, restores, and merges log history with a real Node", async ({
  browser,
  page,
}) => {
  const markers = [
    `entry-marker-${randomUUID()}`,
    `online-edit-${randomUUID()}`,
    `signed-out-edit-${randomUUID()}`,
    `offline-branch-a-${randomUUID()}`,
    `offline-branch-b-${randomUUID()}`,
  ] as const;
  const selectionRequests: string[] = [];
  const storageIdentity = captureStorageIdentity(page, selectionRequests);
  const contexts: BrowserContext[] = [];
  const consoleErrors: string[] = [];
  const consoleLog: string[] = [];
  page.on("console", (msg) => {
    const text = msg.text();
    if (msg.type() === "error" || text.startsWith("Logger record sync failed")) {
      consoleErrors.push(text);
    }
    if (text.includes("[sql-sync]")) consoleLog.push(text);
  });
  page.on("pageerror", (error) => consoleErrors.push(String(error)));
  page.on("response", (response) => {
    const path = new URL(response.url()).pathname;
    if (response.status() >= 400) consoleErrors.push(`${response.status()} ${path}`);
    if (response.status() >= 500 && path.endsWith("/idp/oauth2/token")) {
      void response
        .json()
        .then((body) => {
          if (typeof body.error_description === "string")
            consoleErrors.push(body.error_description);
        })
        .catch(() => {});
    }
    if (path.startsWith("/storage/") || path.startsWith("/idp/")) {
      consoleLog.push(`${response.status()} ${response.request().method()} ${path}`);
    }
  });

  async function syncStatusText(): Promise<string> {
    await page.goto(loggerOrigin).catch(() => {});
    await page.waitForLoadState("networkidle").catch(() => {});
    return (
      (await page
        .getByRole("link", { name: /Sync status:/ })
        .textContent()
        .catch(() => "unavailable")) ?? "unavailable"
    );
  }

  try {
    await createDiaryLogAndEntry(page, markers[0]);
    const persistenceBeforeSync = persistenceFingerprint(await persistenceFiles(dataRoot));
    await signInFromLogger(page, adminName, adminPassword);

    await expect.poll(() => storageIdentity.subjectToken, { timeout: 30_000 }).toBeTruthy();
    const client = storageClient(page.context(), storageIdentity);
    // Earlier tests in this serial suite also write to the shared Storage
    // Resource, so this wait is marker-based rather than an exact row count.
    const firstUpload = await waitForRemote(
      client,
      (snapshot) =>
        snapshot.logs.length >= 1 &&
        entryTexts(snapshot).some((values) => values.includes(markers[0])),
      "Storage did not expose the uploaded Logger database"
    );
    await expect(page.getByRole("link", { name: "Sync status: Synced", exact: true })).toBeVisible({
      timeout: 30_000,
    });
    const uploadedLog = firstUpload.logs.find((log) => text(log, "name") === "Diary");
    expect(uploadedLog, "Storage did not expose the uploaded Log").toBeDefined();

    const firstPersistence = await persistenceFiles(dataRoot);
    expect(firstPersistence.length).toBeGreaterThan(0);
    expect(persistenceFingerprint(firstPersistence)).not.toBe(persistenceBeforeSync);
    // Logger content is plaintext through the Storage API by design; the
    // firstUpload read above already asserted the marker in remote rows.

    await openDiaryLog(page);
    await editEntryText(page, markers[1], markers[0]);
    let onlineEdit: RemoteSnapshot;
    try {
      onlineEdit = await waitForRemote(
        client,
        (snapshot) =>
          changedEntryValues(firstUpload, snapshot) &&
          entryTexts(snapshot).some((values) => values.includes(markers[1])),
        "The later Logger edit did not reach Storage"
      );
    } catch (cause) {
      const status = await syncStatusText();
      throw new Error(
        `The later Logger edit did not reach Storage. Page sync status: ${status}. Console errors: ${consoleErrors.join(" | ") || "none"}. Sync log: ${consoleLog.join(" ; ") || "none"}`,
        { cause }
      );
    }
    expect(onlineEdit.resourceId).toBe(firstUpload.resourceId);

    await page.goto(`${loggerOrigin}/settings`);
    await page.waitForLoadState("networkidle");
    try {
      await expect(
        page.getByRole("link", { name: "Sync status: Synced", exact: true })
      ).toBeVisible({
        timeout: 60_000,
      });
    } catch (cause) {
      const status = await page
        .getByRole("link", { name: /Sync status:/ })
        .textContent()
        .catch(() => "unavailable");
      throw new Error(
        `Status after reload: ${status}. Console errors: ${consoleErrors.join(" | ") || "none"}. Sync log: ${consoleLog.slice(-8).join(" ; ") || "none"}`,
        { cause }
      );
    }
    await expect(page.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(page.getByRole("button", { name: "Sign in to sync" })).toBeVisible();
    await expect(page.getByRole("link", { name: /Diary/ }).first()).toBeVisible();
    const exchangesAfterSignOut = storageIdentity.exchangeCount;
    await page.waitForTimeout(1500);
    expect(storageIdentity.exchangeCount).toBe(exchangesAfterSignOut);

    const beforeSignedOutEdit = await readRemote(client);
    if (!beforeSignedOutEdit) throw new Error("The signed-out Resource disappeared");
    await openDiaryLog(page);
    await editEntryText(page, markers[2], markers[1]);
    await page.waitForTimeout(1500);
    const afterSignedOutEdit = await readRemote(client);
    if (!afterSignedOutEdit) throw new Error("The signed-out Resource disappeared");
    expect(snapshotFingerprint(afterSignedOutEdit)).toBe(snapshotFingerprint(beforeSignedOutEdit));
    expect(storageIdentity.exchangeCount).toBe(exchangesAfterSignOut);

    await signInFromLogger(page, adminName, adminPassword);
    await expect
      .poll(() => storageIdentity.exchangeCount, { timeout: 30_000 })
      .toBeGreaterThan(exchangesAfterSignOut);
    const signedInAgain = await waitForRemote(
      client,
      (snapshot) =>
        changedEntryValues(afterSignedOutEdit, snapshot) &&
        entryTexts(snapshot).some((values) => values.includes(markers[2])),
      "The signed-out local edit did not synchronize after sign-in"
    );
    expect(signedInAgain.resourceId).toBe(firstUpload.resourceId);

    const resources = await client.listDatabases();
    expect(
      resources
        .filter((resource) => resource.name === "logger.records")
        .map((resource) => resource.id)
    ).toEqual([firstUpload.resourceId]);

    const profileA = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    await openDiaryLog(profileA.page);
    await expect(profileA.page.getByText(markers[2], { exact: true })).toBeVisible();
    await warmEntryRoutes(profileA.page, markers[2]);

    const profileB = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    await openDiaryLog(profileB.page);
    await expect(profileB.page.getByText(markers[2], { exact: true })).toBeVisible();
    await warmEntryRoutes(profileB.page, markers[2]);

    const branchBase = await readRemote(client);
    if (!branchBase) throw new Error("The synchronized Resource disappeared before offline edits");
    await profileA.context.setOffline(true);
    await editEntryText(profileA.page, markers[3], markers[2]);
    await profileB.context.setOffline(true);
    await addEntry(profileB.page, "2026-06-16T08:00", markers[4]);

    await profileA.context.setOffline(false);
    await profileA.page.reload();
    const afterBranchA = await waitForRemote(
      client,
      (snapshot) =>
        changedEntryValues(branchBase, snapshot) &&
        entryTexts(snapshot).some((values) => values.includes(markers[3])),
      "The first independent offline edit did not reach Storage"
    );
    expect(afterBranchA.resourceId).toBe(firstUpload.resourceId);

    await profileB.context.setOffline(false);
    await profileB.page.reload();
    const afterBranchB = await waitForRemote(
      client,
      (snapshot) =>
        snapshot.entries.length === 2 &&
        entryTexts(snapshot).some((values) => values.includes(markers[3])) &&
        entryTexts(snapshot).some((values) => values.includes(markers[4])),
      "The independent offline entry did not merge into Storage"
    );
    expect(afterBranchB.resourceId).toBe(firstUpload.resourceId);

    const restored = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    const restoredSnapshot = await waitForRemote(
      restored.client,
      (snapshot) =>
        snapshot.resourceId === firstUpload.resourceId &&
        snapshot.entries.length === 2 &&
        entryTexts(snapshot).some((values) => values.includes(markers[4])),
      "A clean browser profile did not read the merged Resource"
    );
    expect(restoredSnapshot.resourceId).toBe(firstUpload.resourceId);
    await openDiaryLog(restored.page);
    await expect(restored.page.getByText(markers[3], { exact: true })).toBeVisible();
    await expect(restored.page.getByText(markers[4], { exact: true })).toBeVisible();

    expect(selectionRequests).toEqual([]);
    const finalPersistence = await persistenceFiles(dataRoot);
    expect(finalPersistence.length).toBeGreaterThan(0);
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});

async function addSyncSummary(page: Page, value: string, time: string) {
  // Every group carries its own Add Summary button; the newest group is the first one.
  await page.getByRole("button", { name: "Add Summary", exact: true }).first().click();
  await page.getByLabel("Summary Time", { exact: true }).fill(time);
  await page.getByLabel("Summary", { exact: true }).fill(value);
  await page.getByRole("button", { name: "Save Summary", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "Add Summary", exact: true }).first()
  ).toBeEnabled();
  await expandNotes(page);
  await expect(page.getByText(value, { exact: true })).toBeVisible();
}

async function addOfflineMealPhoto(page: Page, color: string, caption: string) {
  await page.getByRole("button", { name: "Add Entry" }).click();
  const pixels = await page.evaluate(async (color) => {
    const canvas = new OffscreenCanvas(32, 32);
    const context = canvas.getContext("2d");
    if (!context) throw new Error("Could not create a fixture image");
    context.fillStyle = color;
    context.fillRect(0, 0, canvas.width, canvas.height);
    const png = await canvas.convertToBlob({ type: "image/png" });
    return Array.from(new Uint8Array(await png.arrayBuffer()));
  }, color);
  await page.getByTestId("image-file-input").setInputFiles({
    name: "meal.png",
    mimeType: "image/png",
    buffer: Buffer.from(pixels),
  });
  await page.getByRole("textbox", { name: "Image caption" }).fill(caption);
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const image = page.getByRole("img", { name: caption, exact: true });
  await expect(image).toBeVisible();
  return image;
}

async function expectStoredPhotos(
  page: Page,
  identity: CapturedStorageIdentity,
  snapshot: RemoteSnapshot
) {
  const paths = snapshot.attachments.map((row) => text(row, "path"));
  await expect
    .poll(
      () =>
        page.evaluate(
          async ({ url, nodeOrigin, identity, paths }) => {
            const { StorageClient } = (await import(url)) as typeof import("@ofsdk/storage-client");
            const client = new StorageClient({
              idpBaseUrl: `${nodeOrigin}/idp`,
              storageBaseUrl: `${nodeOrigin}/storage`,
              clientId: identity.clientId as string,
              bearerToken: () => identity.subjectToken as string,
            });
            const files = (await client.listFileSystems()).find(
              ({ name }) => name === "logger.images"
            );
            if (!files) return false;
            const socket = await client.openSocket(files.id, AbortSignal.timeout(5_000));
            try {
              for (const path of paths) {
                if ((await socket.request({ type: "read", path })).type !== "read") return false;
              }
              return true;
            } finally {
              socket.close();
            }
          },
          {
            url: `/@fs${repositoryRoot}/packages/storage-client/esm/index.js`,
            nodeOrigin,
            identity,
            paths,
          }
        ),
      { timeout: 60_000 }
    )
    .toBe(true);
}

test("Logger restores a photo after the source browser closes and merges offline additions", async ({
  browser,
  page,
}) => {
  const syncErrors: string[] = [];
  page.on("console", (message) => {
    if (message.text().startsWith("Logger record sync failed")) syncErrors.push(message.text());
  });
  const selectionRequests: string[] = [];
  const identity = captureStorageIdentity(page, selectionRequests);
  const contexts: BrowserContext[] = [];
  try {
    await page.goto(loggerOrigin);
    await page.getByRole("button", { name: "New Log" }).click();
    await page.getByRole("button", { name: /^Meals/ }).click();
    await page.getByRole("button", { name: "Add Entry" }).click();
    await page.getByTestId("image-file-input").setInputFiles({
      name: "meal.png",
      mimeType: "image/png",
      buffer: Buffer.from(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
        "base64"
      ),
    });
    await expect(page.getByRole("img", { name: "New attachment preview" })).toBeVisible();
    await page.getByRole("button", { name: "Save Entry" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    const sourceImage = page.getByRole("img", { name: "Attachment", exact: true });
    await expect(sourceImage).toBeVisible();
    // Re-rendering an Attachment replaces its object URL, so a read that lands
    // between the revoke and the replacement fails once. Retry on a fresh node.
    const digest = async (image: typeof sourceImage) => {
      for (let attempt = 0; attempt < 3; attempt += 1) {
        try {
          return await image.evaluate(async (img: HTMLImageElement) => {
            const bytes = await (await fetch(img.src)).arrayBuffer();
            return Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)));
          });
        } catch (cause) {
          if (attempt === 2) throw cause;
        }
      }
      throw new Error("Could not read the rendered image bytes.");
    };
    const sourceDigest = await digest(sourceImage);
    const summary = "Meal history before sign-in";
    await addSyncSummary(page, summary, "2026-06-15T12:30");
    await signInFromLogger(page, adminName, adminPassword);
    await expect.poll(() => identity.subjectToken).toBeTruthy();
    const client = storageClient(page.context(), identity);
    const uploaded = await waitForRemote(
      client,
      (snapshot) =>
        snapshot.attachments.length === 1 &&
        snapshot.summaries.some((row) => text(row, "text") === summary),
      "Photo reference or Summary not uploaded"
    ).catch((cause) => {
      throw new Error(syncErrors.join("; ") || "No Logger sync errors reported", { cause });
    });
    await expectStoredPhotos(page, identity, uploaded);
    await page.close();

    const download = Promise.withResolvers<void>();
    let downloadBlocked = false;
    let sqlInterrupted = false;
    const photoProfile = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts,
      async (page) => {
        await page.clock.install();
        await page.routeWebSocket(/\/storage\/sync\/ws/, (route) => {
          const server = route.connectToServer();
          if (sqlInterrupted) return;
          server.onMessage(async () => {
            if (sqlInterrupted) return;
            sqlInterrupted = true;
            await route.close({ code: 1011 });
            await server.close({ code: 1011 });
          });
        });
        await page.routeWebSocket(
          (url) => url.searchParams.get("mode") === "download",
          (route) => {
            const server = route.connectToServer();
            if (downloadBlocked) return;
            server.onMessage(async () => {
              if (downloadBlocked) return;
              downloadBlocked = true;
              await download.promise;
              await route.close({ code: 1011 });
              await server.close({ code: 1011 });
            });
          }
        );
      }
    );
    await photoProfile.page.getByRole("link", { name: /^Meals/ }).click();
    const restoredImage = photoProfile.page.getByRole("img", { name: "Attachment", exact: true });
    try {
      await expect(photoProfile.page.getByText("Waiting for image sync")).toBeVisible();
      await expect.poll(() => downloadBlocked).toBe(true);
      await photoProfile.page.getByRole("link", { name: "Settings", exact: true }).click();
      await expect(photoProfile.page.getByText("Images: Syncing…")).toBeVisible();
      await expect(photoProfile.page.getByText("Server sync: Synced")).toHaveCount(0);
      await photoProfile.page.getByRole("link", { name: /^Meals/ }).click();
      await expect(
        photoProfile.page.getByRole("link", { name: "Sync status: Syncing", exact: true })
      ).toBeVisible();
    } finally {
      download.resolve();
    }
    expect(sqlInterrupted).toBe(true);
    await expect(restoredImage).toBeVisible({ timeout: 60_000 });
    await restoredImage.click();
    const details = photoProfile.page.getByRole("dialog");
    const openedImage = details.getByRole("img", { name: "Attachment", exact: true });
    await expect(openedImage).toBeVisible();
    expect(await digest(openedImage)).toEqual(sourceDigest);
    await details.getByRole("button", { name: "Close" }).click();
    await expect(
      photoProfile.page.getByRole("link", { name: "Sync status: Synced", exact: true })
    ).toBeVisible();
    const summaryGroup = photoProfile.page.locator("section").filter({
      has: photoProfile.page.getByRole("heading", { name: /Jun 15, 2026/ }),
    });
    await expandNotes(summaryGroup);
    await expect(summaryGroup.getByText(summary, { exact: true })).toBeVisible();
    const other = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    await other.page.getByRole("link", { name: /^Meals/ }).click();
    await expect(other.page.getByRole("img", { name: "Attachment", exact: true })).toBeVisible();
    const receiver = photoProfile.page;
    await receiver.bringToFront();
    expect(await receiver.evaluate(() => document.visibilityState)).toBe("visible");
    const fileCheck = () =>
      receiver.waitForResponse((response) =>
        /\/storage\/filesystems\/[^/]+\/changes$/.test(new URL(response.url()).pathname)
      );
    // The sign-in of the other profile changed both stores. A check skips a store that still syncs.
    const caughtUp = Promise.all([
      fileCheck(),
      receiver.waitForResponse((response) => response.url().endsWith("/storage/databases/changes")),
    ]);
    await receiver.clock.fastForward(60_000);
    await caughtUp;
    await expect(
      receiver.getByRole("link", { name: "Sync status: Synced", exact: true })
    ).toBeVisible({ timeout: 30_000 });
    let fileExchanges = 0;
    receiver.on("websocket", (socket) => {
      if (/\/storage\/filesystems\/[^/]+\/sync$/.test(new URL(socket.url()).pathname)) {
        fileExchanges++;
      }
    });
    const unchanged = fileCheck();
    await receiver.clock.fastForward(60_000);
    const unchangedResponse = await unchanged;
    expect(unchangedResponse.ok()).toBe(true);
    const unchangedWatermark = await unchangedResponse.text();
    expect((await receiver.context().request.get(unchangedResponse.url())).status()).toBe(401);
    expect(fileExchanges).toBe(0);

    const caption = "Foreground meal";
    const foregroundDigest = await digest(await addOfflineMealPhoto(other.page, "green", caption));
    const published = await waitForRemote(
      other.client,
      (snapshot) => snapshot.attachments.length === 2,
      "Foreground photo reference did not upload"
    );
    await expectStoredPhotos(other.page, other.identity, published);
    expect(await receiver.evaluate(() => document.visibilityState)).toBe("visible");
    await expect(receiver.getByRole("img", { name: caption, exact: true })).toHaveCount(0);
    const changed = fileCheck();
    await receiver.clock.fastForward(60_000);
    const changedResponse = await changed;
    expect(changedResponse.ok()).toBe(true);
    expect(await changedResponse.text()).not.toEqual(unchangedWatermark);
    const foregroundImage = receiver.getByRole("img", { name: caption, exact: true });
    await expect(foregroundImage).toBeVisible();
    expect(fileExchanges).toBeGreaterThan(0);
    expect(await digest(foregroundImage)).toEqual(foregroundDigest);
    await expect(
      receiver.getByRole("link", { name: "Sync status: Synced", exact: true })
    ).toBeVisible();

    await foregroundImage.click();
    const foregroundDialog = receiver.getByRole("dialog");
    expect(await digest(foregroundDialog.getByRole("img", { name: caption }))).toEqual(
      foregroundDigest
    );
    await foregroundDialog.getByRole("button", { name: "Close" }).click();

    for (const profile of [photoProfile, other]) {
      // Warm the lazy route before disconnecting the development browser.
      await profile.page.getByRole("button", { name: "Add Entry" }).click();
      await profile.page.getByRole("button", { name: "Cancel", exact: true }).click();
      await profile.context.setOffline(true);
    }
    const additions = [];
    for (const [profile, color, caption] of [
      [photoProfile, "red", "Offline meal A"],
      [other, "blue", "Offline meal B"],
    ] as const) {
      additions.push({
        caption,
        digest: await digest(await addOfflineMealPhoto(profile.page, color, caption)),
      });
      await addSyncSummary(profile.page, `${caption} summary`, "2026-06-15T15:00");
    }
    expect(additions[0]?.digest).not.toEqual(additions[1]?.digest);
    for (const [index, profile] of [photoProfile, other].entries()) {
      await profile.context.setOffline(false);
      await profile.page.goto(`${loggerOrigin}/settings`);
      const uploaded = await waitForRemote(
        profile.client,
        (snapshot) =>
          snapshot.attachments.length === index + 3 && snapshot.summaries.length === index + 2,
        "Offline photo reference or Summary did not merge"
      );
      await expectStoredPhotos(profile.page, profile.identity, uploaded);
      await profile.context.close();
    }

    const merged = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    await merged.page.getByRole("link", { name: /^Meals/ }).click();
    for (const photo of additions) {
      const image = merged.page.getByRole("img", { name: photo.caption, exact: true });
      await expect(image).toBeVisible();
      expect(await digest(image)).toEqual(photo.digest);
      await expect(
        merged.page.getByText(`${photo.caption} summary`, { exact: true })
      ).toBeVisible();
    }
    await merged.page.getByRole("link", { name: "All Logs" }).click();
    await merged.page.getByRole("link", { name: "Settings", exact: true }).click();
    await merged.page.getByRole("button", { name: "Sign out", exact: true }).click();
    await merged.context.setOffline(true);
    await merged.page.getByRole("link", { name: /^Meals/ }).click();
    const localImage = merged.page.getByRole("img", { name: "Attachment", exact: true });
    await expect(localImage).toBeVisible();
    expect(await digest(localImage)).toEqual(sourceDigest);

    expect(selectionRequests).toEqual([]);
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});

async function openScaleGate(page: Page, name = "logger-attachment-gate") {
  // Keep the signed-in origin and keep Vite page reloads out of the corpus fixture.
  await page.goto(new URL("/icon192x192.png", loggerOrigin).href);
  await page.evaluate(
    async ({ fileSystemUrl, sdkUrl, nodeOrigin, name }) => {
      const { FileSystem } = (await import(fileSystemUrl)) as typeof import("@ofsdk/file-system");
      const { createBrowserApplicationSdk, hex } = (await import(
        sdkUrl
      )) as typeof import("@ofsdk/sdk");
      let peerId = localStorage.getItem("photo-gate-peer");
      if (!peerId) {
        const keys = await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
        peerId = hex(new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey)));
        localStorage.setItem("photo-gate-peer", peerId);
      }
      window.fs = await FileSystem.open(name, { peerId });
      window.fingerprint = async (path, bytes) => ({
        path,
        size: bytes.byteLength,
        sha256: hex(new Uint8Array(await crypto.subtle.digest("SHA-256", new Uint8Array(bytes)))),
      });
      window.gateSdk = await createBrowserApplicationSdk({
        nodeOrigin,
        idpBaseUrl: `${nodeOrigin}/idp`,
        storageBaseUrl: `${nodeOrigin}/storage`,
        redirectUri: new URL("/callback", location.origin).href,
        name: "Logger",
      });
      try {
        await window.gateSdk.restore();
      } catch (error) {
        const messages = [];
        for (let cause = error; cause instanceof Error; cause = cause.cause) {
          messages.push(cause.message);
        }
        throw new Error(messages.join(" / "));
      }
      if (window.gateSdk.session.status !== "authenticated")
        throw new Error("Fixture login was not restored");
    },
    {
      fileSystemUrl: `/@fs${repositoryRoot}/packages/file-system/esm/index.js`,
      sdkUrl: `/@fs${repositoryRoot}/packages/sdk/esm/index.js`,
      nodeOrigin,
      name,
    }
  );
}

async function syncScaleGate(page: Page, writeAfterAttach = false) {
  const result = await page.evaluate(async (writeAfterAttach) => {
    let needsWrite = writeAfterAttach;
    const outcome = Promise.withResolvers<{ status: string; message?: string }>();
    const attachment = window.gateSdk.attachFileSystem({
      fileSystem: window.fs,
      onStatus(status) {
        if (status.status === "synced" && needsWrite) {
          needsWrite = false;
          void window.fs
            .client()
            .write("browser.bin", Uint8Array.of(0, 1, 255))
            .catch(outcome.reject);
        } else if (status.status === "synced") outcome.resolve(status);
        else if (status.status === "error")
          outcome.resolve({ status: "error", message: status.error.message });
      },
    });
    try {
      return await outcome.promise;
    } finally {
      await attachment.detach();
    }
  }, writeAfterAttach);
  expect(result).toEqual({ status: "synced" });
}

test("Storage verifies browser-authored and native-authored File System revisions", async ({
  page,
}) => {
  const identity = captureStorageIdentity(page, []);
  await signInFromLogger(page, adminName, adminPassword);
  await expect.poll(() => identity.subjectToken).toBeTruthy();
  await openScaleGate(page, "logger-content-integrity");
  await syncScaleGate(page, true);

  const native = await page.evaluate(
    async ({ url, nodeOrigin, clientId, subjectToken }) => {
      const { StorageClient } = (await import(url)) as typeof import("@ofsdk/storage-client");
      const client = new StorageClient({
        idpBaseUrl: `${nodeOrigin}/idp`,
        storageBaseUrl: `${nodeOrigin}/storage`,
        clientId: clientId as string,
        bearerToken: () => subjectToken as string,
      });
      const resource = await client.ensureFileSystem(
        window.fs.storageName ?? "",
        AbortSignal.timeout(30_000)
      );
      const socket = await client.openSocket(resource.id);
      try {
        return {
          read: await socket.request({ type: "read", path: "browser.bin" }),
          write: await socket.request({ type: "write", path: "native.bin", content: [255, 2, 0] }),
        };
      } finally {
        socket.close();
      }
    },
    {
      url: `/@fs${repositoryRoot}/packages/storage-client/esm/index.js`,
      nodeOrigin,
      clientId: identity.clientId,
      subjectToken: identity.subjectToken,
    }
  );
  expect(native.read).toEqual({ type: "read", content: [0, 1, 255] });
  expect(native.write.type).toBe("written");
  await syncScaleGate(page);
  expect(
    await page.evaluate(async () => Array.from(await window.fs.client().read("native.bin")))
  ).toEqual([255, 2, 0]);
});

async function observeContentSockets(source: Page) {
  const resource = await source.evaluate(
    async () => (await window.gateSdk.storage().ensureFileSystem(window.fs.storageName ?? "")).id
  );
  const sessions: { mode: string; path: string | null; bytes: number; setupMs?: number }[] = [];
  const observe = (socket: BrowserSocket) => {
    const url = new URL(socket.url());
    const mode = url.searchParams.get("mode");
    if (!url.pathname.endsWith(`/filesystems/${resource}/sync`) || !mode || mode === "metadata")
      return;
    const start = performance.now();
    const session: (typeof sessions)[number] = {
      mode,
      path: url.searchParams.get("path"),
      bytes: 0,
    };
    sessions.push(session);
    socket.on("framereceived", ({ payload }) => {
      session.setupMs ??= performance.now() - start;
      session.bytes += Buffer.byteLength(payload);
    });
    socket.on("framesent", ({ payload }) => {
      session.bytes += Buffer.byteLength(payload);
    });
  };
  source.on("websocket", observe);
  return { sessions, stop: () => source.off("websocket", observe) };
}

async function measureScaleGate(page: Page, mode: "initial" | "verify" | "interrupt" = "initial") {
  const { sessions, stop } = await observeContentSockets(page);
  try {
    const rounds = await page.evaluate(
      async ({ mode, wasmUrl }) => {
        const wasm = await import(wasmUrl);
        const { memory } = await wasm.default();
        const attach = window.fs.attach.bind(window.fs);
        const NativeWebSocket = window.WebSocket;
        const setup: { start: number; end: number }[] = [];
        window.WebSocket = new Proxy(NativeWebSocket, {
          construct(target, args: ConstructorParameters<typeof WebSocket>) {
            const socket = new target(...args);
            const mode = new URL(socket.url).searchParams.get("mode");
            if (mode === "download" || mode === "upload") {
              const start = performance.now();
              socket.addEventListener("open", () => setup.push({ start, end: performance.now() }), {
                once: true,
              });
            }
            return socket;
          },
        });
        performance.setResourceTimingBufferSize(16_384);
        let visited = 0;
        window.fs.attach = async (peer) => {
          const sync = await attach(peer);
          const select = sync.selectContent.bind(sync);
          sync.selectContent = async (verify) => {
            const work = await select(verify);
            visited += work.visited;
            return work;
          };
          return sync;
        };
        const result =
          Promise.withResolvers<
            {
              status: "synced" | "error";
              visited: number;
              ms: number;
              wasmBytes: number;
              setupActiveMs: number;
              tokenRequests: number;
              error?: string;
            }[]
          >();
        const rounds: Awaited<typeof result.promise> = [];
        let start = performance.now();
        const attachment = window.gateSdk.attachFileSystem({
          fileSystem: window.fs,
          onStatus(outcome) {
            const { status } = outcome;
            if (status !== "synced" && status !== "error") return;
            const end = performance.now();
            const tokens = performance
              .getEntriesByType("resource")
              .filter(
                (entry) => entry.startTime >= start && entry.name.endsWith("/idp/oauth2/token")
              );
            const intervals = [
              ...setup.splice(0),
              ...tokens.map((entry) => ({
                start: entry.startTime,
                end: entry.startTime + entry.duration,
              })),
            ].sort((a, b) => a.start - b.start);
            let setupActiveMs = 0;
            let coveredUntil = start;
            for (const interval of intervals) {
              setupActiveMs += Math.max(0, interval.end - Math.max(coveredUntil, interval.start));
              coveredUntil = Math.max(coveredUntil, interval.end);
            }
            rounds.push({
              status,
              visited,
              ms: end - start,
              wasmBytes: memory.buffer.byteLength,
              setupActiveMs,
              tokenRequests: tokens.length,
              ...(status === "error" ? { error: outcome.error.message } : {}),
            });
            if (status === "synced" && mode === "verify" && rounds.length === 1) {
              visited = 0;
              start = performance.now();
              attachment.verify();
            } else {
              result.resolve(rounds);
            }
          },
        });
        try {
          return await result.promise;
        } finally {
          await attachment.detach();
          window.fs.attach = attach;
          window.WebSocket = NativeWebSocket;
        }
      },
      { mode, wasmUrl: `/@fs${repositoryRoot}/packages/file-system/pkg/file_system_wasm.js` }
    );
    expect(
      rounds.map(({ status }) => status),
      JSON.stringify(rounds)
    ).toEqual(
      mode === "verify" ? ["synced", "synced"] : [mode === "interrupt" ? "error" : "synced"]
    );
    return { rounds, sessions };
  } finally {
    stop();
  }
}

test("signed-in Storage restores and verifies many small files after a disconnect", async ({
  browser,
  page,
}, testInfo) => {
  test.setTimeout(1_200_000);
  const contexts: BrowserContext[] = [];
  const name = "logger-small-file-restore";
  const count = 256;
  try {
    await signInFromLogger(page, adminName, adminPassword);
    await openScaleGate(page, name);
    await page.evaluate(async (count) => {
      for (let index = 0; index < count; index++) {
        await window.fs
          .client()
          .write(`images/${index}.bin`, Uint8Array.of(index >> 8, index & 255, 255));
      }
    }, count);
    const upload = await measureScaleGate(page);
    const clean = await createSignedInProfile(browser, adminName, adminPassword, [], contexts);
    await openScaleGate(clean.page, name);
    const restore = await measureScaleGate(clean.page, "verify");
    expect(restore.rounds.map(({ visited }) => visited)).toEqual([count + 1, count + 1]);
    // Each selection page has 64 paths, and the directory uses one of them. Its files need one
    // token per batch of 4. Each round also needs one for the Resource and one for metadata.
    // Only the first round reads a watermark.
    const batches = 16 * 4 + 1;
    expect(restore.rounds.map(({ tokenRequests }) => tokenRequests)).toEqual([
      batches + 3,
      batches + 2,
    ]);
    expect(restore.sessions.filter(({ mode }) => mode === "download")).toHaveLength(count);
    expect(restore.sessions.filter(({ mode }) => mode === "upload")).toHaveLength(count);

    const interrupted = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      [],
      contexts
    );
    await openScaleGate(interrupted.page, name);
    let downloads = 0;
    let disconnected = true;
    await interrupted.page.routeWebSocket(
      (url) => url.pathname.endsWith("/sync") && url.searchParams.get("mode") === "download",
      (route) => {
        if (++downloads >= 5 && disconnected) {
          route.close({ code: 1011, reason: "Restore disconnected" });
        } else {
          route.connectToServer();
        }
      }
    );
    const failure = await measureScaleGate(interrupted.page, "interrupt");

    const inspect = (target: Page) =>
      target.evaluate(async (count) => {
        const sync = await window.fs.attach("inspect");
        try {
          const present = new Set<string>();
          let more: boolean | undefined;
          do {
            const selection = await sync.selectContent(true);
            for (const { path, hasContent } of selection.files) if (hasContent) present.add(path);
            more = selection.more;
          } while (more);
          const restored = [];
          for (let index = 0; index < count; index++) {
            const path = `images/${index}.bin`;
            if (present.has(path))
              restored.push([index, Array.from(await window.fs.client().read(path))]);
          }
          return restored;
        } finally {
          sync.close();
        }
      }, count);

    const expected = Array.from({ length: count }, (_, index) => [
      index,
      [index >> 8, index & 255, 255],
    ]);
    expect(await inspect(clean.page)).toEqual(expected);
    const partial = await inspect(interrupted.page);
    expect(partial.length).toBeGreaterThanOrEqual(4);
    expect(partial.length).toBeLessThan(count);
    for (const record of partial) expect(record).toEqual(expected[Number(record[0])]);
    disconnected = false;
    const retry = await measureScaleGate(interrupted.page);
    expect(retry.sessions.filter(({ mode }) => mode === "download")).toHaveLength(
      count - partial.length
    );
    expect(await inspect(interrupted.page)).toEqual(expected);
    await testInfo.attach("small-file-restore-metrics", {
      contentType: "application/json",
      body: JSON.stringify({ upload, restore, failure, retry, partialFiles: partial.length }),
    });
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});

test("signed-in File System selects incremental revisions and recovers interrupted work", async ({
  browser,
  page,
}, testInfo) => {
  test.setTimeout(300_000);
  const contexts: BrowserContext[] = [];
  const name = "logger-incremental-images";
  const count = 64;
  const routeFailure = Promise.withResolvers<never>();
  void routeFailure.promise.catch(() => {});
  let interrupted = false;

  try {
    await signInFromLogger(page, adminName, adminPassword);
    await openScaleGate(page, name);
    const { sessions: sourceSessions, stop } = await observeContentSockets(page);
    await page.evaluate(async (count) => {
      for (let index = 0; index < count; index++) {
        await window.fs.client().write(`images/${index}.jpg`, Uint8Array.of(index, 0, 255));
      }
    }, count);
    await page.routeWebSocket(
      (url) => url.pathname.endsWith("/sync") && url.searchParams.get("path") === "in-flight.jpg",
      (route) => {
        const server = route.connectToServer();
        let held = false;
        route.onMessage(async (message) => {
          // Frames after the held one must not overtake it.
          if (held) return;
          if (interrupted || Buffer.byteLength(message) < 1024) {
            server.send(message);
            return;
          }
          interrupted = true;
          held = true;
          try {
            await page.evaluate(async () => {
              await window.fs.client().write("in-flight.jpg", Uint8Array.of(6, 7));
              await window.fs.client().rename("in-flight.jpg", "images/moved.jpg");
              await window.fs.client().delete("images/1.jpg");
            });
            route.close({ code: 1011, reason: "Interrupted content exchange" });
          } catch (error) {
            routeFailure.reject(error);
          }
        });
      }
    );

    const observations = await Promise.race([
      page.evaluate(
        async ({ count, wasmUrl }) => {
          const wasm = await import(wasmUrl);
          const { memory } = await wasm.default();
          const selections: { full: boolean; files: number; visited: number }[] = [];
          const rounds: { ms: number; heapBytes: number; selections: typeof selections }[] = [];
          const attach = window.fs.attach.bind(window.fs);
          window.fs.attach = async (peer) => {
            const sync = await attach(peer);
            const select = sync.selectContent.bind(sync);
            sync.selectContent = async (verify) => {
              const work = await select(verify);
              selections.push({ full: work.full, files: work.files.length, visited: work.visited });
              return work;
            };
            return sync;
          };

          let complete = Promise.withResolvers<void>();
          let start = performance.now();
          const attachment = window.gateSdk.attachFileSystem({
            fileSystem: window.fs,
            onStatus(status) {
              if (status.status === "synced") {
                rounds.push({
                  ms: performance.now() - start,
                  heapBytes: memory.buffer.byteLength,
                  selections: selections.splice(0),
                });
                complete.resolve();
              } else if (status.status === "error") complete.reject(status.error);
            },
          });
          async function round(wake: () => unknown) {
            complete = Promise.withResolvers<void>();
            start = performance.now();
            await wake();
            await complete.promise;
          }
          try {
            await complete.promise;
            await round(() => window.dispatchEvent(new Event("focus")));
            await round(() =>
              window.fs.client().write(`images/${count - 1}.jpg`, Uint8Array.of(9, 8, 7))
            );
            await round(() => window.fs.client().write("in-flight.jpg", new Uint8Array(96 * 1024)));
            return {
              rounds,
              latest: await window.fs.client().revision("images/moved.jpg"),
              edited: await window.fs.client().revision(`images/${count - 1}.jpg`),
            };
          } finally {
            await attachment.detach();
          }
        },
        {
          count,
          wasmUrl: `/@fs${repositoryRoot}/packages/file-system/pkg/file_system_wasm.js`,
        }
      ),
      routeFailure.promise,
    ]);

    expect(observations.rounds.slice(0, 3).map(({ selections }) => selections)).toEqual([
      // A page has 64 paths. The directory uses one of them.
      [
        { full: true, files: count - 1, visited: count },
        { full: true, files: 1, visited: 1 },
      ],
      [{ full: false, files: 0, visited: 0 }],
      [{ full: false, files: 1, visited: 1 }],
    ]);
    expect(sourceSessions.slice(0, count).every(({ mode }) => mode === "upload")).toBe(true);
    expect(sourceSessions.slice(count).map(({ path }) => path)).toEqual([
      `images/${count - 1}.jpg`,
      "in-flight.jpg",
      "images/moved.jpg",
    ]);
    expect(interrupted).toBe(true);
    const restored = await createSignedInProfile(browser, adminName, adminPassword, [], contexts);
    await openScaleGate(restored.page, name);
    const restore = await measureScaleGate(restored.page);
    expect(restore.sessions).toHaveLength(count);
    const verify = (profile: Page) =>
      profile.evaluate(async (count) => {
        const files = [];
        for (let index = 0; index < count; index++) {
          if (index !== 1)
            files.push(Array.from(await window.fs.client().read(`images/${index}.jpg`)));
        }
        const gone = await Promise.all(
          ["in-flight.jpg", "images/1.jpg"].map((path) =>
            window.fs
              .client()
              .entry(path)
              .then(
                () => false,
                () => true
              )
          )
        );
        return {
          files,
          gone,
          moved: Array.from(await window.fs.client().read("images/moved.jpg")),
          latest: await window.fs.client().revision("images/moved.jpg"),
          edited: await window.fs.client().revision(`images/${count - 1}.jpg`),
        };
      }, count);

    const expected = {
      files: Array.from({ length: count }, (_, index) =>
        index === count - 1 ? [9, 8, 7] : [index, 0, 255]
      ).filter((_, index) => index !== 1),
      gone: [true, true],
      moved: [6, 7],
      latest: observations.latest,
      edited: observations.edited,
    };
    const clean = await verify(restored.page);
    expect(clean).toMatchObject(expected);

    stop();
    await openScaleGate(page, name);
    await syncScaleGate(page);
    expect(await verify(page)).toMatchObject(expected);
    await testInfo.attach("content-sync-metrics", {
      contentType: "application/json",
      body: JSON.stringify({
        source: observations.rounds,
        sourceSessions,
        restore,
      }),
    });
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});

test("signed-in Storage restores and merges a 100 MiB JPEG corpus", async ({
  browser,
  page,
}, testInfo) => {
  test.setTimeout(600_000);
  const selectionRequests: string[] = [];
  const contexts: BrowserContext[] = [];
  try {
    const sourceContext = page.context();
    await signInFromLogger(page, adminName, adminPassword);
    await openScaleGate(page);
    const minimum = 100 * 1024 * 1024;
    const history = await writeImages(page, "history", 123, minimum);
    expect(history.reduce((size, photo) => size + photo.size, 0)).toBeGreaterThanOrEqual(minimum);
    const upload = await measureScaleGate(page);
    await page.close();

    const restored = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    await openScaleGate(restored.page);
    const restore = await measureScaleGate(restored.page, "verify");
    await expectFiles(restored.page, history);

    const incremental = await writeImages(restored.page, "incremental", 456);
    await syncScaleGate(restored.page);
    const source = await sourceContext.newPage();
    await openScaleGate(source);
    await syncScaleGate(source);
    await expectFiles(source, incremental);

    await sourceContext.setOffline(true);
    await restored.context.setOffline(true);
    const offlineA = await writeImages(source, "offline-a", 321);
    const offlineB = await writeImages(restored.page, "offline-b", 654);
    await sourceContext.setOffline(false);
    await syncScaleGate(source);
    await restored.context.setOffline(false);
    await syncScaleGate(restored.page);
    await syncScaleGate(source);
    const merged = [...history, ...incremental, ...offlineA, ...offlineB];
    await expectFiles(source, merged);
    await expectFiles(restored.page, merged);

    await openScaleGate(restored.page);
    await restored.context.setOffline(true);
    await expectFiles(restored.page, merged);
    expect(selectionRequests).toEqual([]);
    await testInfo.attach("large-content-sync-metrics", {
      contentType: "application/json",
      body: JSON.stringify({ upload, restore }),
    });
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});

test("Logger synchronizes number units and choice history with independent offline edits", async ({
  browser,
  page,
}) => {
  test.setTimeout(1_020_000);
  const markers = {
    first: `sync-field-first-${randomUUID()}`,
    second: `sync-field-second-${randomUUID()}`,
    firstEdited: `sync-field-first-edited-${randomUUID()}`,
    secondEdited: `sync-field-second-edited-${randomUUID()}`,
  };
  const selectionRequests: string[] = [];
  const storageIdentity = captureStorageIdentity(page, selectionRequests);
  const contexts: BrowserContext[] = [];
  const sourceContext = page.context();

  async function configureFields() {
    await page.goto(loggerOrigin);
    await page.waitForLoadState("networkidle");
    await page.getByRole("button", { name: "New Log" }).click();
    await page.getByRole("button", { name: /Start from blank/ }).click();
    await page.getByLabel("Log Name").fill("Sync fields");
    await page.getByRole("button", { name: "Create Blank Log" }).click();
    await expect(page.getByRole("heading", { name: "Sync fields", exact: true })).toBeVisible();
    await page.getByRole("link", { name: "Log Settings" }).click();

    const addConfiguredField = async (
      kind: string,
      label: string,
      configure?: (field: ReturnType<typeof page.locator>) => Promise<void>
    ) => {
      await page.getByRole("combobox", { name: "New field kind" }).selectOption({ label: kind });
      await page.getByRole("button", { name: "Add Field" }).click();
      const field = page.locator("fieldset").last();
      await field.getByLabel("Label", { exact: true }).fill(label);
      await configure?.(field);
    };

    await addConfiguredField("Short text", "Marker", async (field) => {
      await field.getByRole("checkbox", { name: "Required" }).click();
    });

    await addConfiguredField("Number", "Count", async (field) => {
      await field
        .getByRole("combobox", { name: "Unit kind" })
        .selectOption({ label: "One fixed unit" });
      await field.getByLabel("Fixed unit label").fill("kicks");
      await field.getByLabel("Fixed unit symbol").fill("kicks");
      await field.getByLabel("Default amount").fill("1");
    });

    await addConfiguredField("Number", "Distance", async (field) => {
      await field
        .getByRole("combobox", { name: "Unit kind" })
        .selectOption({ label: "Selectable units" });
      await field.getByLabel("Unit label").first().fill("Kilometers");
      await field.getByLabel("Unit symbol").first().fill("km");
      await field.getByRole("button", { name: "Add unit" }).click();
      await field.getByLabel("Unit label").nth(1).fill("Miles");
      await field.getByLabel("Unit symbol").nth(1).fill("mi");
      await field.getByLabel("Default amount").fill("1");
    });

    await addConfiguredField("Single choice", "Mood", async (field) => {
      await field.getByLabel("Option label").first().fill("Calm");
      await field.getByRole("button", { name: "Add option" }).click();
      await field.getByLabel("Option label").nth(1).fill("Tired");
    });

    await addConfiguredField("Multiple choice", "Activities", async (field) => {
      await field.getByLabel("Option label").first().fill("Walk");
      await field.getByRole("button", { name: "Add option" }).click();
      await field.getByLabel("Option label").nth(1).fill("Read");
    });

    await page.getByRole("button", { name: "Save Fields" }).click();
    await expect(page.getByText("Fields saved.")).toBeVisible();
    await page.getByRole("link", { name: "Back to History" }).click();
  }

  async function recordEntry(
    occurredAt: string,
    marker: string,
    count: string,
    distance: string,
    unit: string,
    mood: string,
    activities: string[]
  ) {
    await page.getByRole("button", { name: "Add Entry" }).click();
    await page.getByLabel("Date & Time").fill(occurredAt);
    await page.getByLabel("Marker", { exact: true }).fill(marker);
    await page.getByLabel("Count", { exact: true }).fill(count);
    await page.getByLabel("Distance", { exact: true }).fill(distance);
    await page.getByRole("combobox", { name: "Unit", exact: true }).selectOption({ label: unit });
    await page.getByRole("combobox", { name: "Mood" }).selectOption({ label: mood });
    for (const activity of activities) {
      await page.getByRole("checkbox", { name: activity, exact: true }).check();
    }
    await page.getByRole("button", { name: "Save Entry" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "Sync fields", exact: true })).toBeVisible();
    await expect(page.getByText(marker, { exact: true })).toBeVisible();
  }

  async function openSyncFieldsLog(target: Page) {
    await target.goto(loggerOrigin);
    await target.waitForLoadState("networkidle");
    await target
      .getByRole("main")
      .getByRole("link", { name: /Sync fields/ })
      .click();
    await expect(target.getByRole("heading", { name: "Sync fields", exact: true })).toBeVisible();
  }

  async function warmFieldsRoutes(target: Page, marker: string) {
    // A record opens its details dialog first; Edit lives inside it.
    await target
      .getByRole("button", { name: new RegExp(marker) })
      .first()
      .click();
    await target.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
    await expect(target.getByLabel("Marker", { exact: true }).first()).toBeVisible();
    await target.getByRole("button", { name: "Cancel", exact: true }).click();
    await target.getByRole("dialog").getByRole("button", { name: "Close" }).click();
    await expect(target.getByRole("dialog")).toHaveCount(0);
    await target.getByRole("button", { name: "Add Entry" }).click();
    await expect(target.getByLabel("Marker", { exact: true }).first()).toBeVisible();
    await target.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(target.getByRole("heading", { name: "Sync fields", exact: true })).toBeVisible();
  }

  function entryCard(target: Page, marker: string) {
    return target
      .locator("section")
      .filter({ has: target.getByText(marker, { exact: true }) })
      .getByRole("button", { name: new RegExp(marker) })
      .first();
  }

  try {
    await configureFields();
    await recordEntry("2026-06-15T09:00", markers.first, "1", "2.50", "Miles (mi)", "Calm", [
      "Walk",
      "Read",
    ]);
    await recordEntry("2026-06-15T10:00", markers.second, "2", "1", "Kilometers (km)", "Tired", [
      "Read",
    ]);

    await page.getByRole("link", { name: "Log Settings" }).click();
    await page
      .getByRole("group", { name: "Mood Single choice" })
      .getByRole("button", { name: "Archive (keeps history)" })
      .click();
    await page
      .getByRole("group", { name: "Activities Multiple choice" })
      .getByRole("checkbox", { name: "Archived" })
      .nth(1)
      .check();
    await page.getByRole("button", { name: "Save Fields" }).click();
    await expect(page.getByText("Fields saved.")).toBeVisible();
    await page.getByRole("link", { name: "Back to History" }).click();
    await expect(page.getByText("Mood (archived)", { exact: true }).first()).toBeVisible();
    await expect(page.getByText("2.50 mi", { exact: true })).toBeVisible();

    await signInFromLogger(page, adminName, adminPassword);
    await expect.poll(() => storageIdentity.subjectToken, { timeout: 60_000 }).toBeTruthy();
    const client = storageClient(page.context(), storageIdentity);
    const uploaded = await waitForRemote(
      client,
      (snapshot) =>
        entryTexts(snapshot).some((values) => values.includes(markers.first)) &&
        entryTexts(snapshot).some((values) => values.includes(markers.second)),
      "Storage did not expose the configured number and choice Entries"
    );
    expect(uploaded.fields.some((field) => text(field, "label") === "Mood")).toBe(true);
    await expect(page.getByRole("link", { name: "Sync status: Synced", exact: true })).toBeVisible({
      timeout: 120_000,
    });

    const restored = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    await openSyncFieldsLog(restored.page);
    await expect(restored.page.getByText(markers.first, { exact: true })).toBeVisible();
    await expect(restored.page.getByText("1 kicks", { exact: true })).toBeVisible();
    await expect(restored.page.getByText("2.50 mi", { exact: true })).toBeVisible();
    await expect(restored.page.getByText("Calm", { exact: true })).toBeVisible();
    await expect(restored.page.getByText("Walk, Read", { exact: true })).toBeVisible();
    await expect(restored.page.getByText("Mood (archived)", { exact: true }).first()).toBeVisible();

    await openSyncFieldsLog(page);
    await expect(page.getByText(markers.first, { exact: true })).toBeVisible();
    await expect(page.getByText(markers.second, { exact: true })).toBeVisible();
    await warmFieldsRoutes(page, markers.first);
    await warmFieldsRoutes(restored.page, markers.second);
    await sourceContext.setOffline(true);
    await restored.context.setOffline(true);

    const sourceCard = entryCard(page, markers.first);
    await sourceCard.click();
    await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
    await page.getByLabel("Marker", { exact: true }).fill(markers.firstEdited);
    await page.getByLabel("Count", { exact: true }).fill("3");
    await page
      .getByRole("combobox", { name: "Unit", exact: true })
      .selectOption({ label: "Kilometers (km)" });
    await page.getByRole("button", { name: "Save Changes" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByText(markers.firstEdited, { exact: true })).toBeVisible();
    await expect(page.getByText("2.50 km", { exact: true })).toBeVisible();

    const restoredCard = entryCard(restored.page, markers.second);
    await restoredCard.click();
    await restored.page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
    await restored.page.getByLabel("Marker", { exact: true }).fill(markers.secondEdited);
    await restored.page.getByLabel("Distance", { exact: true }).fill("1.25");
    await restored.page.getByRole("checkbox", { name: "Walk", exact: true }).check();
    await restored.page.getByRole("button", { name: "Save Changes" }).click();
    await expect(restored.page.getByRole("dialog")).toHaveCount(0);
    await expect(restored.page.getByText(markers.secondEdited, { exact: true })).toBeVisible();
    await expect(restored.page.getByText("1.25 km", { exact: true })).toBeVisible();

    await sourceContext.setOffline(false);
    await restored.context.setOffline(false);
    await page.reload();
    await restored.page.reload();
    await openSyncFieldsLog(page);
    await openSyncFieldsLog(restored.page);
    const merged = await waitForRemote(
      client,
      (snapshot) =>
        entryTexts(snapshot).some((values) => values.includes(markers.firstEdited)) &&
        entryTexts(snapshot).some((values) => values.includes(markers.secondEdited)),
      "Independent offline number and choice edits did not merge"
    );
    expect(merged.resourceId).toBe(uploaded.resourceId);

    const finalProfile = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    await openSyncFieldsLog(finalProfile.page);
    await expect(finalProfile.page.getByText(markers.firstEdited, { exact: true })).toBeVisible();
    await expect(finalProfile.page.getByText("2.50 km", { exact: true })).toBeVisible();
    await expect(finalProfile.page.getByText(markers.secondEdited, { exact: true })).toBeVisible();
    await expect(finalProfile.page.getByText("1.25 km", { exact: true })).toBeVisible();
    await expect(finalProfile.page.getByText("Walk, Read", { exact: true }).first()).toBeVisible();
    await expect(finalProfile.page.getByText("Calm", { exact: true }).first()).toBeVisible();
    await expect(
      finalProfile.page.getByText("Mood (archived)", { exact: true }).first()
    ).toBeVisible();
    expect(selectionRequests).toEqual([]);
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});

test("a Room claim and restart leave signed-in Storage exchange stopped", async ({ page }) => {
  await createDiaryLogAndEntry(page, `before-room-${randomUUID()}`);
  await signInFromLogger(page, adminName, adminPassword);
  await page.getByText("Use a sync code instead", { exact: true }).click();
  const create = page.getByRole("button", { name: "Create a new room" });
  await expect(create).toBeEnabled();

  const other = await page.context().newPage();
  try {
    const sessions: { received: boolean; closed: boolean }[] = [];
    const stallStorage = (target: Page) =>
      target.routeWebSocket(/\/storage\/sync\/ws/, (client) => {
        const exchange = { received: false, closed: false };
        sessions.push(exchange);
        const server = client.connectToServer();
        // Leave a real Storage response pending so the connection cannot finish by itself.
        server.onMessage(() => {
          exchange.received = true;
        });
        client.onClose(() => {
          exchange.closed = true;
          server.close();
        });
      });
    await stallStorage(other);
    await other.goto(new URL("/settings", loggerOrigin).href);
    await expect(other.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
    await expect
      .poll(() => sessions.some(({ received, closed }) => received && !closed), {
        timeout: 60_000,
      })
      .toBe(true);
    await create.click();
    await expect(page.getByText("Device sync is on.")).toBeVisible();
    await expect(other.getByText("Device sync is on.")).toBeVisible();
    await expect.poll(() => sessions.every(({ closed }) => closed)).toBe(true);
    const count = sessions.length;
    await other.bringToFront();
    await other.evaluate(() => window.dispatchEvent(new Event("online")));
    await expect(other.getByRole("status", { name: "Server sync: Off" }).first()).toBeVisible();
    expect(sessions).toHaveLength(count);

    await stallStorage(page);
    const oldCode = await page.getByLabel("Sync code").inputValue();
    await page.getByText("Sync code and reset options", { exact: true }).click();
    await page.getByRole("button", { name: "Start a new sync chain" }).click();
    await page.getByRole("button", { name: "Start the new sync chain" }).click();
    const code = page.getByLabel("Sync code");
    await expect(code).not.toHaveValue(oldCode);
    const newCode = await code.inputValue();
    expect(newCode.split(" ")).toHaveLength(12);
    await expect(other.getByLabel("Sync code")).toHaveValue(newCode);
    for (const current of [page, other]) {
      await expect(current.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
      await current.bringToFront();
      await current.evaluate(() => window.dispatchEvent(new Event("online")));
      await expect(current.getByRole("status", { name: "Server sync: Off" }).first()).toBeVisible();
    }
    await page.waitForTimeout(1500);
    expect(sessions).toHaveLength(count);
    expect(sessions.every(({ closed }) => closed)).toBe(true);
  } finally {
    await other.close();
  }
});

async function createManagementUser(page: Page, name: string, email: string, password: string) {
  await page.goto(`${managementOrigin}/users`);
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

async function signOutManagement(page: Page) {
  await page.goto(managementOrigin);
  await page
    .getByRole("button", { name: "Sign out", exact: true })
    .filter({ visible: true })
    .first()
    .click();
  await expect(page).toHaveURL(`${managementOrigin}/signin`);
}

function snapshotStorageIdentity(
  identity: CapturedStorageIdentity
): Readonly<CapturedStorageIdentity> {
  if (!identity.clientId || !identity.subjectToken) {
    throw new Error("Logger did not request a Storage database token");
  }
  return Object.freeze({
    clientId: identity.clientId,
    subjectToken: identity.subjectToken,
    exchangeCount: identity.exchangeCount,
  });
}

async function expectStoredPhotoAbsent(
  page: Page,
  identity: Readonly<CapturedStorageIdentity>,
  path: string
): Promise<void> {
  const response = await page.evaluate(
    async ({ url, nodeOrigin, identity, path }) => {
      const { StorageClient } = (await import(url)) as typeof import("@ofsdk/storage-client");
      const client = new StorageClient({
        idpBaseUrl: `${nodeOrigin}/idp`,
        storageBaseUrl: `${nodeOrigin}/storage`,
        clientId: identity.clientId as string,
        bearerToken: () => identity.subjectToken as string,
      });
      const files = (await client.listFileSystems()).find(({ name }) => name === "logger.images");
      if (!files) return { missingFileSystem: true as const };
      const socket = await client.openSocket(files.id, AbortSignal.timeout(5_000));
      try {
        return await socket.request({ type: "read", path });
      } finally {
        socket.close();
      }
    },
    {
      url: `/@fs${repositoryRoot}/packages/storage-client/esm/index.js`,
      nodeOrigin,
      identity,
      path,
    }
  );
  expect(response, "Expected logger.images File System to exist").not.toEqual({
    missingFileSystem: true,
  });
  expect(response).toMatchObject({ type: "error" });
}

async function readImageDigest(image: ReturnType<Page["getByRole"]>): Promise<number[]> {
  for (let attempt = 0; attempt < 3; attempt += 1) {
    try {
      return await image.evaluate(async (img: HTMLImageElement) => {
        const bytes = await (await fetch(img.src)).arrayBuffer();
        return Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)));
      });
    } catch (cause) {
      if (attempt === 2) throw cause;
    }
  }
  throw new Error("Could not read the rendered image bytes.");
}

test("Logger isolates synced photos and offline edits between two accounts in one browser profile", async ({
  browser,
}) => {
  const suffix = randomUUID().slice(0, 8);
  const accountAName = `Logger Account A ${suffix}`;
  const accountAEmail = `logger-a-${suffix}@example.test`;
  const accountAPassword = `account-a-${randomUUID()}`;
  const accountBName = `Logger Account B ${suffix}`;
  const accountBEmail = `logger-b-${suffix}@example.test`;
  const accountBPassword = `account-b-${randomUUID()}`;
  const selectionRequests: string[] = [];
  const contexts: BrowserContext[] = [];

  try {
    // 1. Disposable admin context: create two Users and capture Logger's registered OAuth client.
    const adminContext = await browser.newContext({ ignoreHTTPSErrors: true });
    let clientEntry: { key: string; value: string };
    try {
      const adminPage = await adminContext.newPage();
      await adminPage.goto(`${managementOrigin}/signin`);
      await adminPage.getByLabel("Username").fill(adminName);
      await adminPage.getByLabel("Password").fill(adminPassword);
      await adminPage.getByRole("button", { name: "Sign in", exact: true }).click();
      await expect(adminPage).toHaveURL(`${managementOrigin}/`, { timeout: 60_000 });
      await createManagementUser(adminPage, accountAName, accountAEmail, accountAPassword);
      await createManagementUser(adminPage, accountBName, accountBEmail, accountBPassword);
      await signInFromLogger(adminPage, adminName, adminPassword);
      const saved = await adminPage.evaluate(() => {
        for (let index = 0; index < localStorage.length; index += 1) {
          const key = localStorage.key(index);
          if (key?.endsWith(":client")) {
            const value = localStorage.getItem(key);
            if (value !== null) return { key, value };
          }
        }
        return null;
      });
      if (!saved) throw new Error("Logger did not persist its registered OAuth client entry");
      clientEntry = saved;
    } finally {
      await adminContext.close();
    }

    // 2. Single shared browser profile with the registered Logger OAuth client seeded.
    const sharedContext = await browser.newContext({ ignoreHTTPSErrors: true });
    contexts.push(sharedContext);
    const sharedPage = await sharedContext.newPage();
    const sharedIdentity = captureStorageIdentity(sharedPage, selectionRequests);
    await sharedPage.goto(loggerOrigin);
    await sharedPage.evaluate(({ key, value }) => localStorage.setItem(key, value), clientEntry);

    // Pre-sign-in: create Meals Log and Photo A1 locally.
    await sharedPage.goto(loggerOrigin);
    await sharedPage.getByRole("button", { name: "New Log" }).click();
    await sharedPage.getByRole("button", { name: /^Meals/ }).click();
    await expect(sharedPage.getByRole("heading", { name: "Meals" })).toBeVisible();
    const photoA1 = await addOfflineMealPhoto(sharedPage, "#2563eb", "Account A pre-signin photo");
    const digestA1 = await readImageDigest(photoA1);

    // Sign in as Account A; verify it claims and syncs the pre-sign-in photo.
    sharedIdentity.subjectToken = undefined;
    await signInFromLogger(sharedPage, accountAEmail, accountAPassword);
    await expect.poll(() => sharedIdentity.subjectToken, { timeout: 60_000 }).toBeTruthy();
    await expect(sharedPage.getByText(`Signed in as ${accountAName}.`)).toBeVisible();
    await expect(
      sharedPage.getByRole("link", { name: "Sync status: Synced", exact: true })
    ).toBeVisible({ timeout: 60_000 });
    const identityA1 = snapshotStorageIdentity(sharedIdentity);
    const clientA = storageClient(sharedContext, identityA1);
    const snapshotA1 = await waitForRemote(
      clientA,
      (snapshot) => snapshot.attachments.length === 1,
      "Account A pre-sign-in photo did not sync to Storage"
    );
    await expectStoredPhotos(sharedPage, identityA1, snapshotA1);
    const photoA1Path = text(snapshotA1.attachments[0] as SqlRow, "path");

    // Sign out; verify local owner message and offline edit stays local.
    await sharedPage.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(sharedPage.getByText(`Showing local data for ${accountAName}.`)).toBeVisible();
    const exchangesBeforeSignedOutA = sharedIdentity.exchangeCount;
    await sharedPage.getByRole("link", { name: "Meals", exact: true }).click();
    const photoA2 = await addOfflineMealPhoto(sharedPage, "#16a34a", "Account A signed-out photo");
    const digestA2 = await readImageDigest(photoA2);
    await sharedPage.waitForTimeout(1500);
    const afterSignedOutA = await readRemote(clientA);
    expect(afterSignedOutA?.attachments).toHaveLength(1);
    expect(sharedIdentity.exchangeCount).toBe(exchangesBeforeSignedOutA);

    // Switch browser profile to Account B; verify complete isolation from Account A.
    await signOutManagement(sharedPage);
    sharedIdentity.subjectToken = undefined;
    await signInFromLogger(sharedPage, accountBEmail, accountBPassword);
    await expect.poll(() => sharedIdentity.subjectToken, { timeout: 60_000 }).toBeTruthy();
    await expect(sharedPage.getByText(`Signed in as ${accountBName}.`)).toBeVisible();
    await expect(
      sharedPage
        .getByRole("main")
        .getByText(`Switched local data from ${accountAName} to ${accountBName}.`)
    ).toBeVisible();
    await expect(
      sharedPage.getByRole("link", { name: "Sync status: Synced", exact: true })
    ).toBeVisible({ timeout: 60_000 });
    await sharedPage.goto(loggerOrigin);
    await expect(sharedPage.getByText("Start Your First Log")).toBeVisible();
    await expect(sharedPage.getByRole("link", { name: /^Meals/ })).toHaveCount(0);

    const identityB = snapshotStorageIdentity(sharedIdentity);
    const clientB = storageClient(sharedContext, identityB);
    const remoteBInitial = await readRemote(clientB);
    if (remoteBInitial) {
      expect(remoteBInitial.logs).toHaveLength(0);
      expect(remoteBInitial.entries).toHaveLength(0);
      expect(remoteBInitial.attachments).toHaveLength(0);
    }
    await expectStoredPhotoAbsent(sharedPage, identityB, photoA1Path);

    // Add Photo B1 in Account B and confirm Storage receives only Account B's photo.
    await sharedPage.getByRole("button", { name: "New Log" }).click();
    await sharedPage.getByRole("button", { name: /^Meals/ }).click();
    await expect(sharedPage.getByRole("heading", { name: "Meals" })).toBeVisible();
    await addOfflineMealPhoto(sharedPage, "#dc2626", "Account B photo");
    const snapshotB1 = await waitForRemote(
      clientB,
      (snapshot) => snapshot.attachments.length === 1,
      "Account B photo did not sync to Storage"
    );
    await expectStoredPhotos(sharedPage, identityB, snapshotB1);
    const photoB1Path = text(snapshotB1.attachments[0] as SqlRow, "path");
    expect(photoB1Path).not.toBe(photoA1Path);

    // Verify a clean browser profile signed in as Account B restores Photo B1 without Account A.
    const cleanB = await createSignedInProfile(
      browser,
      accountBEmail,
      accountBPassword,
      selectionRequests,
      contexts,
      async (cleanPage) => {
        await cleanPage.goto(loggerOrigin);
        await cleanPage.evaluate(({ key, value }) => localStorage.setItem(key, value), clientEntry);
      }
    );
    await expect(cleanB.page.getByText("Records: Synced", { exact: true })).toBeVisible({
      timeout: 60_000,
    });
    await expect(cleanB.page.getByText("Images: Synced", { exact: true })).toBeVisible({
      timeout: 60_000,
    });
    await cleanB.page.goto(loggerOrigin);
    await cleanB.page.getByRole("link", { name: "Meals", exact: true }).click();
    await expect(
      cleanB.page.getByRole("img", { name: "Account B photo", exact: true })
    ).toBeVisible({ timeout: 60_000 });
    await expect(
      cleanB.page.getByRole("img", { name: "Account A pre-signin photo", exact: true })
    ).toHaveCount(0);
    await expect(
      cleanB.page.getByRole("img", { name: "Account A signed-out photo", exact: true })
    ).toHaveCount(0);

    // Return to Account A in shared profile; verify Photo A1 and offline Photo A2 restore and sync.
    await sharedPage.goto(`${loggerOrigin}/settings`);
    await sharedPage.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(sharedPage.getByText(`Showing local data for ${accountBName}.`)).toBeVisible();
    await signOutManagement(sharedPage);
    sharedIdentity.subjectToken = undefined;
    await signInFromLogger(sharedPage, accountAEmail, accountAPassword);
    await expect.poll(() => sharedIdentity.subjectToken, { timeout: 60_000 }).toBeTruthy();
    await expect(sharedPage.getByText(`Signed in as ${accountAName}.`)).toBeVisible();
    await sharedPage.goto(loggerOrigin);
    await sharedPage.getByRole("link", { name: "Meals", exact: true }).click();
    const restoredA1 = sharedPage.getByRole("img", {
      name: "Account A pre-signin photo",
      exact: true,
    });
    const restoredA2 = sharedPage.getByRole("img", {
      name: "Account A signed-out photo",
      exact: true,
    });
    await expect(restoredA1).toBeVisible();
    await expect(restoredA2).toBeVisible();
    expect(await readImageDigest(restoredA1)).toEqual(digestA1);
    expect(await readImageDigest(restoredA2)).toEqual(digestA2);
    await expect(sharedPage.getByRole("img", { name: "Account B photo", exact: true })).toHaveCount(
      0
    );
    const identityA2 = snapshotStorageIdentity(sharedIdentity);
    const clientAReturned = storageClient(sharedContext, identityA2);
    const snapshotA2 = await waitForRemote(
      clientAReturned,
      (snapshot) => snapshot.attachments.length === 2,
      "Account A signed-out photo did not sync after returning to Account A"
    );
    await expectStoredPhotos(sharedPage, identityA2, snapshotA2);
    const photoA2Path = snapshotA2.attachments
      .map((row) => text(row, "path"))
      .find((path) => path !== photoA1Path);
    expect(photoA2Path).toBeDefined();
    await expectStoredPhotoAbsent(sharedPage, identityA2, photoB1Path);
    const remoteBAfterA2 = await readRemote(clientB);
    expect(remoteBAfterA2, "Expected Account B remote database to exist").toBeDefined();
    if (!remoteBAfterA2) throw new Error("Account B remote database disappeared");
    expect(remoteBAfterA2.attachments.map((row) => text(row, "path"))).toEqual([photoB1Path]);
    await expectStoredPhotoAbsent(sharedPage, identityB, photoA1Path);
    await expectStoredPhotoAbsent(sharedPage, identityB, photoA2Path as string);
    expect(selectionRequests).toEqual([]);
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});

test("Logger resumes signed-in File System sync after a lost metadata socket", async ({
  browser,
}) => {
  const contexts: BrowserContext[] = [];
  /** The checkpoint that each File System metadata socket supplied. */
  const checkpoints: (string | null)[] = [];
  let loseNext = false;
  let lost: string | undefined;
  try {
    const source = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      [],
      contexts,
      (page) =>
        page.routeWebSocket(/\/storage\/filesystems\/[^/]+\/sync/, (socket) => {
          const url = new URL(socket.url());
          const server = socket.connectToServer();
          if (url.searchParams.get("mode") !== "metadata") return;
          const checkpoint = url.searchParams.get("checkpoint");
          checkpoints.push(checkpoint);
          if (!loseNext || !checkpoint) return;
          loseNext = false;
          lost = checkpoint;
          // Lose the first server frame and the connection with it.
          server.onMessage(() => {
            void socket.close({ code: 4000 });
            void server.close();
          });
        })
    );
    const { page } = source;
    await page.goto(loggerOrigin);
    await page.getByRole("button", { name: "New Log" }).click();
    await page.getByRole("button", { name: /^Meals/ }).click();
    await expect(page.getByRole("heading", { name: "Meals", exact: true })).toBeVisible();
    const logPath = new URL(page.url()).pathname;
    const logId = logPath.split("/").at(-1);
    const first = `before-loss-${randomUUID()}`;
    await addOfflineMealPhoto(page, "red", first);
    await expect
      .poll(() => checkpoints.some((value) => value !== null), { timeout: 60_000 })
      .toBe(true);

    loseNext = true;
    const second = `after-loss-${randomUUID()}`;
    await addOfflineMealPhoto(page, "blue", second);
    await expect
      .poll(() => lost && checkpoints.filter((value) => value === lost).length, {
        timeout: 60_000,
      })
      .toBeGreaterThan(1);

    await waitForRemote(
      source.client,
      (snapshot) =>
        snapshot.entries.filter((row) => text(row, "log_id", "uuid") === logId).length === 2,
      "Storage did not receive both Entries"
    );

    const restored = await createSignedInProfile(browser, adminName, adminPassword, [], contexts);
    await restored.page.goto(loggerOrigin);
    // Earlier tests in this serial suite also create a Meals Log.
    await restored.page.getByRole("main").locator(`a[href="${logPath}"]`).click();
    for (const caption of [first, second]) {
      await expect(restored.page.getByRole("img", { name: caption, exact: true })).toBeVisible({
        timeout: 90_000,
      });
    }
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});
