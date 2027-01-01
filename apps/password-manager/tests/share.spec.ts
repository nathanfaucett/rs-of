import { randomUUID } from "node:crypto";
import type { StorageClient } from "@ofsdk/storage-client";
import type { Browser, BrowserContext, Locator, Page } from "@playwright/test";
import { expect, test } from "@playwright/test";
import {
  assertEnvelope,
  type CapturedStorageIdentity,
  captureStorageIdentity,
  changedSecretCiphertext,
  createUser,
  createVaultAndRecords,
  linkLocalVault,
  persistenceFiles,
  type RemoteSnapshot,
  readRemote,
  setUpInstallation,
  signInFromPasswordManager,
  storageClient,
  text,
  unlockExistingVault,
  verifyLoginPassword,
  verifySecureNote,
} from "./real-backend.js";
import {
  managementOrigin,
  memberEmail,
  memberUsername,
  nodeOrigin,
  ownerUsername,
  passwordManagerOrigin,
  shareDataRoot,
} from "./share-test-config.js";
import { createNamedVault, setUpMasterPassword, unlockProfile } from "./vault-flow.js";

type StoredClient = { key: string; value: string; clientId: string };

type Profile = {
  context: BrowserContext;
  page: Page;
  identity: CapturedStorageIdentity;
  failures: string[];
};

const READ_ONLY = "Read only";
const READ_WRITE = "Read and write";

const shareStartedAt = Date.now();

function log(label: string, detail: unknown) {
  const rendered = typeof detail === "string" ? detail : JSON.stringify(detail);
  const elapsed = ((Date.now() - shareStartedAt) / 1000).toFixed(1);
  console.log(`[share +${elapsed}s] ${label}: ${rendered}`);
}

async function wake(page: Page) {
  await page.bringToFront();
  await page.evaluate(() => {
    window.dispatchEvent(new Event("focus"));
    window.dispatchEvent(new Event("pageshow"));
    document.dispatchEvent(new Event("visibilitychange"));
  });
}

async function closeDetails(page: Page) {
  const close = page.getByRole("button", { name: "Close details", exact: true });
  if (await close.count()) await close.click();
}

async function bodyText(page: Page): Promise<string> {
  return (await page.locator("body").innerText()).replace(/\s+/g, " ");
}

async function openProfile(browser: Browser, seed?: StoredClient): Promise<Profile> {
  const context = await browser.newContext({
    ignoreHTTPSErrors: true,
    permissions: ["clipboard-read", "clipboard-write"],
  });
  if (seed) {
    await context.addInitScript(
      (stored) => {
        if (location.origin === stored.origin) localStorage.setItem(stored.key, stored.value);
      },
      { ...seed, origin: passwordManagerOrigin }
    );
  }
  const page = await context.newPage();
  const identity = captureStorageIdentity(page, nodeOrigin, []);
  identity.clientId = seed?.clientId;
  const failures: string[] = [];
  page.on("pageerror", (error) => failures.push(`pageerror: ${error.message}`));
  page.on("console", (message) => {
    if (message.type() !== "error") return;
    const location = message.location();
    failures.push(`console: ${message.text()}${location ? ` at ${location.url}` : ""}`);
  });
  return { context, page, identity, failures };
}

/**
 * The OIDC Client the owner's sign-in registered. Only the Installation administrator may register
 * a Client, so the member's device adopts the registered Client exactly as the application stores it.
 */
async function readRegisteredClient(page: Page): Promise<StoredClient> {
  const stored = await page.evaluate(() => {
    for (const key of Object.keys(localStorage)) {
      if (!key.endsWith(":client")) continue;
      const value = localStorage.getItem(key);
      if (!value) continue;
      try {
        const parsed = JSON.parse(value) as { clientId?: unknown; issuer?: unknown };
        if (typeof parsed.clientId === "string" && typeof parsed.issuer === "string") {
          return { key, value, clientId: parsed.clientId };
        }
      } catch {}
    }
    return null;
  });
  if (!stored) throw new Error("The owner's sign-in did not register an application Client");
  return stored;
}

/** The Storage client for one signed-in profile, once its application has exchanged a token. */
async function storageClientFor(profile: Profile): Promise<StorageClient> {
  await expect.poll(() => profile.identity.subjectToken, { timeout: 60_000 }).toBeTruthy();
  return storageClient(profile.context, nodeOrigin, profile.identity);
}

