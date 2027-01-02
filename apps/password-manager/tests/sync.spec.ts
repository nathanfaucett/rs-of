import { createHash, randomUUID } from "node:crypto";
import { DatabaseOperationError } from "@ofsdk/storage-client";
import type { BrowserContext, Page } from "@playwright/test";
import { expect } from "@playwright/test";
import {
  assertEnvelope,
  captureStorageIdentity,
  changedSecretCiphertext,
  createSignedInProfile,
  createUser,
  createVaultAndRecords,
  editLoginPassword,
  linkLocalVault,
  persistenceFiles,
  type RemoteSnapshot,
  readRemote,
  setUpInstallation,
  signInFromPasswordManager,
  snapshotFingerprint,
  storageClient,
  text,
  unlockExistingVault,
  verifyLoginPassword,
  verifySecureNote,
  waitForRemote,
} from "./real-backend.js";
import { test } from "./sync-node.js";
import { managementOrigin, nodeOrigin, passwordManagerOrigin } from "./sync-test-config.js";
import { createNamedVault, setUpMasterPassword, unlockProfile } from "./vault-flow.js";

function assertEncryptedSnapshot(snapshot: RemoteSnapshot, markers: string[]) {
  expect(snapshot.vaults).toHaveLength(1);
  expect(snapshot.secrets.length).toBeGreaterThanOrEqual(2);
  for (const row of snapshot.secrets) {
    assertEnvelope(text(row, "ciphertext"), text(row, "nonce"));
  }
  for (const row of snapshot.folders) {
    assertEnvelope(text(row, "ciphertext"), text(row, "nonce"));
  }
  // Every protected vault key row is one opaque RSA-2048 block: the server keeps no vault key.
  expect(snapshot.protectedKeys).toHaveLength(2);
  for (const row of snapshot.protectedKeys) {
    expect(Buffer.from(text(row, "ciphertext"), "base64").byteLength).toBe(256);
  }

  const remoteText = JSON.stringify(snapshot);
  for (const marker of markers) expect(remoteText).not.toContain(marker);
}

function persistenceFingerprint(files: Buffer[]): string {
  const hash = createHash("sha256");
  for (const file of files.slice().sort(Buffer.compare)) {
    hash.update(String(file.byteLength));
    hash.update(file);
  }
  return hash.digest("hex");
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
  await page.getByRole("button", { name: itemName, exact: true }).click();
  await page
    .getByRole("region", { name: itemName, exact: true })
    .getByRole("button", { name: "Move to Trash", exact: true })
    .click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Move to Trash", exact: true })
    .click();
  await expect(page.getByRole("button", { name: itemName, exact: true })).toHaveCount(0);
}

async function verifyMergedVault(
  page: Page,
  vaultName: string,
  masterPassword: string,
  loginName: string,
  loginPassword: string,
  noteName: string
) {
  await unlockExistingVault(page, passwordManagerOrigin, vaultName, masterPassword);
  await expect(page.getByRole("button", { name: noteName, exact: true })).toHaveCount(0);
  await verifyLoginPassword(page, loginName, loginPassword);
  await page.getByRole("link", { name: "Trash", exact: true }).click();
  await expect(page.getByRole("listitem").filter({ hasText: noteName })).toBeVisible();
}

