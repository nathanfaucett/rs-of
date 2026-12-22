import { randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import type { APIRequestContext, Browser, Page } from "@playwright/test";
import { expect } from "@playwright/test";
import {
  captureStorageIdentity,
  createVaultAndRecords,
  setUpInstallation,
  signInFromPasswordManager,
  storageClient,
  unlockExistingVault,
  verifyLoginPassword,
  verifySecureNote,
  waitForRemote,
} from "./real-backend.js";
import {
  joinedNodeOrigin,
  managementOrigin,
  nodeOrigin,
  passwordManagerOrigin,
} from "./sync-test-config.js";

export async function withNativeVault(
  {
    browser,
    page,
    request,
    syncNode,
    joinedNode,
  }: {
    browser: Browser;
    page: Page;
    request: APIRequestContext;
    syncNode: { dataRoot: string };
    joinedNode: { dataRoot: string };
  },
  verify?: (vault: {
    receiver: Page;
    storage: ReturnType<typeof storageClient>;
    resourceId: string;
    vaultName: string;
    loginName: string;
    loginSecret: string;
    noteName: string;
    master: string;
    identityKey: string;
    localLookup: (key: string) => ReturnType<APIRequestContext["get"]>;
    deviceBase: string;
    deviceToken: string;
    selection: {
      deviceId: string;
      userId: string;
      applicationId: string;
      resourceKind: "sql";
      resourceId: string;
    };
    management: string;
  }) => Promise<void>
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
  const headers = {
    Origin: managementOrigin,
    Authorization: `Setup ${code}`,
    "Content-Type": "application/json",
  };
  expect(
    (
      await request.post(`${joinedNodeOrigin}/setup/node/choice`, { headers, data: '"join"' })
    ).status()
  ).toBe(204);
  async function joinAction(data: Record<string, unknown>) {
    const response = await request.post(`${joinedNodeOrigin}/setup/join`, { headers, data });
    expect(response.status()).toBe(200);
    return response.json();
  }
  await expect
    .poll(async () => (await (await request.get(`${joinedNodeOrigin}/setup/node`)).json()).state)
    .toBe("joining");
  await joinAction({
    action: "prepare_unified",
    installation: nodeOrigin,
    name: "Receiving Device",
    address: joinedNodeOrigin,
  });
  await joinAction({ action: "request", accessToken, trustedInstallation: nodeOrigin });
  const approved = await joinAction({ action: "approve", accessToken });
  expect(approved.stage).toBe("approved");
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
    [approved.deviceId, resource.id],
    [source.id, unlockIdentity.id],
    [approved.deviceId, unlockIdentity.id],
  ]) {
    const placement = await request.put(`${nodeOrigin}/storage/selections`, {
      headers: { Authorization: `Bearer ${management}` },
      data: { deviceId, userId, applicationId, resourceKind: "sql", resourceId },
    });
    expect(placement.status()).toBe(204);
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
  expect((await (await localLookup("password-manager")).json()).id).toBe(resource.id);
  expect((await localLookup("password-manager", accessToken)).status()).toBe(401);
  const otherApplication = await exchange("storage:databases", true);
  expect((await localLookup("password-manager", otherApplication)).status()).toBe(404);
  expect((await localLookup(controlKey)).status()).toBe(404);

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
    await receiver.getByLabel("Node URL").fill(joinedNodeOrigin);
    await receiver.getByRole("button", { name: "Save Node URL" }).click();
    await expect(receiver.getByText("Node URL saved. Sign in to use it.")).toBeVisible();
    // The profile starts with A as its default before the operator selects B.
    expect(sourceAttempts.every((url) => new URL(url).pathname === "/storage/health")).toBe(true);
    sourceAttempts.length = 0;
    await signInFromPasswordManager(receiver, passwordManagerOrigin, username, password);
    await unlockExistingVault(receiver, passwordManagerOrigin, vaultName, master);
    await verifyLoginPassword(receiver, loginName, loginSecret);
    await verifySecureNote(receiver, noteName, noteSecret);
    expect(sockets).toContain(`${joinedNodeOrigin.replace(/^https/, "wss")}/storage/sync/ws`);
    expect(sourceAttempts).toEqual([]);
    await verify?.({
      receiver,
      storage,
      resourceId: resource.id,
      vaultName,
      loginName,
      loginSecret,
      noteName,
      master,
      identityKey,
      localLookup,
      deviceBase,
      deviceToken,
      management,
      selection: {
        deviceId: approved.deviceId,
        userId,
        applicationId,
        resourceKind: "sql",
        resourceId: resource.id,
      },
    });
  } finally {
    await context.close();
  }
}