/** The sharing ID that a signed-in User copies from Settings. */
async function copySharingId({ page }: Profile): Promise<string> {
  await page.getByRole("link", { name: "Sharing", exact: true }).click();
  const sharingId = page.getByRole("group", { name: "Your sharing ID", exact: true });
  await page.evaluate(() => navigator.clipboard.writeText(""));
  await sharingId.getByRole("button", { name: "Copy Your sharing ID", exact: true }).click();
  await expect(sharingId).toContainText("Copied");
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied).not.toBe("");
  await expect(sharingId.getByText(copied, { exact: true })).toBeVisible();
  return copied;
}

/** Saves the element at desktop and phone widths, and checks that the page has no side scroll. */
async function captureLayouts(page: Page, name: string, target: Locator) {
  for (const [label, width, colorScheme] of [
    ["desktop-light", 1280, "light"],
    ["phone-dark", 360, "dark"],
  ] as const) {
    await page.setViewportSize({ width, height: 800 });
    await page.emulateMedia({ colorScheme });
    await target.screenshot({ path: test.info().outputPath(`${name}-${label}.png`) });
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= document.documentElement.clientWidth
      )
    ).toBe(true);
  }
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.emulateMedia({ colorScheme: null });
}

async function openNewSecureNote(page: Page) {
  await page.getByRole("button", { name: "New item" }).click();
  await page.getByRole("menuitem", { name: "New secure note" }).click();
  await expect(page.getByLabel("Name", { exact: true })).toBeVisible();
}

async function saveNewSecureNote(page: Page, name: string, note: string) {
  await page.getByLabel("Name", { exact: true }).fill(name);
  await page.getByLabel("Notes", { exact: true }).fill(note);
  await page.getByRole("button", { name: "Create item", exact: true }).click();
  await expect(page.getByRole("button", { name, exact: true })).toBeVisible();
}

async function editSecureNote(page: Page, name: string, note: string) {
  await closeDetails(page);
  await page.getByRole("button", { name, exact: true }).click();
  await page.getByRole("button", { name: "Edit", exact: true }).last().click();
  const form = page
    .locator("form")
    .filter({ has: page.getByRole("button", { name: "Save changes", exact: true }) });
  const notes = form.getByRole("textbox", { name: "Notes", exact: true });
  await expect(async () => {
    const show = form.getByRole("button", { name: "Show Notes", exact: true });
    if (await show.isVisible()) await show.click();
    await expect(notes).toBeVisible({ timeout: 500 });
  }).toPass({ timeout: 15_000 });
  await notes.fill(note);
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(page.getByRole("button", { name, exact: true })).toBeVisible();
}

/** Opens one note and waits for its text, so a note still in flight on the wire is not missed. */
async function verifySecureNoteEventually(page: Page, noteName: string, note: string) {
  await expect
    .poll(
      async () => {
        await closeDetails(page);
        await page.getByRole("button", { name: noteName, exact: true }).click();
        const show = page.getByRole("button", { name: "Show Notes", exact: true });
        if (await show.count()) await show.click();
        return (await bodyText(page)).includes(note);
      },
      { timeout: 120_000, message: `The note ${noteName} did not show its text` }
    )
    .toBe(true);
  await closeDetails(page);
}

/**
 * Waits for one member state. This application refreshes its member list only on its wakeup
 * events, so the wait wakes the profile until the server-side state reaches the view.
 */
async function showMemberState(profile: Profile, roleAndState: string) {
  await expect
    .poll(
      async () => {
        await wake(profile.page);
        return (await profile.page.getByText(roleAndState, { exact: true }).count()) > 0;
      },
      {
        timeout: 180_000,
        intervals: [2000, 5000, 10_000],
        message: `The member state ${roleAndState} did not appear`,
      }
    )
    .toBe(true);
}

async function openVaultView(page: Page) {
  await page.getByRole("link", { name: "Vault", exact: true }).click();
  await expect(page).toHaveURL(`${passwordManagerOrigin}/vault`);
}

