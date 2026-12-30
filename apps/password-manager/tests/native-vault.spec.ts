import { expect } from "@playwright/test";
import {
  openReceivingProfile,
  setUpNativeVault,
  verifyReceivingVault,
} from "./native-vault-setup.js";
import { test } from "./sync-node.js";

test("Password Manager opens the selected native Replica without browser access to A Storage", async ({
  browser,
  page,
  request,
  syncNode,
  joinedNode,
}) => {
  const vault = await setUpNativeVault(page, request, syncNode, joinedNode);
  expect((await (await vault.localLookup("password-manager.vault")).json()).id).toBe(
    vault.resource.id
  );
  expect((await vault.localLookup("password-manager.vault", vault.accessToken)).status()).toBe(401);
  const otherApplication = await vault.exchange("storage:databases", true);
  expect((await vault.localLookup("password-manager.vault", otherApplication)).status()).toBe(404);
  expect((await vault.localLookup(vault.controlKey)).status()).toBe(404);
  const profile = await openReceivingProfile(browser, vault.username, vault.password);
  try {
    await verifyReceivingVault(vault, profile);
  } finally {
    await profile.context.close();
  }
});
