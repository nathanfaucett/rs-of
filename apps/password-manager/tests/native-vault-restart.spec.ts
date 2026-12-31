import { randomUUID } from "node:crypto";
import { expect } from "@playwright/test";
import {
  openReceivingProfile,
  publishFromReceiver,
  pullNativeSecretEnvelopes,
  setUpNativeVault,
} from "./native-vault-setup.js";
import {
  changedSecretCiphertext,
  editLoginPassword,
  type readRemote,
  signInFromPasswordManager,
  unlockExistingVault,
  verifyLoginPassword,
  verifySecureNote,
  waitForRemote,
} from "./real-backend.js";
import { test } from "./sync-node.js";
import { nodeOrigin, passwordManagerOrigin } from "./sync-test-config.js";

test("selected native vault converges after independent edits and a cold restart", async ({
  browser,
  page,
  request,
  syncNode,
  joinedNode,
}) => {
  const vault = await setUpNativeVault(page, request, syncNode, joinedNode);
  const { context, receiver, sourceAttempts } = await openReceivingProfile(
    browser,
    vault.username,
    vault.password
  );
  const open = (target: typeof page) =>
    unlockExistingVault(target, passwordManagerOrigin, vault.vaultName, vault.master);
  const aEdit = `A-password-${randomUUID()}`;
  const syncToken = await vault.storage.getStorageToken("storage:sync", ["read"]);
  let base: Awaited<ReturnType<typeof readRemote>>;
  let aSnapshot: Awaited<ReturnType<typeof readRemote>>;
  const verifyNoteInTrash = async (target: typeof page) => {
    await expect(target.getByRole("button", { name: vault.noteName, exact: true })).toHaveCount(0);
    await target.getByRole("link", { name: "Trash", exact: true }).click();
    await expect(target.getByRole("listitem").filter({ hasText: vault.noteName })).toBeVisible();
  };
  try {
    await open(receiver);
    await verifyLoginPassword(receiver, vault.loginName, vault.loginSecret);
    await verifySecureNote(receiver, vault.noteName, vault.noteSecret);
    const synced = receiver.getByLabel("Cloud sync: Synced", { exact: true });
    await expect(synced).toBeVisible();
    base = await publishFromReceiver(vault, receiver);
    await expect(synced).toBeVisible();
    await syncNode.stop();
    await expect
      .poll(async () => (await vault.localLookup("password-manager.vault")).status(), {
        timeout: 15_000,
      })
      .toBe(503);
    const close = receiver.getByRole("button", { name: "Close details", exact: true });
    if (await close.isVisible()) await close.click();
    const note = receiver.getByRole("button", { name: vault.noteName, exact: true });
    const row = receiver.getByRole("listitem").filter({ has: note });
    await row
      .getByRole("button", { name: `Move to Trash: ${vault.noteName}`, exact: true })
      .click();
    await receiver.getByRole("button", { name: "Confirm delete", exact: true }).click();
    await expect(note).toHaveCount(0);
    await joinedNode.stop();

    await syncNode.start("ready");
    await open(page);
    await editLoginPassword(page, passwordManagerOrigin, vault.loginName, aEdit);
    aSnapshot = await waitForRemote(
      vault.storage,
      vault.resource.id,
      (current) => changedSecretCiphertext(base, current),
      "A did not retain its disconnected edit"
    );
    await page.close();
    await syncNode.stop();

    await joinedNode.start("ready");
    expect((await request.get(`${nodeOrigin}/setup/node`).catch(() => undefined))?.ok()).not.toBe(
      true
    );
    expect((await vault.localLookup("password-manager.vault")).status()).toBe(503);
    await expect(
      pullNativeSecretEnvelopes(browser, vault.resource.id, syncToken)
    ).rejects.toThrow();
    await receiver.getByRole("button", { name: "Lock vault", exact: true }).first().click();
    await open(receiver);
    await verifyLoginPassword(receiver, vault.loginName, vault.loginSecret);
    await verifyNoteInTrash(receiver);
    expect(sourceAttempts).toEqual([]);
    await syncNode.start("ready");
    await receiver.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect(synced).toBeVisible({ timeout: 90_000 });
    await waitForRemote(
      vault.storage,
      vault.resource.id,
      (current) => changedSecretCiphertext(aSnapshot, current),
      "The local Trash edit did not reach A after issuer verification resumed"
    );
  } finally {
    await context.close();
  }

  const original = await browser.newContext({ ignoreHTTPSErrors: true });
  const receiving = await openReceivingProfile(browser, vault.username, vault.password);
  try {
    const restored = await original.newPage();
    await signInFromPasswordManager(
      restored,
      passwordManagerOrigin,
      vault.username,
      vault.password
    );
    for (const target of [restored, receiving.receiver]) {
      await expect(async () => {
        if (new URL(target.url()).pathname !== "/") await target.goto(passwordManagerOrigin);
        await open(target);
        await verifyLoginPassword(target, vault.loginName, aEdit);
        await verifyNoteInTrash(target);
      }).toPass({ timeout: 90_000 });
    }
    expect(receiving.sourceAttempts).toEqual([]);
  } finally {
    await receiving.context.close();
    await original.close();
  }
});
