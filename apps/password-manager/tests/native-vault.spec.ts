import { expect } from "@playwright/test";
import { openReceivingProfile, setUpNativeVault } from "./native-vault-setup.js";
import { unlockExistingVault, verifyLoginPassword, verifySecureNote } from "./real-backend.js";
import { test } from "./sync-node.js";
import { joinedNodeOrigin, passwordManagerOrigin } from "./sync-test-config.js";

test("Password Manager opens the selected native Replica without browser access to A Storage", async ({
  browser,
  page,
  request,
  syncNode,
  joinedNode,
}) => {
  const vault = await setUpNativeVault(page, request, syncNode, joinedNode);
  expect((await (await vault.localLookup("password-manager")).json()).id).toBe(vault.resource.id);
  expect((await vault.localLookup("password-manager", vault.accessToken)).status()).toBe(401);
  const otherApplication = await vault.exchange("storage:databases", true);
  expect((await vault.localLookup("password-manager", otherApplication)).status()).toBe(404);
  expect((await vault.localLookup(vault.controlKey)).status()).toBe(404);
  const { context, receiver, sockets, sourceAttempts } = await openReceivingProfile(
    browser,
    vault.username,
    vault.password
  );
  try {
    await unlockExistingVault(receiver, passwordManagerOrigin, vault.vaultName, vault.master);
    await verifyLoginPassword(receiver, vault.loginName, vault.loginSecret);
    await verifySecureNote(receiver, vault.noteName, vault.noteSecret);
    expect(sockets).toContain(`${joinedNodeOrigin.replace(/^https/, "wss")}/storage/sync/ws`);
    expect(sourceAttempts).toEqual([]);
  } finally {
    await context.close();
  }
});
