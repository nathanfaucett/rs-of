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
import { dataRoot, loggerOrigin, managementOrigin, nodeOrigin } from "./sync-test-config.js";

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
  const resource = await client.findSqlDatabaseByCreationKey("logger");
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

function text(row: SqlRow, column: string): string {
  const cell = row[column];
  if (cell?.type !== "text" || typeof cell.value !== "string") {
    throw new Error(`Expected remote SQL text column ${column}`);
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

async function createDiaryLogAndEntry(page: Page, marker: string) {
  await page.goto(loggerOrigin);
  await page.waitForLoadState("networkidle");
  await page.getByRole("button", { name: "Diary" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();

  await page.getByRole("button", { name: "Add entry" }).click();
  await page.getByLabel("Occurred at").fill("2026-06-15T20:00");
  await page.getByLabel("Entry", { exact: true }).fill(marker);
  await page.getByRole("button", { name: "Save entry" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await expect(page.getByText(marker, { exact: true })).toBeVisible();
}

async function openDiaryLog(page: Page) {
  await page.goto(loggerOrigin);
  await page.waitForLoadState("networkidle");
  await page.getByRole("link", { name: /Diary/ }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
}

async function addEntry(page: Page, occurredAt: string, marker: string) {
  await page.getByRole("button", { name: "Add entry" }).click();
  await page.getByLabel("Occurred at").fill(occurredAt);
  await page.getByLabel("Entry", { exact: true }).fill(marker);
  await page.getByRole("button", { name: "Save entry" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await expect(page.getByText(marker, { exact: true })).toBeVisible();
}

async function editEntryText(page: Page, marker: string) {
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.getByLabel("Entry", { exact: true }).fill(marker);
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await expect(page.getByText(marker, { exact: true })).toBeVisible();
}

async function warmEntryRoutes(page: Page) {
  // Dev-mode SvelteKit lazy-loads route chunks from the dev server, which an
  // offline context cannot reach. Pre-visit the edit and new-entry routes so
  // offline client-side navigation stays in memory (same trick as the
  // password-manager sync suite's warmLoginEditor).
  await page.getByRole("button", { name: "Edit", exact: true }).first().click();
  await expect(page.getByLabel("Entry", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await page.getByRole("button", { name: "Add entry" }).click();
  await expect(page.getByLabel("Occurred at")).toBeVisible();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
}

async function signInFromLogger(page: Page, usernameValue: string, passwordValue: string) {
  await page.goto(loggerOrigin);
  await page.waitForLoadState("networkidle");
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
  await expect(page.getByRole("button", { name: "Sign out (keeps local Logs)" })).toBeVisible();
}

function changedEntryValues(before: RemoteSnapshot, after: RemoteSnapshot): boolean {
  const previous = new Map(before.entries.map((row) => [text(row, "id"), text(row, "values")]));
  return after.entries.some((row) => {
    const prior = previous.get(text(row, "id"));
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
  contexts: BrowserContext[]
) {
  const context = await browser.newContext({ ignoreHTTPSErrors: true });
  contexts.push(context);
  const page = await context.newPage();
  const identity = captureStorageIdentity(page, selectionRequests);
  await page.goto(loggerOrigin);
  await signInFromLogger(page, username, password);
  await expect.poll(() => identity.subjectToken, { timeout: 30_000 }).toBeTruthy();
  return { context, page, client: storageClient(context, identity), identity };
}

test("Logger synchronizes, restores, and merges log history with a real Node", async ({
  browser,
  page,
}) => {
  const adminName = "logger-boundary-admin";
  const adminPassword = `node-admin-${randomUUID()}`;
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
    if (msg.type() === "error") consoleErrors.push(text);
    if (text.includes("[sql-sync]")) consoleLog.push(text);
  });
  page.on("pageerror", (error) => consoleErrors.push(String(error)));
  page.on("response", (response) => {
    if (response.status() >= 400) consoleErrors.push(`${response.status()} ${response.url()}`);
    const path = new URL(response.url()).pathname;
    if (path.startsWith("/storage/") || path.startsWith("/idp/")) {
      consoleLog.push(`${response.status()} ${response.request().method()} ${path}`);
    }
  });

  async function syncStatusText(): Promise<string> {
    await page.goto(loggerOrigin).catch(() => {});
    await page.waitForLoadState("networkidle").catch(() => {});
    return (
      (await page
        .getByText(/^Sync status:/)
        .first()
        .textContent()
        .catch(() => "unavailable")) ?? "unavailable"
    );
  }

  try {
    await setUpInstallation(page, adminName, adminPassword);
    await createDiaryLogAndEntry(page, markers[0]);
    const persistenceBeforeSync = persistenceFingerprint(await persistenceFiles(dataRoot));
    await signInFromLogger(page, adminName, adminPassword);

    await expect.poll(() => storageIdentity.subjectToken, { timeout: 30_000 }).toBeTruthy();
    const client = storageClient(page.context(), storageIdentity);
    const firstUpload = await waitForRemote(
      client,
      (snapshot) =>
        snapshot.logs.length === 1 &&
        snapshot.entries.length === 1 &&
        entryTexts(snapshot).some((values) => values.includes(markers[0])),
      "Storage did not expose the uploaded Logger database"
    );
    await expect(page.getByText(/^Sync status: Synced$/)).toBeVisible({ timeout: 30_000 });
    expect(text(firstUpload.logs[0] ?? {}, "name")).toBe("Diary");

    const firstPersistence = await persistenceFiles(dataRoot);
    expect(firstPersistence.length).toBeGreaterThan(0);
    expect(persistenceFingerprint(firstPersistence)).not.toBe(persistenceBeforeSync);
    // Logger content is plaintext through the Storage API by design; the
    // firstUpload read above already asserted the marker in remote rows.

    await openDiaryLog(page);
    await editEntryText(page, markers[1]);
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

    await page.goto(loggerOrigin);
    await page.waitForLoadState("networkidle");
    try {
      await expect(page.getByText(/^Sync status: Synced$/)).toBeVisible({ timeout: 60_000 });
    } catch (cause) {
      const status = await page
        .getByText(/^Sync status:/)
        .first()
        .textContent()
        .catch(() => "unavailable");
      throw new Error(
        `Status after reload: ${status}. Console errors: ${consoleErrors.join(" | ") || "none"}. Sync log: ${consoleLog.slice(-8).join(" ; ") || "none"}`,
        { cause }
      );
    }
    await expect(page.getByRole("button", { name: "Sign out (keeps local Logs)" })).toBeVisible();
    await page.getByRole("button", { name: "Sign out (keeps local Logs)" }).click();
    await expect(page.getByRole("button", { name: "Sign in to sync" })).toBeVisible();
    await expect(page.getByRole("link", { name: /Diary/ })).toBeVisible();
    const exchangesAfterSignOut = storageIdentity.exchangeCount;
    await page.waitForTimeout(1500);
    expect(storageIdentity.exchangeCount).toBe(exchangesAfterSignOut);

    const beforeSignedOutEdit = await readRemote(client);
    if (!beforeSignedOutEdit) throw new Error("The signed-out Resource disappeared");
    await openDiaryLog(page);
    await editEntryText(page, markers[2]);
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

    const resources = await client.listSqlDatabases();
    expect(
      resources.filter((resource) => resource.name === "logger").map((resource) => resource.id)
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
    await warmEntryRoutes(profileA.page);

    const profileB = await createSignedInProfile(
      browser,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    await openDiaryLog(profileB.page);
    await expect(profileB.page.getByText(markers[2], { exact: true })).toBeVisible();
    await warmEntryRoutes(profileB.page);

    const branchBase = await readRemote(client);
    if (!branchBase) throw new Error("The synchronized Resource disappeared before offline edits");
    await profileA.context.setOffline(true);
    await editEntryText(profileA.page, markers[3]);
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
