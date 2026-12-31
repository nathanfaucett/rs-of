import { randomUUID } from "node:crypto";
import { expect } from "@playwright/test";
import {
  openReceivingProfile,
  pullNativeSecretEnvelopes,
  setUpNativeVault,
  verifyReceivingVault,
  waitForReceivingWriteSession,
} from "./native-vault-setup.js";
import {
  changedSecretCiphertext,
  editLoginPassword,
  readRemote,
  text,
  unlockExistingVault,
  verifyLoginPassword,
  verifySecureNote,
  waitForRemote,
} from "./real-backend.js";
import { test } from "./sync-node.js";
import {
  joinedNodeOrigin,
  managementOrigin,
  nodeOrigin,
  passwordManagerOrigin,
} from "./sync-test-config.js";

test("Deselection and learned revocation stop vault exchange without erasing the delivered vault", async ({
  browser,
  page,
  request,
  syncNode,
  joinedNode,
}) => {
  const vault = await setUpNativeVault(page, request, syncNode, joinedNode);
  const profile = await openReceivingProfile(browser, vault.username, vault.password);
  try {
    await verifyReceivingVault(vault, profile);
    const { receiver } = profile;
    const { storage, localLookup, identityKey, selection } = vault;
    const resourceId = vault.resource.id;
    const { deviceId, userId, applicationId } = selection;
    const selectionUrl = `${nodeOrigin}/storage/selections`;
    const management = { Authorization: `Bearer ${vault.management}` };
    const device = { Authorization: `Bearer ${vault.deviceToken}` };
    const admin = await page.context().newPage();
    await admin.goto(`${managementOrigin}/storage`);
    await admin.getByRole("combobox", { name: "Storage User" }).selectOption(userId);
    await admin.getByRole("combobox", { name: "Storage Application" }).selectOption(applicationId);
    await admin.getByRole("combobox", { name: "Storage Device" }).selectOption(deviceId);
    const row = admin
      .getByRole("row")
      .filter({ has: admin.getByText(resourceId, { exact: true }) });
    async function confirmAction(button: ReturnType<typeof row.getByRole>, copy: RegExp) {
      await expect(button).toBeVisible();
      let message: string | undefined;
      admin.once("dialog", async (dialog) => {
        message = dialog.message();
        await dialog.accept();
      });
      await button.click();
      expect(message).toMatch(copy);
    }
    async function deviceState() {
      const response = await request.get(`${vault.deviceBase}/devices`, { headers: device });
      expect(response.ok()).toBe(true);
      const records: { id: string; state: string }[] = await response.json();
      return records.find((record) => record.id === deviceId)?.state;
    }
    async function lookupStatus(key: string) {
      const response = await localLookup(key);
      const status = response.status();
      await response.dispose();
      return status;
    }
    async function expectLocalPassword(password: string) {
      const close = receiver.getByRole("button", { name: "Close details", exact: true });
      if (await close.isVisible()) await close.click();
      await verifyLoginPassword(receiver, vault.loginName, password);
    }
    async function publishFromA(before: Awaited<ReturnType<typeof readRemote>>, password: string) {
      await editLoginPassword(page, passwordManagerOrigin, vault.loginName, password);
      return waitForRemote(
        storage,
        resourceId,
        (after) => changedSecretCiphertext(before, after),
        "A did not publish its later edit"
      );
    }

    await unlockExistingVault(page, passwordManagerOrigin, vault.vaultName, vault.master);
    const before = await readRemote(storage, resourceId);
    await expect(row.getByRole("button", { name: "Deselect Resource", exact: true })).toBeVisible();
    await confirmAction(
      row.getByRole("button", { name: "Deselect Resource", exact: true }),
      /does not delete the Resource or revoke the Device/
    );
    await expect(row.getByRole("button", { name: "Select for Device", exact: true })).toBeVisible();
    const placements = await request.get(selectionUrl, {
      headers: management,
      params: { deviceId, userId, applicationId },
    });
    expect(placements.ok()).toBe(true);
    expect(
      (await placements.json()).items.map((item: { resourceId: string }) => item.resourceId)
    ).not.toContain(resourceId);
    expect(await deviceState()).toBe("approved");
    await expect.poll(() => lookupStatus("password-manager.vault")).toBe(404);
    expect(await lookupStatus(identityKey)).toBe(200);

    const whileDeselected = `deselected-${randomUUID()}`;
    const deselectedEdit = await publishFromA(before, whileDeselected);
    await expectLocalPassword(vault.loginSecret);
    expect(await lookupStatus("password-manager.vault")).toBe(404);
    await row.getByRole("button", { name: "Select for Device", exact: true }).click();
    await expect.poll(() => lookupStatus("password-manager.vault"), { timeout: 60_000 }).toBe(200);
    await expect(async () => {
      await receiver.goto(passwordManagerOrigin);
      await unlockExistingVault(receiver, passwordManagerOrigin, vault.vaultName, vault.master);
      await expectLocalPassword(whileDeselected);
    }).toPass({ timeout: 75_000 });

    async function editReceiverNote(note: string) {
      await receiver.getByRole("button", { name: "Close details", exact: true }).click();
      await receiver.getByRole("button", { name: `Edit: ${vault.noteName}`, exact: true }).click();
      await receiver.getByRole("button", { name: "Show Notes", exact: true }).click();
      await receiver.getByLabel("Notes", { exact: true }).fill(note);
      await receiver.getByRole("button", { name: "Save changes", exact: true }).click();
      await expect(receiver).toHaveURL(`${passwordManagerOrigin}/vault`);
    }
    const syncToken = await storage.getStorageToken("storage:sync", ["read"]);
    await waitForReceivingWriteSession(profile);
    await syncNode.stop();
    const joinedSocket = `${joinedNodeOrigin.replace(/^https/, "wss")}/storage/sync/ws`;
    const pushed = receiver.waitForEvent("websocket", {
      predicate: (socket) => socket.url() === joinedSocket,
    });
    await editReceiverNote(`staged-B-${randomUUID()}`);
    await pushed;
    await expect(receiver.getByLabel("Cloud sync: Synced", { exact: true })).toBeVisible();
    const baseline = new Map(
      deselectedEdit.secrets.map((row) => [text(row, "id"), text(row, "ciphertext")])
    );
    const stagedRows = await pullNativeSecretEnvelopes(browser, resourceId, syncToken);
    const staged = stagedRows.filter(({ id, ciphertext }) => baseline.get(id) !== ciphertext);
    expect(staged).toHaveLength(1);
    const stagedNote = staged[0];
    if (!stagedNote) throw new Error("Missing B-native note edit");
    await joinedNode.stop();
    await syncNode.start("ready");

    await admin.goto(`${managementOrigin}/devices`);
    const receiverRow = admin.getByRole("row").filter({ hasText: "Receiving Device" });
    await confirmAction(
      receiverRow.getByRole("button", { name: "Revoke Device", exact: true }),
      /when the Devices learn of the revocation.*Copies already delivered are not erased/
    );
    await expect.poll(deviceState).toBe("revoked");
    await joinedNode.start("ready");
    // Both selections were live. The loss of both lookups shows B learned the Device restriction.
    await expect.poll(() => lookupStatus(identityKey)).toBe(404);
    expect(await lookupStatus("password-manager.vault")).toBe(404);

    const afterRevocation = `revoked-A-${randomUUID()}`;
    const sourceEdit = await publishFromA(deselectedEdit, afterRevocation);
    await expectLocalPassword(whileDeselected);
    const receiverEdit = `revoked-B-${randomUUID()}`;
    await editReceiverNote(receiverEdit);
    await expect(
      receiver.getByRole("status", { name: "Cloud sync: Needs attention", exact: true }).first()
    ).toBeVisible({ timeout: 30_000 });
    expect(await lookupStatus("password-manager.vault")).toBe(404);
    const after = await readRemote(storage, resourceId);
    expect(changedSecretCiphertext(sourceEdit, after)).toBe(false);
    const noteOnA = after.secrets.find((row) => text(row, "id") === stagedNote.id);
    expect(noteOnA && text(noteOnA, "ciphertext")).toBe(baseline.get(stagedNote.id));

    await receiver.context().setOffline(true);
    await receiver.getByRole("button", { name: "Lock vault", exact: true }).first().click();
    await unlockExistingVault(receiver, passwordManagerOrigin, vault.vaultName, vault.master);
    await verifyLoginPassword(receiver, vault.loginName, whileDeselected);
    await verifySecureNote(receiver, vault.noteName, receiverEdit);
  } finally {
    await profile.context.close();
  }
});
