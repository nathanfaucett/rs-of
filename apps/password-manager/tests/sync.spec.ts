import { createHash, randomUUID } from "node:crypto";
import { DatabaseOperationError, type StorageClient } from "@ofsdk/storage-client";
import type { BrowserContext, Page } from "@playwright/test";
import { expect, test } from "@playwright/test";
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
} from "./real-backend.js";
import {
  dataRoot,
  managementOrigin,
  nodeOrigin,
  passwordManagerOrigin,
} from "./sync-test-config.js";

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

async function waitForRemote(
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
  const storageIdentity = captureStorageIdentity(page, nodeOrigin, selectionRequests);
  const contexts: BrowserContext[] = [];

  try {
    await setUpInstallation(page, managementOrigin, dataRoot, adminName, adminPassword);
    const { vaultName, loginName, noteName } = await createVaultAndRecords(
      page,
      passwordManagerOrigin,
      masterPassword,
      [markers[0], markers[1]]
    );
    const persistenceBeforeSync = persistenceFingerprint(await persistenceFiles(dataRoot));
    await signInFromPasswordManager(page, passwordManagerOrigin, adminName, adminPassword);

    await expect.poll(() => storageIdentity.subjectToken, { timeout: 30_000 }).toBeTruthy();
    const client = storageClient(page.context(), nodeOrigin, storageIdentity);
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
    await expect(
      page.getByRole("status", { name: "Cloud backup: Synced", exact: true }).first()
    ).toBeVisible({
      timeout: 30_000,
    });

    expect(firstUpload.vaults.map((row) => text(row, "name"))).toEqual([vaultName]);
    const privateMarkers = [...markers, masterPassword, loginName, noteName];
    assertEncryptedSnapshot(firstUpload, privateMarkers);

    const firstPersistence = await persistenceFiles(dataRoot);
    expect(firstPersistence.length).toBeGreaterThan(0);
    expect(persistenceFingerprint(firstPersistence)).not.toBe(persistenceBeforeSync);
    for (const file of firstPersistence) {
      for (const marker of [markers[0], markers[1], masterPassword, loginName, noteName]) {
        expect(file.includes(Buffer.from(marker))).toBe(false);
      }
    }

    await unlockExistingVault(page, passwordManagerOrigin, vaultName, masterPassword);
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

    await page.goto(passwordManagerOrigin);
    await expect(page.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Sign out", exact: true }).click();
    await page.goto(`${passwordManagerOrigin}/settings`);
    await expect(page.getByRole("link", { name: "Sign in to sync" })).toBeVisible();
    const exchangesAfterSignOut = storageIdentity.exchangeCount;
    await page.waitForTimeout(1500);
    expect(storageIdentity.exchangeCount).toBe(exchangesAfterSignOut);

    const beforeSignedOutEdit = await readRemote(client, resourceId);
    await unlockExistingVault(page, passwordManagerOrigin, vaultName, masterPassword);
    await editLoginPassword(page, passwordManagerOrigin, loginName, markers[3]);
    await page.waitForTimeout(1500);
    const afterSignedOutEdit = await readRemote(client, resourceId);
    expect(snapshotFingerprint(afterSignedOutEdit)).toBe(snapshotFingerprint(beforeSignedOutEdit));
    expect(storageIdentity.exchangeCount).toBe(exchangesAfterSignOut);

    await signInFromPasswordManager(page, passwordManagerOrigin, adminName, adminPassword);
    await expect
      .poll(() => storageIdentity.exchangeCount, { timeout: 30_000 })
      .toBeGreaterThan(exchangesAfterSignOut);
    const signedInAgain = await waitForRemote(
      client,
      resourceId,
      (snapshot) => changedSecretCiphertext(afterSignedOutEdit, snapshot),
      "The signed-out local edit did not synchronize after sign-in"
    );
    expect(signedInAgain.resourceId).toBe(resourceId);
    assertEncryptedSnapshot(signedInAgain, privateMarkers);

    const resources = await client.listSqlDatabases();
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
    await verifyLoginPassword(profileA.page, loginName, markers[3]);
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
    await verifyLoginPassword(profileB.page, loginName, markers[3]);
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
