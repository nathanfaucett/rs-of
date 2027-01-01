import { randomUUID } from "node:crypto";
import { expect } from "@playwright/test";
import {
  captureStorageIdentity,
  changedSecretCiphertext,
  createVaultAndRecords,
  editLoginPassword,
  linkLocalVault,
  signInFromPasswordManager,
  storageClient,
  unlockExistingVault,
  waitForRemote,
} from "./real-backend.js";
import { separateUser, test } from "./separate-services.js";
import { nodeOrigin, passwordManagerOrigin } from "./sync-test-config.js";

test("an open page syncs again after each part of a separate deployment was down", async ({
  page,
  services,
}) => {
  const master = `master-${randomUUID()}`;
  const identity = captureStorageIdentity(page, nodeOrigin, []);
  const { vaultName, loginName } = await createVaultAndRecords(
    page,
    passwordManagerOrigin,
    master,
    [`secret-${randomUUID()}`, `note-${randomUUID()}`]
  );
  await signInFromPasswordManager(
    page,
    passwordManagerOrigin,
    separateUser.name,
    separateUser.password
  );
  await unlockExistingVault(page, passwordManagerOrigin, vaultName, master);
  await linkLocalVault(page, passwordManagerOrigin);
  const status = (value: "error" | "synced") =>
    page.locator(`[data-channel="Cloud sync"][data-status="${value}"]`).first();
  await expect(status("synced")).toBeVisible({ timeout: 60_000 });
  const client = storageClient(page.context(), nodeOrigin, identity);
  const resource = await client.findSqlDatabaseByCreationKey("password-manager.vault");
  if (!resource) throw new Error("Expected the linked Resource");
  let remote = await waitForRemote(
    client,
    resource.id,
    (snapshot) => snapshot.secrets.length === 2,
    "Expected the linked vault history"
  );
  // A reload would start a new sync and hide one that stopped for good.
  await page.evaluate(() => Object.assign(window, { openedBeforeOutage: true }));

  for (const name of ["idp", "storage", "node"] as const) {
    await services.stop(name);
    await editLoginPassword(page, passwordManagerOrigin, loginName, `offline-${randomUUID()}`);
    await expect(status("error")).toBeVisible({ timeout: 60_000 });
    await services.start(name);
    // The page gets no browser event. Its own retry or freshness check finds the service.
    await expect(status("synced")).toBeVisible({ timeout: 150_000 });
    const before = remote;
    remote = await waitForRemote(
      client,
      resource.id,
      (snapshot) => changedSecretCiphertext(before, snapshot),
      `The edit made while ${name} was down did not reach the Node`
    );
  }
  expect(await page.evaluate(() => "openedBeforeOutage" in window)).toBe(true);
});
