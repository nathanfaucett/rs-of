import { randomUUID } from "node:crypto";
import { expect } from "@playwright/test";
import { openReceivingProfile, setUpNativeVault } from "./native-vault-setup.js";
import {
  changedSecretCiphertext,
  editLoginPassword,
  readRemote,
  signInFromPasswordManager,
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
  const { context, receiver, sockets, sourceAttempts } = await openReceivingProfile(
    browser,
    vault.username,
    vault.password
  );
  const open = (target: typeof page) =>
    unlockExistingVault(target, passwordManagerOrigin, vault.vaultName, vault.master);
  const joinedSocket = `${joinedNodeOrigin.replace(/^https/, "wss")}/storage/sync/ws`;
  const aEdit = `A-password-${randomUUID()}`;
  const base = await readRemote(vault.storage, vault.resource.id);
  const otherApplication = await vault.exchange("storage:databases", true);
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
    const synced = receiver.getByLabel("Cloud backup: Synced", { exact: true });
    await expect(synced).toBeVisible();
    // Initial restore can be read-only. Wake both attachments while A can still issue write tokens.
    const countJoinedSockets = () => sockets.filter((url) => url === joinedSocket).length;
    const beforeWake = countJoinedSockets();
    const writes = new Set();
    receiver.on("response", (response) => {
      if (!response.ok() || response.url() !== `${nodeOrigin}/idp/oauth2/token`) return;
      const form = new URLSearchParams(response.request().postData() ?? "");
      if (
        form.get("resource") === "storage:sync" &&
        form.get("authorization_details") === '[{"type":"storage","actions":["read","write"]}]'
      )
        writes.add(response.request());
    });
    await receiver.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect.poll(() => writes.size).toBeGreaterThanOrEqual(2);
    await expect.poll(countJoinedSockets).toBeGreaterThanOrEqual(beforeWake + 2);
    await expect(synced).toBeVisible();
    await syncNode.stop();
    await expect
      .poll(async () => (await vault.localLookup("password-manager")).status(), { timeout: 15_000 })
      .toBe(200);
    await receiver.getByRole("button", { name: "Close details", exact: true }).click();
    const note = receiver.getByRole("button", { name: vault.noteName, exact: true });
    const row = receiver.getByRole("listitem").filter({ has: note });
    await row
      .getByRole("button", { name: `Move to Trash: ${vault.noteName}`, exact: true })
      .click();
    const pushed = receiver.waitForEvent("websocket", {
      predicate: (socket) => socket.url() === joinedSocket,
      timeout: 30_000,
    });
    await receiver.getByRole("button", { name: "Confirm delete", exact: true }).click();
    await pushed;
    await expect(note).toHaveCount(0);
    // The visible Storage status confirms the browser pushed the edit to B, not just IndexedDB.
    await expect(synced).toBeVisible({ timeout: 45_000 });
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
    expect((await (await vault.localLookup("password-manager")).json()).id).toBe(vault.resource.id);
    expect((await vault.localLookup(vault.identityKey)).status()).toBe(200);
    expect((await vault.localLookup("password-manager", vault.accessToken)).status()).toBe(401);
    expect((await vault.localLookup(vault.controlKey)).status()).toBe(404);
    expect((await vault.localLookup("password-manager", otherApplication)).status()).toBe(404);
    await receiver.getByRole("button", { name: "Lock vault", exact: true }).first().click();
    await open(receiver);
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
    (current) => changedSecretCiphertext(aSnapshot, current),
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