test("Password Manager restores encrypted vault history after a production Node restart", async ({
  browser,
  page: initialPage,
  syncNode,
}) => {
  let page = initialPage;
  const adminName = "owner-boundary-admin";
  const adminPassword = `node-admin-${randomUUID()}`;
  const masterPassword = `vault-master-${randomUUID()}`;
  const markers = [
    `secret-marker-${randomUUID()}`,
    `note-marker-${randomUUID()}`,
    `later-edit-marker-${randomUUID()}`,
    `offline-edit-marker-${randomUUID()}`,
    `signed-out-marker-${randomUUID()}`,
  ] as const;
  const selectionRequests: string[] = [];
  const storageIdentity = captureStorageIdentity(page, nodeOrigin, selectionRequests);
  const contexts: BrowserContext[] = [];

  try {
    await setUpInstallation(page, managementOrigin, syncNode.dataRoot, adminName, adminPassword);
    await syncNode.stop();
    const { vaultName, loginName, loginUsername, noteName } = await createVaultAndRecords(
      page,
      passwordManagerOrigin,
      masterPassword,
      [markers[0], markers[1]]
    );
    await editLoginPassword(page, passwordManagerOrigin, loginName, markers[3]);
    await syncNode.start("ready");
    const persistenceBeforeSync = persistenceFingerprint(await persistenceFiles(syncNode.dataRoot));
    await signInFromPasswordManager(page, passwordManagerOrigin, adminName, adminPassword);
    await unlockExistingVault(page, passwordManagerOrigin, vaultName, masterPassword);
    await linkLocalVault(page, passwordManagerOrigin);

    await expect.poll(() => storageIdentity.subjectToken, { timeout: 30_000 }).toBeTruthy();
    let client = storageClient(page.context(), nodeOrigin, storageIdentity);
    let resourceId: string | undefined;
    await expect
      .poll(
        async () => {
          try {
            resourceId = (await client.findSqlDatabaseByCreationKey("password-manager.vault"))?.id;
            return resourceId;
          } catch (cause) {
            if (cause instanceof DatabaseOperationError && cause.status === 503) return;
            throw cause;
          }
        },
        { timeout: 120_000, message: "The Password Manager Resource was not created" }
      )
      .toBeTruthy();
    if (!resourceId) throw new Error("Storage returned no vault Resource ID");
    const firstUpload = await waitForRemote(
      client,
      resourceId,
      (snapshot) => snapshot.secrets.length >= 2,
      "Storage did not expose the uploaded vault"
    );
    await expect(page.getByRole("link", { name: "Sync status: Synced", exact: true })).toBeVisible({
      timeout: 30_000,
    });

    expect(firstUpload.vaults.map((row) => text(row, "name"))).toEqual([vaultName]);
    const privateMarkers = [...markers, masterPassword, loginName, loginUsername, noteName];
    assertEncryptedSnapshot(firstUpload, privateMarkers);

    await page.context().close();
    await syncNode.stop();
    const firstPersistence = await persistenceFiles(syncNode.dataRoot);
    expect(firstPersistence.length).toBeGreaterThan(0);
    expect(persistenceFingerprint(firstPersistence)).not.toBe(persistenceBeforeSync);
    for (const file of firstPersistence) {
      for (const marker of privateMarkers) expect(file.includes(Buffer.from(marker))).toBe(false);
    }

    await syncNode.start("ready");
    const recovered = await createSignedInProfile(
      browser,
      passwordManagerOrigin,
      nodeOrigin,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    page = recovered.page;
    client = recovered.client;
    expect(snapshotFingerprint(await readRemote(client, resourceId))).toBe(
      snapshotFingerprint(firstUpload)
    );
    await unlockExistingVault(page, passwordManagerOrigin, vaultName, masterPassword);
    await verifyLoginPassword(page, loginName, markers[3]);
    await verifySecureNote(page, noteName, markers[1]);
    await page.getByRole("button", { name: "Close details", exact: true }).click();

    await editLoginPassword(page, passwordManagerOrigin, loginName, markers[2]);
    const onlineEdit = await waitForRemote(
      client,
      resourceId,
      (snapshot) => changedSecretCiphertext(firstUpload, snapshot),
      "The later Password Manager edit did not change remote ciphertext"
    );
    await expect(
      page.getByRole("link", { name: "Sync status: Synced", exact: true })
    ).toBeVisible();
    expect(onlineEdit.resourceId).toBe(resourceId);
    assertEncryptedSnapshot(onlineEdit, privateMarkers);

    await page.goto(`${passwordManagerOrigin}/settings`);
    await expect(page.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(page.getByRole("button", { name: "Sign in to sync" })).toBeVisible();

    const beforeSignedOutEdit = await readRemote(client, resourceId);
    await page.goto(passwordManagerOrigin);
    await unlockExistingVault(page, passwordManagerOrigin, vaultName, masterPassword);
    await editLoginPassword(page, passwordManagerOrigin, loginName, markers[4]);
    await page.goto(`${passwordManagerOrigin}/settings`);
    await expect(page.getByRole("button", { name: "Sign in to sync" })).toBeVisible();
    await page.reload();
    await expect(page.getByRole("button", { name: "Sign in to sync" })).toBeVisible();
    const afterSignedOutEdit = await readRemote(client, resourceId);
    expect(snapshotFingerprint(afterSignedOutEdit)).toBe(snapshotFingerprint(beforeSignedOutEdit));

    await signInFromPasswordManager(page, passwordManagerOrigin, adminName, adminPassword);
    const signedInAgain = await waitForRemote(
      client,
      resourceId,
      (snapshot) => changedSecretCiphertext(afterSignedOutEdit, snapshot),
      "The signed-out local edit did not synchronize after sign-in"
    );
    expect(signedInAgain.resourceId).toBe(resourceId);
    assertEncryptedSnapshot(signedInAgain, privateMarkers);

    const resources = await client.listDatabases();
    expect(
      resources
        .filter((resource) => resource.name === "password-manager.vault")
        .map((resource) => resource.id)
    ).toEqual([resourceId]);

    const profileA = await createSignedInProfile(
      browser,
      passwordManagerOrigin,
      nodeOrigin,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );

    await unlockExistingVault(profileA.page, passwordManagerOrigin, vaultName, masterPassword);
    await verifyLoginPassword(profileA.page, loginName, markers[4]);
    await verifySecureNote(profileA.page, noteName, markers[1]);
    await warmLoginEditor(profileA.page, loginName);

    const profileB = await createSignedInProfile(
      browser,
      passwordManagerOrigin,
      nodeOrigin,
      adminName,
      adminPassword,
      selectionRequests,
      contexts,
      true
    );

    await unlockExistingVault(profileB.page, passwordManagerOrigin, vaultName, masterPassword);
    await verifyLoginPassword(profileB.page, loginName, markers[4]);
    await verifySecureNote(profileB.page, noteName, markers[1]);

    const unknownId = randomUUID();
    const scoped = await client.checkSqlChanges([resourceId, unknownId]);
    expect(Object.keys(scoped)).toEqual([resourceId]);
    const unauthenticated = await profileB.context.request.post(
      `${nodeOrigin}/storage/databases/changes`,
      { data: { databaseIds: [resourceId] } }
    );
    expect(unauthenticated.status()).toBe(401);

    const receiver = profileB.page;
    await receiver.bringToFront();
    await expect(
      receiver.getByRole("link", { name: "Sync status: Synced", exact: true })
    ).toBeVisible();
    let historyExchanges = 0;
    receiver.on("websocket", (socket) => {
      if (new URL(socket.url()).pathname.endsWith("/storage/sync/ws")) historyExchanges++;
    });
    const idleCheck = () =>
      receiver.waitForResponse((response) =>
        new URL(response.url()).pathname.endsWith("/storage/databases/changes")
      );
    const unchanged = idleCheck();
    await receiver.clock.fastForward(60_000);
    const unchangedResponse = await unchanged;
    expect(unchangedResponse.ok()).toBe(true);
    await unchangedResponse.finished();
    expect(historyExchanges).toBe(0);
    expect(await receiver.evaluate(() => document.visibilityState)).toBe("visible");

    const beforeForegroundEdit = await readRemote(client, resourceId);
    await editLoginPassword(profileA.page, passwordManagerOrigin, loginName, markers[0]);
    await waitForRemote(
      client,
      resourceId,
      (snapshot) => changedSecretCiphertext(beforeForegroundEdit, snapshot),
      "The writer did not publish the foreground edit"
    );
    await expect(
      profileA.page.getByRole("link", { name: "Sync status: Synced", exact: true })
    ).toBeVisible();
    expect(await receiver.evaluate(() => document.visibilityState)).toBe("visible");
    const changed = idleCheck();
    await receiver.clock.fastForward(60_000);
    expect((await changed).ok()).toBe(true);
    await expect.poll(() => historyExchanges).toBeGreaterThan(0);
    await expect(
      receiver.getByRole("link", { name: "Sync status: Synced", exact: true })
    ).toBeVisible();
    await verifyLoginPassword(receiver, loginName, markers[0]);
    await receiver.getByRole("button", { name: "Close details", exact: true }).click();

    const branchBase = await readRemote(client, resourceId);
    await profileA.context.setOffline(true);
    await editLoginPassword(profileA.page, passwordManagerOrigin, loginName, markers[2]);
    await profileB.context.setOffline(true);
    await moveItemToTrash(profileB.page, noteName);

    await profileA.context.setOffline(false);
    await profileA.page.reload();
    const afterBranchA = await waitForRemote(
      client,
      resourceId,
      (snapshot) => changedSecretCiphertext(branchBase, snapshot),
      "The first independent offline edit did not reach Storage"
    );
    assertEncryptedSnapshot(afterBranchA, privateMarkers);

    await profileB.context.setOffline(false);
    await profileB.page.reload();
    const afterBranchB = await waitForRemote(
      client,
      resourceId,
      (snapshot) => changedSecretCiphertext(afterBranchA, snapshot),
      "The independent offline deletion did not merge into Storage"
    );
    expect(afterBranchB.resourceId).toBe(resourceId);
    assertEncryptedSnapshot(afterBranchB, privateMarkers);

    const restored = await createSignedInProfile(
      browser,
      passwordManagerOrigin,
      nodeOrigin,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    const restoredSnapshot = await waitForRemote(
      restored.client,
      resourceId,
      (snapshot) => snapshot.secrets.length >= 2,
      "A clean browser profile did not read the merged Resource"
    );
    assertEncryptedSnapshot(restoredSnapshot, privateMarkers);
    await verifyMergedVault(
      restored.page,
      vaultName,
      masterPassword,
      loginName,
      markers[2],
      noteName
    );

    expect(selectionRequests).toEqual([]);
    const finalPersistence = await persistenceFiles(syncNode.dataRoot);
    expect(finalPersistence.length).toBeGreaterThan(0);
    for (const file of finalPersistence) {
      for (const marker of privateMarkers) {
        expect(file.includes(Buffer.from(marker))).toBe(false);
      }
    }
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});

test("an open page syncs edits from an outage after the server returns", async ({
  page,
  syncNode,
}) => {
  const user = "outage-owner";
  const login = `login-${randomUUID()}`;
  const master = `master-${randomUUID()}`;
  const identity = captureStorageIdentity(page, nodeOrigin, []);
  await setUpInstallation(page, managementOrigin, syncNode.dataRoot, user, login);
  const { vaultName, loginName } = await createVaultAndRecords(
    page,
    passwordManagerOrigin,
    master,
    [`secret-${randomUUID()}`, `note-${randomUUID()}`]
  );
  await signInFromPasswordManager(page, passwordManagerOrigin, user, login);
  await unlockExistingVault(page, passwordManagerOrigin, vaultName, master);
  await linkLocalVault(page, passwordManagerOrigin);
  const status = (text: "Synced" | "Needs attention") =>
    page.getByRole("link", { name: `Sync status: ${text}`, exact: true });
  await expect(status("Synced")).toBeVisible({ timeout: 60_000 });
  const client = storageClient(page.context(), nodeOrigin, identity);
  const resource = await client.findSqlDatabaseByCreationKey("password-manager.vault");
  if (!resource) throw new Error("Expected the linked Resource");
  const remote = await waitForRemote(
    client,
    resource.id,
    (snapshot) => snapshot.secrets.length === 2,
    "Expected the linked vault history"
  );
  // A reload would start a new sync and hide one that stopped for good.
  await page.evaluate(() => Object.assign(window, { openedBeforeOutage: true }));

  await syncNode.stop();
  await editLoginPassword(page, passwordManagerOrigin, loginName, `offline-${randomUUID()}`);
  await page.getByRole("button", { name: "Lock vault", exact: true }).last().click();
  await unlockExistingVault(page, passwordManagerOrigin, vaultName, master);
  await expect(status("Needs attention")).toBeVisible({ timeout: 60_000 });
  await syncNode.start("ready");
  // The page gets no browser event. Its own retry or freshness check finds the server.
  await expect(status("Synced")).toBeVisible({ timeout: 150_000 });
  await waitForRemote(
    client,
    resource.id,
    (snapshot) => changedSecretCiphertext(remote, snapshot),
    "The edit made during the outage did not reach the server"
  );
  expect(await page.evaluate(() => "openedBeforeOutage" in window)).toBe(true);
});

test("one owned vault exchanges locked history over both direct sync and Storage", async ({
  browser,
  page: owner,
  syncNode,
}) => {
  const adminName = "dual-sync-owner";
  const adminPassword = `admin-${randomUUID()}`;
  const masterPassword = `master-${randomUUID()}`;
  const initialPassword = `initial-${randomUUID()}`;
  const directPassword = `direct-${randomUUID()}`;
  const cloudPassword = `cloud-${randomUUID()}`;
  const noteBody = `note-${randomUUID()}`;
  const contexts: BrowserContext[] = [];
  const selectionRequests: string[] = [];
  const identity = captureStorageIdentity(owner, nodeOrigin, selectionRequests);
  const storageSocket = `${nodeOrigin.replace(/^https/, "wss")}/storage/sync/ws`;
  let blockStorage = false;
  let blocked = 0;
  const routeStorage = (context: BrowserContext) =>
    context.routeWebSocket(storageSocket, (socket) => {
      if (blockStorage) {
        blocked++;
        void socket.close();
      } else socket.connectToServer();
    });

  try {
    await routeStorage(owner.context());
    await setUpInstallation(owner, managementOrigin, syncNode.dataRoot, adminName, adminPassword);
    const { vaultName, loginName, loginUsername, noteName } = await createVaultAndRecords(
      owner,
      passwordManagerOrigin,
      masterPassword,
      [initialPassword, noteBody]
    );
    await signInFromPasswordManager(owner, passwordManagerOrigin, adminName, adminPassword);
    await unlockExistingVault(owner, passwordManagerOrigin, vaultName, masterPassword);
    await linkLocalVault(owner, passwordManagerOrigin);
    await expect.poll(() => identity.subjectToken).toBeTruthy();
    const client = storageClient(owner.context(), nodeOrigin, identity);
    let resourceId: string | undefined;
    await expect
      .poll(
        async () => {
          try {
            resourceId = (await client.findSqlDatabaseByCreationKey("password-manager.vault"))?.id;
            return resourceId;
          } catch (cause) {
            if (cause instanceof DatabaseOperationError && cause.status === 503) return;
            throw cause;
          }
        },
        { timeout: 30_000 }
      )
      .toBeTruthy();
    if (!resourceId) throw new Error("Storage returned no vault Resource");
    const initial = await waitForRemote(
      client,
      resourceId,
      (snapshot) => snapshot.secrets.length === 2,
      "Storage did not receive the owned vault"
    );
    const peer = await createSignedInProfile(
      browser,
      passwordManagerOrigin,
      nodeOrigin,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    await unlockExistingVault(peer.page, passwordManagerOrigin, vaultName, masterPassword);
    await verifyLoginPassword(peer.page, loginName, initialPassword);
    await peer.page.getByRole("button", { name: "Close details", exact: true }).click();

    await owner.goto(`${passwordManagerOrigin}/settings`);
    await peer.page.goto(`${passwordManagerOrigin}/settings`);
    await owner.getByRole("button", { name: "Add a device" }).click();
    const invitation = owner.getByLabel("Invitation link");
    await expect(invitation).toBeVisible();
    await peer.page.goto(await invitation.inputValue());
    await owner.getByRole("button", { name: "Confirm device", exact: true }).click();
    const directComplete = peer.page.getByText("Direct sync complete", { exact: true });
    await expect(directComplete).toBeVisible({ timeout: 45_000 });

    await routeStorage(peer.context);
    blockStorage = true;
    await peer.page.goto("about:blank");
    await owner.goto(passwordManagerOrigin);
    await unlockExistingVault(owner, passwordManagerOrigin, vaultName, masterPassword);
    await editLoginPassword(owner, passwordManagerOrigin, loginName, directPassword);
    await expect.poll(() => blocked).toBeGreaterThan(0);

    // Start a fresh direct exchange with the receiver still locked.
    await peer.page.goto(`${passwordManagerOrigin}/settings`);
    await expect(peer.page.getByRole("link", { name: "Back to vault selector" })).toBeVisible();
    await expect(directComplete).toBeVisible({ timeout: 45_000 });
    expect(snapshotFingerprint(await readRemote(client, resourceId))).toBe(
      snapshotFingerprint(initial)
    );
    await peer.page.goto(passwordManagerOrigin);
    await unlockExistingVault(peer.page, passwordManagerOrigin, vaultName, masterPassword);
    await verifyLoginPassword(peer.page, loginName, directPassword);
    await expect(peer.page.getByRole("button", { name: loginName, exact: true })).toHaveCount(1);

    await peer.page.getByRole("button", { name: "Close details", exact: true }).click();
    await moveItemToTrash(peer.page, noteName);

    // Deliver overlapping history from the paired replicas to the original Resource.
    blockStorage = false;
    await Promise.all(
      [owner, peer.page].map((page) => page.evaluate(() => dispatchEvent(new Event("online"))))
    );
    const originalRows = new Map(
      initial.secrets.map((row) => [text(row, "id"), text(row, "ciphertext")])
    );
    const uploaded = await waitForRemote(
      client,
      resourceId,
      (snapshot) =>
        snapshot.secrets.length === originalRows.size &&
        snapshot.secrets.every((row) => {
          const prior = originalRows.get(text(row, "id"));
          return prior !== undefined && prior !== text(row, "ciphertext");
        }),
      "Storage did not receive history after reconnect"
    );
    assertEncryptedSnapshot(uploaded, [
      masterPassword,
      initialPassword,
      directPassword,
      loginName,
      loginUsername,
      noteName,
      noteBody,
    ]);
    expect(uploaded.secrets).toHaveLength(2);
    const serverOnly = await createSignedInProfile(
      browser,
      passwordManagerOrigin,
      nodeOrigin,
      adminName,
      adminPassword,
      selectionRequests,
      contexts
    );
    await verifyMergedVault(
      serverOnly.page,
      vaultName,
      masterPassword,
      loginName,
      directPassword,
      noteName
    );

    await peer.context.close();
    await serverOnly.page.goto(passwordManagerOrigin);
    await unlockExistingVault(serverOnly.page, passwordManagerOrigin, vaultName, masterPassword);
    await editLoginPassword(serverOnly.page, passwordManagerOrigin, loginName, cloudPassword);
    await waitForRemote(
      client,
      resourceId,
      (snapshot) => changedSecretCiphertext(uploaded, snapshot),
      "Storage did not receive the server-only edit"
    );
    await owner.goto(`${passwordManagerOrigin}/settings`);
    await expect(
      owner.getByRole("link", { name: "Sync status: Synced 1 approved device", exact: true })
    ).toBeVisible();
    await owner.getByRole("link", { name: "Back to vault selector" }).click();
    await unlockExistingVault(owner, passwordManagerOrigin, vaultName, masterPassword);
    await verifyLoginPassword(owner, loginName, cloudPassword);
    await expect(owner.getByRole("button", { name: loginName, exact: true })).toHaveCount(1);
    expect(
      (await client.listDatabases())
        .filter(({ name }) => name === "password-manager.vault")
        .map(({ id }) => id)
    ).toEqual([resourceId]);
  } finally {
    await Promise.all(contexts.map((context) => context.close()));
  }
});

test("owned vaults require explicit linking and restore under one account unlock", async ({
  browser,
  page,
  syncNode,
}) => {
  const user = "account-vault-owner";
  const login = `login-${randomUUID()}`;
  const master = `master-${randomUUID()}`;
  const secret = `secret-${randomUUID()}`;
  const note = `note-${randomUUID()}`;
  const otherLogin = `other-${randomUUID()}`;
  const newMaster = `new-master-${randomUUID()}`;
  const wire: Buffer[] = [];
  page.on("request", (request) => {
    if (request.url().startsWith(nodeOrigin)) {
      const body = request.postDataBuffer();
      if (body) wire.push(body);
    }
  });
  page.on("websocket", (socket) => {
    if (socket.url().startsWith(nodeOrigin.replace(/^https/, "wss"))) {
      socket.on("framesent", ({ payload }) => wire.push(Buffer.from(payload)));
    }
  });
  const contexts: BrowserContext[] = [];
  const identity = captureStorageIdentity(page, nodeOrigin, []);
  try {
    await setUpInstallation(page, managementOrigin, syncNode.dataRoot, user, login);
    await createUser(page, managementOrigin, "Second user", "second-user@example.test", otherLogin);
    const { vaultName, loginName } = await createVaultAndRecords(
      page,
      passwordManagerOrigin,
      master,
      [secret, note]
    );
    await signInFromPasswordManager(page, passwordManagerOrigin, user, login);
    await expect.poll(() => identity.subjectToken).toBeTruthy();
    const client = storageClient(page.context(), nodeOrigin, identity);
    const currentSubject = async () => {
      if (!identity.subjectToken) throw new Error("Expected a signed-in User token");
      const response = await page.request.get(`${nodeOrigin}/idp/userinfo`, {
        headers: { Authorization: `Bearer ${identity.subjectToken}` },
      });
      expect(response.ok()).toBe(true);
      return (await response.json()).sub as string;
    };
    const firstSubject = await currentSubject();
    await expect(page.getByRole("status", { name: "Account vaults ready" })).toBeVisible();
    expect(await client.listDatabases()).toEqual([]);
    await unlockExistingVault(page, passwordManagerOrigin, vaultName, master);
    await verifyLoginPassword(page, loginName, secret);
    await page.getByRole("button", { name: "Close details", exact: true }).click();
    const localOnly = page.getByText("This vault is only on this device");
    await expect(localOnly).toBeVisible();
    await linkLocalVault(page, passwordManagerOrigin);
    await expect(page.getByRole("button", { name: loginName, exact: true })).toBeVisible();
    await expect(localOnly).toHaveCount(0);
    let primary: Awaited<ReturnType<typeof client.findSqlDatabaseByCreationKey>>;
    await expect
      .poll(async () => {
        try {
          primary = await client.findSqlDatabaseByCreationKey("password-manager.vault");
          return primary?.id;
        } catch (cause) {
          if (cause instanceof DatabaseOperationError && cause.status === 503) return;
          throw cause;
        }
      })
      .toBeTruthy();
    await page.getByRole("button", { name: "Switch vault" }).click();
    await createNamedVault(page, "Second account vault", "account");
    await expect(page).toHaveURL(`${passwordManagerOrigin}/vault`);
    await page.getByRole("button", { name: "Switch vault" }).click();
    await createNamedVault(page, "Local-only vault");
    await expect(page).toHaveURL(`${passwordManagerOrigin}/vault`);

    await page.getByRole("button", { name: "Lock vault", exact: true }).last().click();
    await expect(page.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
    await expect(
      page.getByRole("button", {
        name: /^(Local-only vault|Second account vault|Create new vault|Create account vault)$/,
      })
    ).toHaveCount(0);
    await unlockProfile(page, master);
    await page.getByRole("button", { name: "Local-only vault", exact: true }).click();
    await expect(page).toHaveURL(`${passwordManagerOrigin}/vault`);
    await page.getByRole("button", { name: "Switch vault" }).click();
    await page.getByRole("button", { name: "Second account vault", exact: true }).click();
    await expect(page).toHaveURL(`${passwordManagerOrigin}/vault`);
    await expect(page.getByLabel("Master password", { exact: true })).toHaveCount(0);
    await expect
      .poll(async () => {
        try {
          return (await client.listDatabases()).length;
        } catch (cause) {
          if (cause instanceof DatabaseOperationError && cause.status === 503) return;
          throw cause;
        }
      })
      .toBe(3);
    if (!primary) throw new Error("Expected the linked Resource");
    const before = await waitForRemote(
      client,
      primary.id,
      (snapshot) => snapshot.secrets.length === 2,
      "Expected the linked vault history"
    );
    expect(before.vaults.map((row) => text(row, "name"))).toEqual([vaultName]);
    assertEncryptedSnapshot(before, [master, secret, note, loginName]);

    await page.getByRole("link", { name: "Settings", exact: true }).click();
    await page.getByRole("link", { name: "Security", exact: true }).click();
    await page.getByLabel("Current master password", { exact: true }).fill(master);
    await page.getByLabel("New master password", { exact: true }).fill(newMaster);
    await page.getByLabel("Confirm new master password", { exact: true }).fill(newMaster);
    await page.getByRole("button", { name: "Change master password", exact: true }).click();
    await expect(page.getByText("Master password changed.", { exact: true })).toBeVisible();
    await expect(
      page.getByRole("link", { name: "Sync status: Synced", exact: true })
    ).toBeVisible();
    expect(snapshotFingerprint(await readRemote(client, primary.id))).toBe(
      snapshotFingerprint(before)
    );
    for (const marker of [master, newMaster, secret, note, loginName]) {
      expect(wire.some((frame) => frame.includes(marker))).toBe(false);
    }

    const cleanContext = await browser.newContext({ ignoreHTTPSErrors: true });
    contexts.push(cleanContext);
    const cleanPage = await cleanContext.newPage();
    const socketUrl = `${nodeOrigin.replace(/^https/, "wss")}/storage/sync/ws`;
    await cleanContext.routeWebSocket(socketUrl, (socket) => void socket.close());
    await cleanPage.goto(passwordManagerOrigin);
    await expect(cleanPage.getByRole("heading", { name: "Create master password" })).toBeVisible();
    await signInFromPasswordManager(cleanPage, passwordManagerOrigin, user, login);
    await expect(
      cleanPage.getByRole("button", { name: "Create account vault", exact: true })
    ).toHaveCount(0);
    await expect(cleanPage.getByRole("button", { name: "Retry account restore" })).toBeVisible({
      timeout: 60_000,
    });
    expect(await client.listDatabases()).toHaveLength(3);
    await cleanContext.unrouteAll();
    await cleanContext.routeWebSocket(socketUrl, (socket) => socket.connectToServer());
    await cleanPage.getByRole("button", { name: "Retry account restore" }).click();
    await expect(cleanPage.getByRole("status", { name: "Account vaults ready" })).toBeVisible({
      timeout: 60_000,
    });
    await unlockProfile(cleanPage, master);
    await expect(
      cleanPage.getByLabel("Master password", { exact: true })
    ).toHaveAccessibleDescription(/^Wrong master password\./);
    await unlockExistingVault(cleanPage, passwordManagerOrigin, vaultName, newMaster);
    await verifyLoginPassword(cleanPage, loginName, secret);
    await cleanPage.getByRole("button", { name: "Switch vault" }).click();
    await cleanPage.getByRole("button", { name: "Second account vault", exact: true }).click();
    await expect(cleanPage).toHaveURL(`${passwordManagerOrigin}/vault`);

    const conflictContext = await browser.newContext({ ignoreHTTPSErrors: true });
    contexts.push(conflictContext);
    const conflictPage = await conflictContext.newPage();
    const differentMaster = `different-master-${randomUUID()}`;
    await conflictPage.goto(passwordManagerOrigin);
    await setUpMasterPassword(conflictPage, differentMaster);
    await createNamedVault(conflictPage, "Conflict profile vault");
    await expect(conflictPage).toHaveURL(`${passwordManagerOrigin}/vault`);
    await signInFromPasswordManager(conflictPage, passwordManagerOrigin, user, login);
    await unlockProfile(conflictPage, differentMaster);
    await expect(
      conflictPage.getByRole("alert").filter({
        hasText:
          "This account uses a different master password. Change this profile’s master password to match, or use a clean browser profile.",
      })
    ).toBeVisible();
    await expect(conflictPage.getByRole("button", { name: vaultName, exact: true })).toHaveCount(0);
    await expect(conflictPage.getByRole("heading", { name: "Your vaults" })).toBeVisible();
    await conflictPage.getByRole("button", { name: "Conflict profile vault", exact: true }).click();
    await expect(conflictPage).toHaveURL(`${passwordManagerOrigin}/vault`);

    // One local vault stays closed while account restore can add more vaults.
    const restoringContext = await browser.newContext({ ignoreHTTPSErrors: true });
    contexts.push(restoringContext);
    const restoringPage = await restoringContext.newPage();
    await restoringContext.routeWebSocket(socketUrl, (socket) => void socket.close());
    await restoringPage.goto(passwordManagerOrigin);
    await setUpMasterPassword(restoringPage, newMaster);
    await createNamedVault(restoringPage, "Restoring profile vault");
    await expect(restoringPage).toHaveURL(`${passwordManagerOrigin}/vault`);
    await signInFromPasswordManager(restoringPage, passwordManagerOrigin, user, login);
    await unlockProfile(restoringPage, newMaster);
    const retryRestore = restoringPage.getByRole("button", { name: "Retry account restore" });
    await expect(retryRestore).toBeVisible({ timeout: 60_000 });
    const localVault = restoringPage.getByRole("button", {
      name: "Restoring profile vault",
      exact: true,
    });
    await expect(localVault).toBeEnabled();
    await restoringContext.unrouteAll();
    await restoringContext.routeWebSocket(socketUrl, (socket) => socket.connectToServer());
    await retryRestore.click();
    await expect(restoringPage.getByRole("button", { name: vaultName, exact: true })).toBeVisible({
      timeout: 60_000,
    });
    await expect(
      restoringPage.getByRole("button", { name: "Second account vault", exact: true })
    ).toBeVisible({ timeout: 60_000 });
    await expect(localVault).toBeEnabled();
    expect(await client.listDatabases()).toHaveLength(3);

    const nodeRequests = (url: URL) => url.origin === nodeOrigin;
    await cleanContext.route(nodeRequests, (route) => route.abort());
    await cleanPage.goto(passwordManagerOrigin);
    await unlockExistingVault(cleanPage, passwordManagerOrigin, vaultName, newMaster);
    await verifyLoginPassword(cleanPage, loginName, secret);
    await cleanContext.unroute(nodeRequests);
    await cleanPage.getByRole("button", { name: "Close details", exact: true }).click();
    await page.getByRole("link", { name: "Sync and devices", exact: true }).click();
    await page.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(page.getByRole("link", { name: "Back to vault selector" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Sign in to sync" })).toBeEnabled();
    // Management hosts the consent UI and keeps its own login on a separate origin.
    await page.goto(managementOrigin);
    await page
      .getByRole("button", { name: "Sign out", exact: true })
      .filter({ visible: true })
      .first()
      .click();
    await expect(page).toHaveURL(`${managementOrigin}/signin`);
    await signInFromPasswordManager(
      page,
      passwordManagerOrigin,
      "second-user@example.test",
      otherLogin
    );
    await expect(page.getByRole("status", { name: "Account vaults ready" })).toBeVisible();
    expect(await currentSubject()).not.toBe(firstSubject);
    await unlockProfile(page, newMaster);
    // The vaults of the first account stay hidden, so the local vault is the only one.
    await expect(page).toHaveURL(`${passwordManagerOrigin}/vault`, { timeout: 60_000 });
    await page.getByRole("button", { name: "Switch vault" }).click();
    await expect(page.getByRole("heading", { name: "Your vaults" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Local-only vault", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: vaultName, exact: true })).toHaveCount(0);
    await expect(
      page.getByRole("button", { name: "Second account vault", exact: true })
    ).toHaveCount(0);
  } finally {
    await Promise.all(contexts.map((context) => context.close()));
  }
});
