import { randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { type APIRequestContext, type Browser, expect, type Page } from "@playwright/test";
import {
  captureStorageIdentity,
  createVaultAndRecords,
  linkLocalVault,
  setUpInstallation,
  signInFromPasswordManager,
  storageClient,
  unlockExistingVault,
  verifyLoginPassword,
  verifySecureNote,
  waitForRemote,
} from "./real-backend.js";
import {
  joinedManagementOrigin,
  joinedNodeOrigin,
  managementOrigin,
  nodeOrigin,
  passwordManagerOrigin,
} from "./sync-test-config.js";

export async function setUpNativeVault(
  page: Page,
  request: APIRequestContext,
  syncNode: { dataRoot: string },
  joinedNode: { dataRoot: string }
) {
  const username = `native-${randomUUID()}`;
  const password = `operator-${randomUUID()}`;
  const master = `master-${randomUUID()}`;
  const loginSecret = `login-${randomUUID()}`;
  const noteSecret = `note-${randomUUID()}`;
  const identity = captureStorageIdentity(page, nodeOrigin, []);
  await setUpInstallation(page, managementOrigin, syncNode.dataRoot, username, password);
  const { vaultName, loginName, noteName } = await createVaultAndRecords(
    page,
    passwordManagerOrigin,
    master,
    [loginSecret, noteSecret]
  );
  await signInFromPasswordManager(page, passwordManagerOrigin, username, password);
  await unlockExistingVault(page, passwordManagerOrigin, vaultName, master);
  await linkLocalVault(page, passwordManagerOrigin, master);
  await page
    .getByRole("button", { name: "Lock vault", exact: true })
    .filter({ visible: true })
    .click();
  await expect(page).toHaveURL(passwordManagerOrigin);
  await expect.poll(() => identity.subjectToken).toBeTruthy();
  const storage = storageClient(page.context(), nodeOrigin, identity);
  let resource: Awaited<ReturnType<typeof storage.findSqlDatabaseByCreationKey>>;
  await expect
    .poll(
      async () => {
        resource = await storage
          .findSqlDatabaseByCreationKey("password-manager")
          .catch(() => undefined);
        return resource?.id;
      },
      { timeout: 60_000 }
    )
    .toBeTruthy();
  if (!resource) throw new Error("No uploaded vault Resource");
  await waitForRemote(
    storage,
    resource.id,
    (snapshot) => snapshot.secrets.length === 2,
    "A did not receive the vault history"
  );
  const { applicationId } = await storage.getDatabase(resource.id);
  let unlockIdentity: { id: string; name: string } | undefined;
  await expect
    .poll(
      async () => {
        const resource = (await storage.listDatabases()).find((entry) =>
          entry.name?.startsWith("password-manager-user-identity-")
        );
        if (resource?.name) unlockIdentity = { id: resource.id, name: resource.name };
        return unlockIdentity?.id;
      },
      { timeout: 60_000 }
    )
    .toBeTruthy();
  if (!unlockIdentity) throw new Error("No encrypted User identity Resource");
  const controlKey = `control-${randomUUID()}`;
  const control = await storage.ensureDatabase({ creationKey: controlKey });
  const ready = await (await request.get(`${nodeOrigin}/setup/node`)).json();
  const oidc = `${ready.idp}/oauth2/token`;
  const clientId = ready.login_client.client_id as string;
  const signedIn = await request.post(oidc, {
    form: { grant_type: "password", client_id: clientId, username, password, scope: "openid" },
  });
  expect(signedIn.status()).toBe(200);
  const { access_token: accessToken } = await signedIn.json();
  const { sub: userId } = await (
    await request.get(`${ready.idp}/userinfo`, {
      headers: { Authorization: `Bearer ${accessToken}` },
    })
  ).json();
  const code = (await readFile(join(joinedNode.dataRoot, "node-admission/state"), "utf8")).trim();
  const joinPage = await page.context().newPage();
  let approved: { deviceId: string };
  try {
    await joinPage.goto(`${joinedManagementOrigin}/setup`);
    await joinPage.getByText("Join an existing Installation", { exact: true }).click();
    await joinPage.getByLabel("Node setup code").fill(code);
    await joinPage.getByRole("button", { name: "Continue", exact: true }).click();
    await expect(joinPage).toHaveURL(`${joinedManagementOrigin}/setup/join`);
    await joinPage.getByLabel("Existing Node URL").fill(nodeOrigin);
    await joinPage.getByLabel("Joining Device name").fill("Receiving Device");
    await joinPage.getByRole("button", { name: "Prepare join", exact: true }).click();
    await expect(joinPage.getByText(ready.accepting_public_key, { exact: true })).toBeVisible();
    const signInForJoin = async () => {
      await joinPage.getByLabel("I trust this Installation.").check();
      await joinPage.getByLabel("Installation administrator").fill(username);
      await joinPage.getByLabel("Administrator password").fill(password);
      await joinPage.getByRole("button", { name: "Sign in to Installation", exact: true }).click();
    };
    await signInForJoin();
    await joinPage.getByRole("button", { name: "Request pairing", exact: true }).click();
    await expect(joinPage.getByText("Pairing is pending.")).toBeVisible();
    const deviceId = joinPage.locator("dt").filter({ hasText: "Device record ID" }).locator("+ dd");
    const pendingId = await deviceId.innerText();

    await joinPage.reload();
    await expect(joinPage.getByLabel("Node setup code")).toBeEmpty();
    await joinPage.getByLabel("Node setup code").fill(code);
    const resumed = joinPage.waitForResponse(
      (response) =>
        response.url() === `${joinedNodeOrigin}/setup/join` &&
        response.request().method() === "POST"
    );
    await joinPage.getByRole("button", { name: "Resume join", exact: true }).click();
    const resumeResponse = await resumed;
    expect(resumeResponse.ok()).toBe(true);
    expect(await resumeResponse.json()).toMatchObject({ stage: "pending", deviceId: pendingId });
    await expect(joinPage.getByText("Pairing is pending.")).toBeVisible();
    await expect(deviceId).toHaveText(pendingId);
    await signInForJoin();
    await joinPage.getByRole("button", { name: "Approve this Device", exact: true }).click();
    await expect(joinPage.getByText("This Node joined as a Device.")).toBeVisible();
    const response = await request.get(`${joinedNodeOrigin}/setup/join`, {
      headers: { Origin: joinedManagementOrigin },
    });
    expect(response.ok()).toBe(true);
    approved = await response.json();
    expect(approved.deviceId).toBe(pendingId);
  } finally {
    await joinPage.close();
  }
  await expect
    .poll(async () => (await (await request.get(`${joinedNodeOrigin}/setup/node`)).json()).storage)
    .toBe(`${joinedNodeOrigin}/storage`);

  async function exchange(resource: string, readStorage = false) {
    const response = await request.post(oidc, {
      form: {
        grant_type: "urn:ietf:params:oauth:grant-type:token-exchange",
        client_id: clientId,
        resource,
        subject_token: accessToken,
        subject_token_type: "urn:ietf:params:oauth:token-type:access_token",
        ...(readStorage
          ? { authorization_details: JSON.stringify([{ type: "storage", actions: ["read"] }]) }
          : {}),
      },
    });
    expect(response.status()).toBe(200);
    return (await response.json()).access_token as string;
  }
  const deviceBase = `${nodeOrigin}/device`;
  const deviceToken = await exchange(deviceBase);
  const inventory = await (
    await request.get(`${deviceBase}/devices`, {
      headers: { Authorization: `Bearer ${deviceToken}` },
    })
  ).json();
  const source = inventory.find(
    (device: { publicKey: string }) => device.publicKey === ready.accepting_public_key
  );
  expect(source).toBeDefined();
  const management = await exchange("idp-management");
  for (const [deviceId, resourceId] of [
    [source.id, control.id],
    [source.id, resource.id],
    [source.id, unlockIdentity.id],
  ]) {
    const placement = await request.put(`${nodeOrigin}/storage/selections`, {
      headers: { Authorization: `Bearer ${management}` },
      data: { deviceId, userId, applicationId, resourceKind: "sql", resourceId },
    });
    expect(placement.status()).toBe(204);
  }
  const admin = await page.context().newPage();
  try {
    await admin.goto(`${managementOrigin}/storage`);
    await admin.getByRole("combobox", { name: "Storage User" }).selectOption(userId);
    await admin.getByRole("combobox", { name: "Storage Application" }).selectOption(applicationId);
    await admin.getByRole("combobox", { name: "Storage Device" }).selectOption(approved.deviceId);
    for (const id of [resource.id, unlockIdentity.id]) {
      const row = admin.getByRole("row").filter({ has: admin.getByText(id, { exact: true }) });
      await row.getByRole("button", { name: "Select for Device", exact: true }).click();
      await expect(
        row.getByRole("button", { name: "Deselect Resource", exact: true })
      ).toBeVisible();
    }
  } finally {
    await admin.close();
  }
  const ownerToken = await storage.getStorageToken("storage:databases", ["read"]);
  const localLookup = (key: string, token = ownerToken) =>
    request.get(`${joinedNodeOrigin}/storage/databases/by-creation-key`, {
      params: { creation_key: key },
      headers: { Authorization: `Bearer ${token}` },
    });
  await expect
    .poll(async () => (await localLookup("password-manager")).status(), { timeout: 90_000 })
    .toBe(200);
  const identityKey = unlockIdentity.name;
  await expect
    .poll(async () => (await localLookup(identityKey)).status(), { timeout: 60_000 })
    .toBe(200);

  return {
    username,
    password,
    master,
    loginSecret,
    noteSecret,
    vaultName,
    loginName,
    noteName,
    storage,
    resource,
    controlKey,
    identityKey,
    accessToken,
    localLookup,
    exchange,
    deviceBase,
    deviceToken,
    management,
    selection: { deviceId: approved.deviceId, userId, applicationId },
  };
}

export async function openReceivingProfile(browser: Browser, username: string, password: string) {
  const context = await browser.newContext({ ignoreHTTPSErrors: true, serviceWorkers: "block" });
  try {
    const isSourceStorage = (url: URL) =>
      url.origin === nodeOrigin && /^\/storage(?:\/|$)/.test(url.pathname);
    const sourceAttempts: string[] = [];
    await context.route(isSourceStorage, async (route) => {
      sourceAttempts.push(route.request().url());
      await route.abort();
    });
    await context.routeWebSocket(
      (url) => isSourceStorage(new URL(url.href.replace(/^ws/, "http"))),
      async (socket) => {
        sourceAttempts.push(socket.url());
        await socket.close();
      }
    );
    const receiver = await context.newPage();
    const sockets: string[] = [];
    receiver.on("websocket", (socket) => sockets.push(socket.url()));
    await receiver.goto(`${passwordManagerOrigin}/settings`);
    await expect(
      receiver.getByText("Check the URL in Advanced server settings.", { exact: false })
    ).toBeVisible();
    await expect(
      receiver.getByText(/unavailable or returned an invalid setup descriptor/)
    ).toHaveCount(1);
    await expect(receiver.getByLabel("Sync Server URL")).toBeVisible();
    await receiver.getByLabel("Sync Server URL").fill(joinedNodeOrigin);
    await receiver.getByRole("button", { name: "Save Sync Server URL" }).click();
    await expect(receiver.getByText("Sync Server URL saved.")).toBeVisible();
    // The profile starts with A as its default before the operator selects B.
    expect(sourceAttempts.every((url) => new URL(url).pathname === "/storage/health")).toBe(true);
    sourceAttempts.length = 0;
    await signInFromPasswordManager(receiver, passwordManagerOrigin, username, password);
    return { context, receiver, sockets, sourceAttempts };
  } catch (error) {
    await context.close();
    throw error;
  }
}

export async function verifyReceivingVault(
  vault: Awaited<ReturnType<typeof setUpNativeVault>>,
  { receiver, sockets, sourceAttempts }: Awaited<ReturnType<typeof openReceivingProfile>>
) {
  await unlockExistingVault(receiver, passwordManagerOrigin, vault.vaultName, vault.master);
  await verifyLoginPassword(receiver, vault.loginName, vault.loginSecret);
  await verifySecureNote(receiver, vault.noteName, vault.noteSecret);
  expect(sockets).toContain(`${joinedNodeOrigin.replace(/^https/, "wss")}/storage/sync/ws`);
  expect(sourceAttempts).toEqual([]);
}

export async function pullNativeSecretEnvelopes(
  browser: Browser,
  resourceId: string,
  token: string
) {
  const context = await browser.newContext({ ignoreHTTPSErrors: true, serviceWorkers: "block" });
  try {
    const probe = await context.newPage();
    await probe.goto(passwordManagerOrigin);
    return await probe.evaluate(
      async ({ module, resourceId, storage, token }) => {
        const { pullSecretEnvelopes }: typeof import("./native-replica-probe.js") = await import(
          module
        );
        return pullSecretEnvelopes(storage, resourceId, token);
      },
      {
        module: "/tests/native-replica-probe.ts",
        resourceId,
        storage: `${joinedNodeOrigin}/storage`,
        token,
      }
    );
  } finally {
    await context.close();
  }
}

// Initial restore can be read-only. Wake both attachments while A can issue write tokens.
export async function waitForReceivingWriteSession({
  receiver,
  sockets,
}: {
  receiver: Page;
  sockets: string[];
}) {
  const synced = receiver.getByLabel("Cloud backup: Synced", { exact: true });
  await expect(synced).toBeVisible();
  const joinedSocket = `${joinedNodeOrigin.replace(/^https/, "wss")}/storage/sync/ws`;
  const countJoinedSockets = () => sockets.filter((url) => url === joinedSocket).length;
  const beforeWake = countJoinedSockets();
  const writes = new Set();
  const observeWrite = (response: import("@playwright/test").Response) => {
    if (!response.ok() || response.url() !== `${nodeOrigin}/idp/oauth2/token`) return;
    const form = new URLSearchParams(response.request().postData() ?? "");
    if (
      form.get("resource") === "storage:sync" &&
      form.get("authorization_details") === '[{"type":"storage","actions":["read","write"]}]'
    )
      writes.add(response.request());
  };
  receiver.on("response", observeWrite);
  try {
    await receiver.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect.poll(() => writes.size).toBeGreaterThanOrEqual(2);
    await expect.poll(countJoinedSockets).toBeGreaterThanOrEqual(beforeWake + 2);
    await expect(synced).toBeVisible();
  } finally {
    receiver.off("response", observeWrite);
  }
}
