import { randomUUID } from "node:crypto";
import { DatabaseOperationError } from "@ofsdk/storage-client";
import { expect, type Page, test } from "@playwright/test";
import { type ExtensionLaunch, launchExtension } from "./extension-harness.js";
import {
  assertEnvelope,
  captureStorageIdentity,
  changedSecretCiphertext,
  completeAuthorization,
  createVaultAndRecords,
  editLoginPassword,
  linkLocalVault,
  persistenceFiles,
  readRemote,
  setUpInstallation,
  snapshotFingerprint,
  storageClient,
  text,
  unlockExistingVault,
  verifyLoginPassword,
  verifySecureNote,
  waitForRemote,
} from "./real-backend.js";
import { dataRoot, managementOrigin, nodeOrigin } from "./sync-test-config.js";

const settings = (page: Page) =>
  page.getByRole("link", { name: /^(Settings|Sync and device settings)$/ });

test("unpacked Chromium uploads, restores, and merges encrypted vault history with a real Node", async ({
  page,
}, info) => {
  const user = "extension-owner";
  const password = `node-password-${randomUUID()}`;
  const master = `vault-master-${randomUUID()}`;
  const markers = [randomUUID(), randomUUID(), randomUUID(), randomUUID(), randomUUID()] as const;
  await setUpInstallation(page, managementOrigin, dataRoot, user, password);
  const contexts: ExtensionLaunch[] = [];
  async function launch(profile: string) {
    const extension = await launchExtension(info.outputPath(profile), { ignoreHTTPSErrors: true });
    contexts.push(extension);
    extension.context.setDefaultTimeout(30_000);
    extension.context.setDefaultNavigationTimeout(60_000);
    return extension;
  }
  async function signin({ popup, context, extensionId }: ExtensionLaunch) {
    await settings(popup).click();
    await popup.getByLabel("Sync Server URL").fill(nodeOrigin);
    await popup.getByRole("button", { name: "Save Sync Server URL" }).click();
    await expect(popup.getByText("Sync Server URL saved.")).toBeVisible();
    const [tab] = await Promise.all([
      context.waitForEvent("page", { timeout: 30_000 }),
      popup.getByRole("button", { name: "Sign in to sync" }).click(),
    ]);
    await tab.waitForURL((url) => url.protocol === "https:");
    await completeAuthorization(tab, `chrome-extension://${extensionId}`, user, password);
    await expect(tab.getByRole("status")).toHaveText("Signed in. You can close this tab.");
    await tab.close();
    await expect(popup.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
  }

  try {
    const first = await launch("first");
    const firstHome = first.popup.url();
    const identity = captureStorageIdentity(first.context, nodeOrigin, []);
    const { vaultName, loginName, noteName } = await createVaultAndRecords(
      first.popup,
      firstHome,
      master,
      [markers[0], markers[1]]
    );
    await signin(first);
    await first.popup.goto(firstHome);
    await unlockExistingVault(first.popup, firstHome, vaultName, master);
    await linkLocalVault(first.popup, `chrome-extension://${first.extensionId}`);
    await expect.poll(() => identity.subjectToken, { timeout: 60_000 }).toBeTruthy();
    const client = storageClient(first.context, nodeOrigin, identity);
    const resource = async () => {
      try {
        return await client.findSqlDatabaseByCreationKey("password-manager.vault");
      } catch (cause) {
        if (!(cause instanceof DatabaseOperationError) || cause.status !== 503) throw cause;
        return undefined;
      }
    };
    await expect.poll(async () => (await resource())?.id, { timeout: 60_000 }).toBeTruthy();
    const id = (await resource())?.id;
    if (!id) throw new Error("No vault Resource ID");
    const uploaded = await waitForRemote(
      client,
      id,
      (snapshot) => snapshot.secrets.length === 2,
      "Storage did not expose the extension vault"
    );
    for (const row of uploaded.secrets) assertEnvelope(text(row, "ciphertext"), text(row, "nonce"));

    await first.popup
      .getByRole("complementary")
      .getByRole("button", { name: "Lock vault" })
      .click();
    const second = await launch("restored");
    const secondHome = second.popup.url();
    await signin(second);
    await expect(second.popup.getByText("Storage sync: synced")).toBeVisible({ timeout: 60_000 });
    await second.popup.goto(secondHome);
    await unlockExistingVault(second.popup, secondHome, vaultName, master);
    await verifyLoginPassword(second.popup, loginName, markers[0]);
    await second.popup.getByRole("button", { name: "Close details", exact: true }).click();

    await second.context.setOffline(true);
    await editLoginPassword(second.popup, secondHome, loginName, markers[2]);
    expect(snapshotFingerprint(await readRemote(client, id))).toBe(snapshotFingerprint(uploaded));
    const concurrentNote = `Parallel note ${randomUUID()}`;
    await first.popup.goto(firstHome);
    await unlockExistingVault(first.popup, firstHome, vaultName, master);
    await first.popup.getByRole("button", { name: "New item" }).click();
    await first.popup.getByRole("menuitem", { name: "New secure note" }).click();
    await first.popup.getByLabel("Name", { exact: true }).fill(concurrentNote);
    await first.popup.getByLabel("Notes", { exact: true }).fill(markers[4]);
    await first.popup.getByRole("button", { name: "Create item", exact: true }).click();
    const concurrent = await waitForRemote(
      client,
      id,
      (snapshot) => snapshot.secrets.length === 3,
      "The independent note did not reach Storage"
    );
    await second.context.setOffline(false);
    await settings(second.popup).click();
    await waitForRemote(
      client,
      id,
      (snapshot) => snapshot.secrets.length === 3 && changedSecretCiphertext(concurrent, snapshot),
      "The offline extension edit did not merge"
    );
    await expect(second.popup.getByText("Storage sync: synced")).toBeVisible();
    await second.popup.getByRole("link", { name: "Vault", exact: true }).click();
    await verifySecureNote(second.popup, concurrentNote, markers[4]);

    await second.context.close();
    const reopened = await launch("restored");
    const reopenedIdentity = captureStorageIdentity(reopened.context, nodeOrigin, []);
    await settings(reopened.popup).click();
    await expect(
      reopened.popup.getByRole("button", { name: "Sign out", exact: true })
    ).toBeVisible();
    await reopened.popup.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(reopened.popup.getByRole("button", { name: "Sign in to sync" })).toBeVisible();
    const exchangesAfterSignOut = reopenedIdentity.exchangeCount;
    await reopened.popup.goto(secondHome);
    await unlockExistingVault(reopened.popup, secondHome, vaultName, master);
    const synchronized = await readRemote(client, id);
    await editLoginPassword(reopened.popup, secondHome, loginName, markers[3]);
    await reopened.popup.waitForTimeout(1_500);
    expect(reopenedIdentity.exchangeCount).toBe(exchangesAfterSignOut);
    expect(snapshotFingerprint(await readRemote(client, id))).toBe(
      snapshotFingerprint(synchronized)
    );
    const files = await persistenceFiles(dataRoot);
    expect(files.length).toBeGreaterThan(0);
    for (const marker of [...markers, master, loginName, noteName, concurrentNote]) {
      expect(JSON.stringify(synchronized)).not.toContain(marker);
      for (const file of files) expect(file.includes(Buffer.from(marker))).toBe(false);
    }
  } finally {
    await Promise.all(contexts.map(({ context }) => context.close()));
  }
});
