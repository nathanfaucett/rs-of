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
  text,
  unlockExistingVault,
  verifyLoginPassword,
  verifySecureNote,
  waitForRemote,
} from "./real-backend.js";
import { test } from "./sync-node.js";
import { joinedNodeOrigin, nodeOrigin, passwordManagerOrigin } from "./sync-test-config.js";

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
  const joinedSocket = `${joinedNodeOrigin.replace(/^https/, "wss")}/storage/sync/ws`;
  const aEdit = `A-password-${randomUUID()}`;
  const syncToken = await vault.storage.getStorageToken("storage:sync", ["read"]);
  const otherApplication = await vault.exchange("storage:databases", true);
  let base: Awaited<ReturnType<typeof readRemote>>;
  let aSnapshot: Awaited<ReturnType<typeof readRemote>>;
  let bEdit: { id: string; ciphertext: string };
  const verifyNoteInTrash = async (target: typeof page) => {
    await expect(target.getByRole("button", { name: vault.noteName, exact: true })).toHaveCount(0);
    await target.getByRole("link", { name: "Trash", exact: true }).click();
    await expect(target.getByRole("listitem").filter({ hasText: vault.noteName })).toBeVisible();
  };
  try {
    await open(receiver);
    await verifyLoginPassword(receiver, vault.loginName, vault.loginSecret);
    await verifySecureNote(receiver, vault.noteName, vault.noteSecret);
    const synced = receiver.getByRole("link", { name: "Sync status: Synced", exact: true });
    await expect(synced).toBeVisible();
    base = await publishFromReceiver(vault, receiver);
    await expect(synced).toBeVisible();
    await syncNode.stop();
    await expect
      .poll(async () => (await vault.localLookup("password-manager.vault")).status(), {
        timeout: 15_000,
      })
      .toBe(200);
    const close = receiver.getByRole("button", { name: "Close details", exact: true });
    if (await close.isVisible()) await close.click();
    const note = receiver.getByRole("button", { name: vault.noteName, exact: true });
    await note.click();
    await receiver
      .getByRole("region", { name: vault.noteName, exact: true })
      .getByRole("button", { name: "Move to Trash", exact: true })
      .click();
    const pushed = receiver.waitForEvent("websocket", {
      predicate: (socket) => socket.url() === joinedSocket,
      timeout: 30_000,
    });
    await receiver
      .getByRole("dialog")
      .getByRole("button", { name: "Move to Trash", exact: true })
      .click();
    await pushed;
    await expect(note).toHaveCount(0);
    // The visible Storage status confirms the browser pushed the edit to B, not just IndexedDB.
    await expect(synced).toBeVisible({ timeout: 45_000 });
    const liveB = await pullNativeSecretEnvelopes(browser, vault.resource.id, syncToken);
    const before = new Map(base.secrets.map((row) => [text(row, "id"), text(row, "ciphertext")]));
    const changed = liveB.filter((row) => before.get(row.id) !== row.ciphertext);
    expect(changed).toHaveLength(1);
    const staged = changed[0];
    if (!staged) throw new Error("Missing B-native Trash edit");
    bEdit = staged;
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
    expect((await (await vault.localLookup("password-manager.vault")).json()).id).toBe(
      vault.resource.id
    );
    expect((await vault.localLookup(vault.identityKey)).status()).toBe(200);
    expect((await vault.localLookup("password-manager.vault", vault.accessToken)).status()).toBe(
      401
    );
    expect((await vault.localLookup(vault.controlKey)).status()).toBe(404);
    expect((await vault.localLookup("password-manager.vault", otherApplication)).status()).toBe(
      404
    );
    const retained = await pullNativeSecretEnvelopes(browser, vault.resource.id, syncToken);
    expect(retained).toHaveLength(base.secrets.length);
    expect(retained).toContainEqual(bEdit);
    for (const row of retained.filter((row) => row.id !== bEdit.id)) {
      expect(
        base.secrets.some(
          (prior) => text(prior, "id") === row.id && text(prior, "ciphertext") === row.ciphertext
        )
      ).toBe(true);
    }
    await receiver.getByRole("button", { name: "Lock vault", exact: true }).first().click();
    await open(receiver);
    await verifyLoginPassword(receiver, vault.loginName, vault.loginSecret);
    await verifyNoteInTrash(receiver);
    expect(sourceAttempts).toEqual([]);
  } finally {
    await context.close();
  }

  // Neither edited browser can carry history between Nodes after reconnect.
  await syncNode.start("ready");
  await waitForRemote(
    vault.storage,
    vault.resource.id,
    (current) =>
      changedSecretCiphertext(aSnapshot, current) &&
      current.secrets.some(
        (row) => text(row, "id") === bEdit.id && text(row, "ciphertext") === bEdit.ciphertext
      ),
    "A did not receive B's disconnected edit through native replication"
  );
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
