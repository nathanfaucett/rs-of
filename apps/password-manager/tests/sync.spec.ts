import { createHash, randomUUID } from "node:crypto";
import { DatabaseOperationError } from "@ofsdk/storage-client";
import type { BrowserContext, Page } from "@playwright/test";
import { expect } from "@playwright/test";
import {
  assertEnvelope,
  captureStorageIdentity,
  changedSecretCiphertext,
  createSignedInProfile,
  createVaultAndRecords,
  editLoginPassword,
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
  // Every protected vault key row is one opaque RSA-2048 block: the server keeps no vault key.
  expect(snapshot.protectedKeys).toHaveLength(1);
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
  const item = page.getByRole("button", { name: itemName, exact: true });
  const row = page.getByRole("listitem").filter({ has: item });
  await row.getByRole("button", { name: `Move to Trash: ${itemName}`, exact: true }).click();
  await page.getByRole("button", { name: "Confirm delete", exact: true }).click();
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

    await expect.poll(() => storageIdentity.subjectToken, { timeout: 30_000 }).toBeTruthy();
    let client = storageClient(page.context(), nodeOrigin, storageIdentity);
    let resourceId: string | undefined;
    await expect
      .poll(
        async () => {
          try {
            resourceId = (await client.findSqlDatabaseByCreationKey("password-manager"))?.id;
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
    await unlockExistingVault(page, passwordManagerOrigin, vaultName, masterPassword);
    await expect(
      page.getByRole("status", { name: "Cloud backup: Synced", exact: true }).first()
    ).toBeVisible({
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
      page.getByRole("status", { name: "Cloud backup: Synced", exact: true }).first()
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
        .filter((resource) => resource.name === "password-manager")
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
      contexts
    );

    await unlockExistingVault(profileB.page, passwordManagerOrigin, vaultName, masterPassword);
    await verifyLoginPassword(profileB.page, loginName, markers[4]);
    await verifySecureNote(profileB.page, noteName, markers[1]);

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
    await expect.poll(() => identity.subjectToken).toBeTruthy();
    const client = storageClient(owner.context(), nodeOrigin, identity);
    let resourceId: string | undefined;
    await expect
      .poll(
        async () => {
          resourceId = (await client.findSqlDatabaseByCreationKey("password-manager"))?.id;
          return resourceId;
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
      owner.getByRole("status", { name: "Cloud backup: Synced", exact: true }).first()
    ).toBeVisible();
    await owner.getByRole("link", { name: "Back to vault selector" }).click();
    await unlockExistingVault(owner, passwordManagerOrigin, vaultName, masterPassword);
    await verifyLoginPassword(owner, loginName, cloudPassword);
    await expect(owner.getByRole("button", { name: loginName, exact: true })).toHaveCount(1);
    expect(
      (await client.listDatabases())
        .filter(({ name }) => name === "password-manager")
        .map(({ id }) => id)
    ).toEqual([resourceId]);
  } finally {
    await Promise.all(contexts.map((context) => context.close()));
  }
});
