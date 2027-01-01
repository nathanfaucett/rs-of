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
  const status = (text: "Synced" | "Needs attention") =>
    page.getByRole("link", { name: `Sync status: ${text}`, exact: true });
  await expect(status("Synced")).toBeVisible({ timeout: 60_000 });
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

  const edit = () =>
    editLoginPassword(page, passwordManagerOrigin, loginName, `offline-${randomUUID()}`);
  const before = async (name: "idp" | "storage" | "node") => {
    await services.stop(name);
    await edit();
  };
  const outages = [
    {
      // Each retry fails at once, so the page uses them all before Storage returns. This is the
      // first outage, because settling an earlier one can make the next check find a change.
      name: "storage",
      begin: async () => {
        await before("storage");
        await expect(status("Needs attention")).toBeVisible({ timeout: 60_000 });
        await page.waitForTimeout(90_000);
      },
    },
    { name: "idp", begin: () => before("idp") },
    {
      // Storage checks the User again while a session is open. An outage is not a denial.
      name: "idp",
      begin: () => Promise.all([services.stopDuringSync("idp"), edit()]),
    },
    { name: "node", begin: () => before("node") },
  ] as const;
  for (const [index, { name, begin }] of outages.entries()) {
    await begin();
    await expect(status("Needs attention")).toBeVisible({ timeout: 60_000 });
    await services.start(name);
    // The page gets no browser event. Its own retry or freshness check finds the service.
    await expect(status("Synced"), `sync after outage ${index} (${name})`).toBeVisible({
      timeout: 150_000,
    });
    const last = remote;
    remote = await waitForRemote(
      client,
      resource.id,
      (snapshot) => changedSecretCiphertext(last, snapshot),
      `The edit of outage ${index} (${name}) did not reach the Node`
    );
  }
  expect(await page.evaluate(() => "openedBeforeOutage" in window)).toBe(true);
});