async function switchVault(page: Page) {
  await page.getByRole("button", { name: "Switch vault", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Switch vault" })).toBeVisible();
}

async function selectVault(page: Page, name: string) {
  await page.getByRole("button", { name, exact: true }).click();
  await expect(page).toHaveURL(`${passwordManagerOrigin}/vault`);
}

async function openSelectedVault(page: Page, name: string) {
  await switchVault(page);
  await selectVault(page, name);
}

test("two Users share one vault and sync it directly and through Storage", async ({ browser }) => {
  test.setTimeout(600_000);
  const ownerPassword = `owner-signin-${randomUUID()}`;
  const memberPassword = `member-signin-${randomUUID()}`;
  const masterPassword = `vault-master-${randomUUID()}`;
  const memberMasterPassword = `member-master-${randomUUID()}`;
  const ownerLoginMarker = `owner-login-${randomUUID()}`;
  const ownerNoteMarker = `owner-note-${randomUUID()}`;
  const memberNoteName = `Member note ${randomUUID()}`;
  const memberNoteMarker = `member-note-${randomUUID()}`;
  const convergedNoteMarker = `owner-note-edit-${randomUUID()}`;
  const privateVault = `Private owner vault ${randomUUID()}`;
  const memberVault = `Member vault ${randomUUID()}`;
  const contexts: BrowserContext[] = [];
  let owner: Profile | undefined;
  let member: Profile | undefined;
  let otherResourceId: string | undefined;

  try {
    log("installation", "one local unified composition with the owner and the member");
    owner = await openProfile(browser);
    const ownerProfile: Profile = owner;
    contexts.push(owner.context);
    await setUpInstallation(
      ownerProfile.page,
      managementOrigin,
      shareDataRoot,
      ownerUsername,
      ownerPassword
    );
    await createUser(
      ownerProfile.page,
      managementOrigin,
      memberUsername,
      memberEmail,
      memberPassword
    );

    log("vault", "the owner creates a vault with items before it signs in");
    const { vaultName, loginName, noteName } = await createVaultAndRecords(
      ownerProfile.page,
      passwordManagerOrigin,
      masterPassword,
      [ownerLoginMarker, ownerNoteMarker]
    );

    log("sign-in", "the owner signs in first and registers the application Client");
    await ownerProfile.page.goto(passwordManagerOrigin);
    await signInFromPasswordManager(
      ownerProfile.page,
      passwordManagerOrigin,
      ownerUsername,
      ownerPassword
    );
    await unlockExistingVault(ownerProfile.page, passwordManagerOrigin, vaultName, masterPassword);
    await linkLocalVault(ownerProfile.page, passwordManagerOrigin);
    const ownerClient = await storageClientFor(ownerProfile);
    let resource: Awaited<ReturnType<typeof ownerClient.findSqlDatabaseByCreationKey>>;
    await expect
      .poll(
        async () => {
          try {
            resource = await ownerClient.findSqlDatabaseByCreationKey("password-manager.vault");
          } catch {
            return false;
          }
          return resource !== undefined;
        },
        {
          timeout: 120_000,
          intervals: [500, 1000, 3000],
          message: "The owner's vault did not become a Storage Resource",
        }
      )
      .toBe(true);
    if (!resource) throw new Error("The owner's vault did not become a Storage Resource");
    const resourceId = resource.id;
    let firstUpload: RemoteSnapshot | undefined;
    await expect
      .poll(
        async () => {
          try {
            const snapshot = await readRemote(ownerClient, resourceId);
            if (snapshot.secrets.length < 2) return false;
            firstUpload = snapshot;
            return true;
          } catch {
            return false;
          }
        },
        {
          timeout: 180_000,
          intervals: [500, 1000, 3000],
          message: "The owner's vault did not reach Storage",
        }
      )
      .toBe(true);
    if (!firstUpload) throw new Error("Storage returned no owner Resource");
    const initialSecretCount = firstUpload.secrets.length;
    expect(firstUpload.vaults.map((row) => text(row, "name"))).toEqual([vaultName]);
    log("owner vault synced", { resourceId, secrets: firstUpload.secrets.length });

    const registeredClient = await readRegisteredClient(ownerProfile.page);
    log("clean owner device", "the same User restores and unlocks with the same password");
    const restored = await openProfile(browser, registeredClient);
    contexts.push(restored.context);
    await restored.page.goto(passwordManagerOrigin, { timeout: 15_000 });
    try {
      await signInFromPasswordManager(
        restored.page,
        passwordManagerOrigin,
        ownerUsername,
        ownerPassword
      );
      log("clean owner signed in", restored.page.url());
      await unlockExistingVault(restored.page, passwordManagerOrigin, vaultName, masterPassword);
      await expect(
        restored.page.getByRole("link", { name: "Sync status: Synced", exact: true })
      ).toBeVisible({ timeout: 25_000 });
      await verifySecureNote(restored.page, noteName, ownerNoteMarker);
    } catch (cause) {
      log("restore failure", {
        url: restored.page.url(),
        failures: restored.failures,
        page: await bodyText(restored.page),
      });
      throw cause;
    }

    log("member sign-in", "the member adopts the registered Client and consents only");
    member = await openProfile(browser, registeredClient);
    const memberProfile: Profile = member;
    contexts.push(member.context);
    await memberProfile.page.goto(passwordManagerOrigin);
    await signInFromPasswordManager(
      memberProfile.page,
      passwordManagerOrigin,
      memberUsername,
      memberPassword
    );
    await memberProfile.page.getByRole("link", { name: "Sync and devices" }).click();
    const memberSubject = await copySharingId(memberProfile);
    await memberProfile.page.getByRole("link", { name: "Back to vault selector" }).click();
    log("member subject", memberSubject);

    await ownerProfile.page.getByRole("link", { name: "Settings", exact: true }).click();
    await expect(ownerProfile.page).toHaveURL(`${passwordManagerOrigin}/settings`);
    await ownerProfile.page.getByRole("link", { name: "Security", exact: true }).click();
    await ownerProfile.page.getByLabel("Lock after inactivity").selectOption("30");
    await ownerProfile.page.getByRole("button", { name: "Save lock settings" }).click();
    await expect(ownerProfile.page.getByText("Lock settings saved.")).toBeVisible();

    await ownerProfile.page.getByRole("link", { name: "Vault", exact: true }).click();
    await switchVault(ownerProfile.page);
    await createNamedVault(ownerProfile.page, privateVault, "account");
    await expect(ownerProfile.page).toHaveURL(`${passwordManagerOrigin}/vault`);
    await expect.poll(async () => (await ownerClient.listDatabases()).length).toBe(3);
    await openSelectedVault(ownerProfile.page, vaultName);
    await ownerProfile.page.getByRole("link", { name: "Settings", exact: true }).click();
    const ownerSubject = await copySharingId(ownerProfile);
    expect(ownerSubject).not.toBe(memberSubject);

    await setUpMasterPassword(memberProfile.page, memberMasterPassword);
    await createNamedVault(memberProfile.page, memberVault, "account");
    await expect(memberProfile.page).toHaveURL(`${passwordManagerOrigin}/vault`);

    // Seed a generic Storage grant that predates the new invitation flow.
    await ownerClient.putResourceGrant("sql", resourceId, { memberSubject, role: "read-only" });
    const invite = ownerProfile.page.getByRole("button", { name: "Invite member" });
    const subjectInput = ownerProfile.page.getByLabel("Person's sharing ID");
    await expect(ownerProfile.page.getByLabel("Role", { exact: true })).toHaveCount(0);
    await expect(subjectInput).toHaveAccessibleDescription(
      "Ask the person to sign in, open Settings → Sharing, and send you their sharing ID."
    );

    log("failed invites", "the input stays and the error is at the field");
    await subjectInput.fill(ownerSubject);
    await invite.click();
    await expect(subjectInput).toHaveAccessibleDescription(/This is your own sharing ID\./);
    await expect(subjectInput).toHaveValue(ownerSubject);
    await expect(subjectInput).toBeFocused();
    await subjectInput.fill(memberSubject);
    await expect(subjectInput).not.toHaveAttribute("aria-invalid", "true");
    await subjectInput.press("Enter");
    await expect(subjectInput).toHaveAccessibleDescription(
      /This person already has an invite or access\./
    );
    await expect(subjectInput).toHaveValue(memberSubject);
    await expect(subjectInput).toBeFocused();
    const main = ownerProfile.page.getByRole("main");
    await captureLayouts(ownerProfile.page, "failed-invite", main);
    expect(await ownerClient.listOwnedResourceGrants("sql", resourceId)).toMatchObject([
      { memberSubject, role: "read-only", state: "pending" },
    ]);
    await showMemberState(ownerProfile, `${READ_ONLY} · Invite sent`);

    log("revoke", "the owner can cancel, and the confirmation states what the member keeps");
    const memberRow = ownerProfile.page.getByRole("listitem").filter({ hasText: memberSubject });
    const revoke = memberRow.getByRole("button", { name: "Revoke", exact: true });
    const confirmation = ownerProfile.page.getByRole("dialog", { name: "Revoke access?" });
    await revoke.focus();
    await ownerProfile.page.keyboard.press("Enter");
    await expect(confirmation).toContainText("They keep the copy they already have.");
    await expect(confirmation).toContainText(memberSubject);
    await captureLayouts(ownerProfile.page, "revoke", confirmation);
    await confirmation.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(confirmation).toHaveCount(0);
    await expect(revoke).toBeFocused();
    expect(await ownerClient.listOwnedResourceGrants("sql", resourceId)).toHaveLength(1);
    await revoke.click();
    await confirmation.getByRole("button", { name: "Revoke access", exact: true }).click();
    await showMemberState(ownerProfile, `${READ_ONLY} · Revoked`);
    await expect(memberRow).toBeFocused();
    const memberNotice = ownerProfile.page
      .getByRole("status")
      .filter({ hasText: /^(Invite|Access)/ });
    await expect(memberNotice).toHaveText("Access revoked.");
    expect(await ownerClient.listOwnedResourceGrants("sql", resourceId)).toHaveLength(0);

    await expect(subjectInput).toHaveValue(memberSubject);
    await invite.click();
    await expect(memberNotice).toHaveText("Invite sent.");
    await showMemberState(ownerProfile, `${READ_WRITE} · Invite sent`);
    await expect(subjectInput).toHaveValue("");
    log("invite", "read-only grant preserved; explicit re-invite is full access");

    log("waiting invite", "unlock lists the only vault and tells the member about the invite");
    await memberProfile.page.goto(passwordManagerOrigin);
    await unlockProfile(memberProfile.page, memberMasterPassword);
    await expect(
      memberProfile.page.getByText("Another person shared a vault with you.", { exact: false })
    ).toBeVisible({ timeout: 60_000 });
    await selectVault(memberProfile.page, memberVault);

    log("second invite", "the owner also shares another vault, which the member does not accept");
    await expect
      .poll(async () => {
        const owned = await ownerClient.listDatabases();
        otherResourceId = owned.find(
          ({ id, name }) => id !== resourceId && name?.startsWith("password-manager.vault")
        )?.id;
        return otherResourceId !== undefined;
      })
      .toBe(true);
    if (!otherResourceId) throw new Error("The private vault did not become a Storage Resource");
    const waitingResourceId = otherResourceId;
    await ownerClient.putResourceGrant("sql", waitingResourceId, {
      memberSubject,
      role: "read-only",
    });

    log("open vault", "Settings shows the waiting invites while a vault is open");
    await memberProfile.page.getByRole("link", { name: "Settings", exact: true }).click();
    await memberProfile.page.getByRole("link", { name: "Sharing", exact: true }).click();
    const sharedVaults = memberProfile.page.getByRole("region", { name: "Shared vaults" });
    await expect(sharedVaults.getByRole("button", { name: "Accept", exact: true })).toHaveCount(2);

    await switchVault(memberProfile.page);
    await wake(memberProfile.page);
    const invites = memberProfile.page.getByRole("listitem");
    const chosen = invites.filter({ hasText: `Invite ID: ${resourceId}` });
    const waiting = invites.filter({ hasText: `Invite ID: ${waitingResourceId}` });
    for (const [row, access] of [
      [chosen, READ_WRITE],
      [waiting, READ_ONLY],
    ] as const) {
      await expect(row).toContainText(`Owner's sharing ID: ${ownerSubject}`);
      await expect(row).toContainText(`Access: ${access}`);
      await expect(row).toContainText("Accept this invite to ask the owner for access.");
      await expect(row.getByRole("button", { name: "Accept", exact: true })).toBeVisible();
    }
    await expect(memberProfile.page.locator('input[type="password"]')).toHaveCount(0);

    log("failed accept", "a failure on one invite stays in its row");
    const grantRoute = (url: URL) => url.pathname.includes(waitingResourceId);
    await memberProfile.page.route(grantRoute, (route) => route.abort());
    await waiting.getByRole("button", { name: "Accept", exact: true }).click();
    await expect(waiting.getByRole("alert")).toBeVisible();
    await expect(chosen.getByRole("alert")).toHaveCount(0);

    const accept = chosen.getByRole("button", { name: "Accept", exact: true });
    await accept.focus();
    await memberProfile.page.keyboard.press("Enter");
    await expect(chosen).toContainText("Wait until the owner opens this vault");
    await expect(chosen.getByRole("button", { name: "Check again", exact: true })).toBeFocused();
    await memberProfile.page.unroute(grantRoute);
    const inviteCard = memberProfile.page.getByRole("region", { name: "Shared vaults" });
    await captureLayouts(memberProfile.page, "invites", inviteCard);
    await showMemberState(ownerProfile, `${READ_WRITE} · Access given`);
    await wake(memberProfile.page);
    await expect(chosen).toContainText("The owner gave you access.", { timeout: 90_000 });
    await chosen.getByRole("button", { name: "Open vault", exact: true }).click();
    log("claim", "recipient accepts with the account already unlocked");
    await expect(memberProfile.page).toHaveURL(`${passwordManagerOrigin}/vault`, {
      timeout: 60_000,
    });
    await verifySecureNoteEventually(memberProfile.page, noteName, ownerNoteMarker);
    await verifyLoginPassword(memberProfile.page, loginName, ownerLoginMarker);
    expect(await ownerClient.listOwnedResourceGrants("sql", waitingResourceId)).toMatchObject([
      { memberSubject, role: "read-only", state: "pending", publicKey: "", wrappedKey: "" },
    ]);

    await openSelectedVault(memberProfile.page, memberVault);
    await expect(
      memberProfile.page.getByRole("button", { name: loginName, exact: true })
    ).toHaveCount(0);
    await switchVault(memberProfile.page);
    await expect(
      memberProfile.page.getByRole("button", { name: privateVault, exact: true })
    ).toHaveCount(0);
    await selectVault(memberProfile.page, vaultName);

    log("convergence", "both Users' edits converge after a wakeup");
    await openNewSecureNote(memberProfile.page);
    await saveNewSecureNote(memberProfile.page, memberNoteName, memberNoteMarker);
    let afterMemberNote: RemoteSnapshot | undefined;
    await expect
      .poll(
        async () => {
          const snapshot = await readRemote(ownerClient, resourceId);
          if (snapshot.secrets.length <= initialSecretCount) return false;
          afterMemberNote = snapshot;
          return true;
        },
        {
          timeout: 180_000,
          intervals: [1000, 3000],
          message: "The member's new item did not reach the shared Resource",
        }
      )
      .toBe(true);
    if (!afterMemberNote)
      throw new Error("The member's new item did not reach the shared Resource");

    await wake(ownerProfile.page);
    await openVaultView(ownerProfile.page);
    await verifySecureNoteEventually(ownerProfile.page, memberNoteName, memberNoteMarker);
    await verifyLoginPassword(ownerProfile.page, loginName, ownerLoginMarker);

    const beforeOwnerEdit = await readRemote(ownerClient, resourceId);
    await editSecureNote(ownerProfile.page, noteName, convergedNoteMarker);
    await expect
      .poll(
        async () => {
          const snapshot = await readRemote(ownerClient, resourceId);
          return changedSecretCiphertext(beforeOwnerEdit, snapshot);
        },
        {
          timeout: 180_000,
          intervals: [1000, 3000],
          message: "The owner's note edit did not change the shared Resource",
        }
      )
      .toBe(true);
    await wake(memberProfile.page);
    await verifySecureNoteEventually(memberProfile.page, noteName, convergedNoteMarker);
    await verifySecureNoteEventually(memberProfile.page, memberNoteName, memberNoteMarker);
    log("converged note rows", { secrets: afterMemberNote.secrets.length });

    await memberProfile.page
      .getByRole("button", { name: "Lock vault", exact: true })
      .filter({ visible: true })
      .click();
    await expect(
      memberProfile.page.getByRole("heading", { name: "Unlock Password Manager" })
    ).toBeVisible();
    await expect(
      memberProfile.page.getByRole("button", { name: noteName, exact: true })
    ).toHaveCount(0);
    await unlockExistingVault(
      memberProfile.page,
      passwordManagerOrigin,
      vaultName,
      memberMasterPassword
    );
    await openSelectedVault(memberProfile.page, memberVault);

    await openSelectedVault(memberProfile.page, vaultName);
    const first = ownerProfile.page;
    const second = memberProfile.page;
    const third = restored.page;
    const settings = `${passwordManagerOrigin}/settings`;
    for (const page of [first, second]) {
      await page.getByRole("link", { name: "Settings", exact: true }).click();
      await page.locator("summary").filter({ hasText: "Use a sync code instead" }).click();
    }
    await first.getByRole("button", { name: "Create a new room" }).click();
    await expect(first.getByText("Device sync is on.")).toBeVisible();
    await second.getByRole("button", { name: "I have a sync code" }).click();
    await second.getByLabel("Sync code").fill(await first.getByLabel("Sync code").inputValue());
    await second.getByRole("button", { name: "Join this room" }).click();
    await expect(second.getByText("Device sync is on.")).toBeVisible();
    await first.getByRole("button", { name: "Add a device" }).click();
    await second.goto(await first.getByLabel("Invitation link").inputValue());
    await first.getByRole("button", { name: "Confirm device" }).click();
    const directComplete = second.getByText("Direct sync complete", { exact: true });
    await expect(directComplete).toBeVisible({ timeout: 45_000 });

    const storageSocket = `${nodeOrigin.replace(/^https/, "wss")}/storage/sync/ws`;
    const blockedStorage = new Set([memberProfile.context]);
    let blockedOwner = 0;
    await ownerProfile.context.routeWebSocket(storageSocket, (socket) => {
      blockedOwner++;
      void socket.close();
    });
    await memberProfile.context.routeWebSocket(storageSocket, (socket) => {
      if (blockedStorage.has(memberProfile.context)) void socket.close();
      else socket.connectToServer();
    });
    // Reload to discard any existing Storage connections and leave the receiving vault locked.
    await second.goto("about:blank");
    await first.goto(passwordManagerOrigin);
    await unlockExistingVault(first, passwordManagerOrigin, vaultName, masterPassword);
    const directNote = `Direct handoff ${randomUUID()}`;
    const directBody = `direct-secret-${randomUUID()}`;
    const beforeHandoff = await readRemote(ownerClient, resourceId);
    await openNewSecureNote(first);
    await saveNewSecureNote(first, directNote, directBody);
    await expect.poll(() => blockedOwner).toBeGreaterThan(0);
    await second.goto(settings);
    await expect(second.getByRole("link", { name: "Back to vault selector" })).toBeVisible();
    await expect(directComplete).toBeVisible({ timeout: 45_000 });
    expect((await readRemote(ownerClient, resourceId)).secrets).toHaveLength(
      beforeHandoff.secrets.length
    );
    await second.getByRole("link", { name: "Back to vault selector" }).click();
    await unlockExistingVault(second, passwordManagerOrigin, vaultName, memberMasterPassword);
    await verifySecureNoteEventually(second, directNote, directBody);
    await expect(third.getByRole("button", { name: directNote, exact: true })).toHaveCount(0);

    log("handoff", "only the member reconnects to Storage; the third profile has no Room");
    await first.goto("about:blank");
    blockedStorage.delete(memberProfile.context);
    await second.evaluate(() => dispatchEvent(new Event("online")));
    await expect
      .poll(async () => (await readRemote(ownerClient, resourceId)).secrets.length, {
        timeout: 60_000,
      })
      .toBe(beforeHandoff.secrets.length + 1);
    await wake(third);
    await verifySecureNoteEventually(third, directNote, directBody);

    log(
      "reverse handoff",
      "Storage reaches the member, then direct sync reaches the blocked owner"
    );
    const reverseBody = `reverse-secret-${randomUUID()}`;
    await editSecureNote(third, directNote, reverseBody);
    await wake(second);
    await verifySecureNoteEventually(second, directNote, reverseBody);
    await second.goto("about:blank");
    await Promise.all([first, second].map((page) => page.goto(settings)));
    await expect(first.getByText("Direct sync complete", { exact: true })).toBeVisible({
      timeout: 45_000,
    });
    await first.getByRole("link", { name: "Back to vault selector" }).click();
    await unlockExistingVault(first, passwordManagerOrigin, vaultName, masterPassword);
    await verifySecureNoteEventually(first, directNote, reverseBody);

    await second.getByRole("link", { name: "Back to vault selector" }).click();
    await unlockExistingVault(second, passwordManagerOrigin, vaultName, memberMasterPassword);

    log("merge", "the two Users write offline and the three profiles converge");
    const offlineNotes = [
      [`Offline owner ${randomUUID()}`, `offline-owner-secret-${randomUUID()}`],
      [`Offline member ${randomUUID()}`, `offline-member-secret-${randomUUID()}`],
    ] as const;
    await Promise.all([first, second].map(openNewSecureNote));
    await first.context().setOffline(true);
    await second.context().setOffline(true);
    await saveNewSecureNote(first, ...offlineNotes[0]);
    await saveNewSecureNote(second, ...offlineNotes[1]);
    await expect(first.getByRole("button", { name: offlineNotes[1][0], exact: true })).toHaveCount(
      0
    );
    await expect(second.getByRole("button", { name: offlineNotes[0][0], exact: true })).toHaveCount(
      0
    );
    await Promise.all([first, second].map((page) => page.context().setOffline(false)));
    await Promise.all([first, second].map((page) => page.goto(settings)));
    for (const page of [first, second]) {
      await expect(page.getByText("Direct sync complete", { exact: true })).toBeVisible({
        timeout: 45_000,
      });
      await page.getByRole("link", { name: "Back to vault selector" }).click();
      await unlockExistingVault(
        page,
        passwordManagerOrigin,
        vaultName,
        page === first ? masterPassword : memberMasterPassword
      );
    }
    await expect
      .poll(async () => (await readRemote(ownerClient, resourceId)).secrets.length, {
        timeout: 60_000,
      })
      .toBe(beforeHandoff.secrets.length + 3);
    await wake(third);
    for (const page of [first, second, third]) {
      for (const [name, body] of offlineNotes) {
        await verifySecureNoteEventually(page, name, body);
        await expect(page.getByRole("button", { name, exact: true })).toHaveCount(1);
      }
      await verifySecureNoteEventually(page, directNote, reverseBody);
      await expect(page.getByRole("button", { name: directNote, exact: true })).toHaveCount(1);
    }
    expect((await ownerClient.findSqlDatabaseByCreationKey("password-manager.vault"))?.id).toBe(
      resourceId
    );

    const snapshot = await readRemote(ownerClient, resourceId);
    for (const row of snapshot.secrets) assertEnvelope(text(row, "ciphertext"), text(row, "nonce"));
    const secrets = [
      ownerLoginMarker,
      ownerNoteMarker,
      memberNoteMarker,
      convergedNoteMarker,
      directBody,
      reverseBody,
      ...offlineNotes.map(([, body]) => body),
      masterPassword,
      memberMasterPassword,
      ownerPassword,
      memberPassword,
    ];
    const persisted = await persistenceFiles(shareDataRoot);
    expect(persisted.length).toBeGreaterThan(0);
    for (const secret of secrets) {
      expect(JSON.stringify(snapshot)).not.toContain(secret);
      expect(persisted.some((file) => file.includes(secret))).toBe(false);
    }
    expect(await ownerClient.listOwnedResourceGrants("sql", resourceId)).toMatchObject([
      { memberSubject, role: "read-write", state: "claimed" },
    ]);
  } catch (cause) {
    if (owner) {
      log("owner page failures", owner.failures);
      log("owner page", await bodyText(owner.page));
    }
    if (member) {
      log("member page failures", member.failures);
      log("member page", await bodyText(member.page));
    }
    log("share failure", cause instanceof Error ? cause.message : String(cause));
    throw cause;
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => {})));
  }
});
