import { expect, type Locator, type Page, test } from "@playwright/test";
import { retryFailedCallback } from "../../../tests/callback.js";
import { failNextSave } from "../../../tests/local-save-fault.js";
import { checkSettingsWithoutServer } from "../../../tests/no-server.js";
import { checkDamagedShell, checkOfflineRoutes } from "./offline-routes.js";
import { createNamedVault, setUpMasterPassword, unlockProfile } from "./vault-flow.js";

test("signed-out startup reports readiness, not a reconnect", async ({ page, context }) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await expect(page.getByText("Ready for offline use", { exact: true })).toBeVisible();
  const reconnect = page.getByText("Back online", { exact: true });
  await expect(reconnect).toHaveCount(0);

  await context.setOffline(true);
  await expect(page.getByText("Network offline", { exact: true })).toBeVisible();
  await context.setOffline(false);
  await expect(reconnect).toBeVisible();
});

/** Reloads and waits until the page has asked the worker about its cache and had time to report it. */
async function reloadAndCheckOffline(page: Page) {
  await page.reload();
  await page.waitForFunction(() => document.documentElement.dataset["offlineChecked"] === "true");
}

/** Marks the page when the worker answers its offline check. */
function markOfflineCheck() {
  const postMessage = ServiceWorker.prototype.postMessage;
  ServiceWorker.prototype.postMessage = function (
    this: ServiceWorker,
    message: unknown,
    options?: StructuredSerializeOptions
  ) {
    const { port1, port2 } = new MessageChannel();
    postMessage.call(this, message, options);
    port1.onmessage = () =>
      setTimeout(() => {
        document.documentElement.dataset["offlineChecked"] = "true";
      }, 500);
    postMessage.call(this, message, { transfer: [port2] });
  } as typeof postMessage;
}

test("offline readiness is announced once, and problems are announced each time", async ({
  page,
}) => {
  const ready = page.getByText("Ready for offline use", { exact: true });
  await page.addInitScript(markOfflineCheck);
  await page.goto("/");
  await expect(ready).toBeVisible();

  await reloadAndCheckOffline(page);
  // Check at once: a retried check would pass after the message expires.
  expect(await ready.count()).toBe(0);

  await page.evaluate(async () => {
    for (const name of await caches.keys()) {
      const cache = await caches.open(name);
      for (const asset of await cache.keys()) {
        if (asset.url.endsWith(".png")) await cache.delete(asset);
      }
    }
  });
  for (let load = 0; load < 2; load += 1) {
    await reloadAndCheckOffline(page);
    await expect(page.getByText("Offline assets missing", { exact: true })).toBeVisible();
    expect(await ready.count()).toBe(0);
  }

  await page.addInitScript(() => {
    const register = ServiceWorkerContainer.prototype.register;
    ServiceWorkerContainer.prototype.register = async function (...args) {
      const registration = await register.apply(this, args);
      Object.defineProperty(registration, "waiting", { value: registration.active });
      return registration;
    };
  });
  for (let load = 0; load < 2; load += 1) {
    await page.reload();
    await expect(page.getByText("Offline update ready", { exact: true })).toBeVisible();
  }
});

test("every app route opens and reloads offline", async ({ page, context }) => {
  await checkOfflineRoutes(page, context);
});

test("a damaged offline copy explains recovery on every route", async ({ page }) => {
  await checkDamagedShell(page);
});

test("offline setup failure keeps local data and explains how to retry", async ({ page }) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  const password = "synthetic-recovery-master";
  await setUpMasterPassword(page, password);
  await createNamedVault(page, "Recovered vault");
  await expect(page.getByRole("button", { name: "New item" })).toBeVisible();

  await page.addInitScript(() => {
    ServiceWorkerContainer.prototype.register = async () => {
      throw new DOMException("Registration denied", "SecurityError");
    };
  });
  await page.reload();
  await expect(
    page.getByText(/^Local storage is denied.*reload to retry.*Do not clear existing vault data/)
  ).toBeVisible();
  await page.reload();
  await expect(page.getByText("Offline setup failed", { exact: true })).toBeVisible();
  await expect(page.getByText("Back online", { exact: true })).toHaveCount(0);
  await unlockProfile(page, password);
  await expect(page.getByRole("button", { name: "New item" })).toBeVisible();
});

test("a logged-out user can unlock a local vault after an offline reload", async ({
  page,
  context,
}) => {
  const password = "synthetic-offline-master";
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await expect(page.getByRole("link", { name: "Sync and devices" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Create master password" })).toBeVisible();
  await expect(
    page.getByRole("button", { name: /^(Create new vault|Create account vault)$/ })
  ).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Your vaults" })).toHaveCount(0);
  await page.getByRole("button", { name: "Show confirmation password" }).click();
  const confirmation = page.getByLabel("Confirm master password", { exact: true });
  await expect(confirmation).toHaveAttribute("type", "text");
  await expect(page.getByLabel("Master password", { exact: true })).toHaveAttribute(
    "type",
    "password"
  );
  await page.getByRole("button", { name: "Hide confirmation password" }).click();
  await expect(confirmation).toHaveAttribute("type", "password");
  await setUpMasterPassword(page, password);
  await createNamedVault(page, "Offline vault");

  await page.getByRole("button", { name: "New item", exact: true }).click();
  await page.getByRole("menuitem", { name: "New secure note" }).click();
  await page.getByRole("textbox", { name: "Name", exact: true }).fill("Offline note");
  await page.getByLabel("Notes", { exact: true }).fill("Saved without a network");
  await page.evaluate(failNextSave, { database: "password-manager.vault", commit: true });
  await page.getByRole("button", { name: "Create item" }).click();
  await expect(page.getByRole("button", { name: "Offline note", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Offline note", exact: true }).click();
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.getByRole("button", { name: "Show Notes", exact: true }).click();
  await page.getByLabel("Notes", { exact: true }).fill("Recovered edit");
  await page.evaluate(failNextSave, { database: "password-manager.vault", commit: true });
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(page.getByRole("button", { name: "Save changes" })).toHaveCount(0);
  await page.getByRole("button", { name: "Offline note", exact: true }).click();
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.getByRole("button", { name: "Show Notes", exact: true }).click();
  await page.getByLabel("Notes", { exact: true }).fill("Unconfirmed draft");
  await page.evaluate(failNextSave, { database: "password-manager.vault", commit: false });
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(page.getByText(/^Save is unconfirmed/)).toBeVisible();
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(page.getByText(/^Save is unconfirmed/)).toBeVisible();
  await expect(page.getByLabel("Notes", { exact: true })).toHaveValue("Unconfirmed draft");
  page.once("dialog", (dialog) => dialog.accept());
  await page.getByRole("button", { name: "Lock vault" }).click();
  await expect(page).toHaveURL(/\/\?return=/);

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("link", { name: "Sync and devices" })).toBeVisible();
  await expect(page.getByText("Offline note", { exact: true })).toBeHidden();
  await unlockProfile(page, password);
  await page.getByRole("link", { name: "Vault", exact: true }).click();
  await page.getByRole("button", { name: "Offline note", exact: true }).click();
  await page.getByRole("button", { name: "Show Notes", exact: true }).click();
  await expect(page.getByText("Recovered edit", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.getByRole("button", { name: "Show Notes", exact: true }).click();
  await page.getByLabel("Notes", { exact: true }).fill("Commit confirmed after lock");
  await page.evaluate(failNextSave, {
    database: "password-manager.vault",
    commit: true,
    holdResult: true,
  });
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-test-commit-held", "true");
  page.once("dialog", (dialog) => dialog.accept());
  await page.getByRole("button", { name: "Lock vault" }).click();
  await expect(page).toHaveURL(/\/\?return=/);
  await page.evaluate(() => window.dispatchEvent(new Event("release-test-commit")));
  await expect(page.getByText("Commit confirmed after lock", { exact: true })).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
  await unlockProfile(page, password);
  await page.getByRole("link", { name: "Vault", exact: true }).click();
  await page.getByRole("button", { name: "Offline note", exact: true }).click();
  await page.getByRole("button", { name: "Show Notes", exact: true }).click();
  await expect(page.getByText("Commit confirmed after lock", { exact: true })).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  const navigation = page.getByRole("navigation", { name: "Main navigation" });
  await expect(navigation.getByRole("link", { name: "Vault", exact: true })).toHaveAttribute(
    "aria-current",
    "page"
  );
  await navigation.getByRole("link", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("button", { name: "Sign in to sync" })).toBeVisible();
});

test("transfers Bitwarden JSON through the unlocked local vault", async ({ page, context }) => {
  test.setTimeout(60_000);
  const password = "synthetic-transfer-master";
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  await setUpMasterPassword(page, password);
  await createNamedVault(page, "Transfer vault");
  await page
    .getByRole("navigation", { name: "Main navigation" })
    .getByText("Tools", { exact: true })
    .click();
  await page.getByRole("link", { name: "Import items", exact: true }).click();

  await expect(page.getByRole("heading", { level: 1, name: "Import items" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Import items" })).toHaveCount(1);
  await expect(page.getByLabel("File format")).toHaveValue("json");
  const input = page.getByLabel("Bitwarden file");
  const importButton = page.getByRole("button", { name: "Import items", exact: true });
  const folder = { id: "folder-id", name: "Example folder" };
  const item = {
    folderId: folder.id,
    type: 1,
    name: "Imported login",
    login: {
      username: "example",
      password: "synthetic-password",
      fido2Credentials: [
        {
          credentialId: "f1a021a3-019c-4a16-8415-ddc6e8756e30",
          keyType: "public-key",
          keyAlgorithm: "ECDSA",
          keyCurve: "P-256",
          keyValue: "synthetic-passkey-private-material",
          rpId: "example.test",
          userHandle: "ZXhhbXBsZQ",
          userName: "example",
          counter: "0",
          rpName: "Example",
          userDisplayName: "Example User",
          discoverable: "true",
          creationDate: "2026-01-01T00:00:00.000Z",
        },
      ],
    },
  };
  const typed = [
    { type: 3, name: "Imported card", card: { number: "0000000000000000", code: "001" } },
    { type: 4, name: "Imported identity", identity: { firstName: "Example", ssn: "000-00-0000" } },
    { type: 5, name: "Imported SSH key", sshKey: { privateKey: "synthetic\nprivate key" } },
  ];
  async function upload(folders: (typeof folder)[], items: unknown[]) {
    await input.setInputFiles({
      name: "personal-vault.json",
      mimeType: "application/json",
      buffer: Buffer.from(JSON.stringify({ folders, items })),
    });
    await importButton.click();
  }

  await upload(
    [{ ...folder, name: "Must not create folder" }],
    [
      { ...item, name: "Must not write" },
      { ...typed[0], card: { unknown: "must not discard" } },
    ]
  );
  await expect(
    page.getByText(
      "Invalid or unsupported Bitwarden data at item 2 (card[unknown field]). No items were imported."
    )
  ).toBeVisible();
  await expect(input).toBeFocused();
  await upload([folder], [item, ...typed]);
  await expect(page.getByText("Import complete: 4 items, 1 folder.")).toBeVisible();
  await expect(importButton).toBeFocused();

  await page.getByRole("link", { name: "Back to vault", exact: true }).click();
  await page.getByRole("button", { name: item.name, exact: true }).click();
  await page.getByRole("button", { name: "Edit", exact: true }).last().click();
  const editedName = "Edited login with passkey";
  await page.getByLabel("Name", { exact: true }).fill(editedName);
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(page.getByRole("button", { name: editedName, exact: true })).toBeVisible();
  await page
    .getByRole("navigation", { name: "Main navigation" })
    .getByText("Tools", { exact: true })
    .click();
  await page.getByRole("link", { name: "Import items", exact: true }).click();
  await page.getByLabel("Folder for unfiled items (optional)").selectOption({ label: folder.name });
  await page.getByLabel("File format").selectOption("csv");
  await page.getByLabel("Import from").selectOption("paste");
  await page
    .getByLabel("Vault data")
    .fill(
      "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,,note,CSV note,synthetic note,,,,,,"
    );
  await importButton.click();
  await expect(page.getByText("Import complete: 1 item, 0 folders.")).toBeVisible();
  await expect(page.getByLabel("Vault data")).toBeEmpty();

  await page.getByRole("button", { name: "Lock vault" }).last().click();
  await expect(page).toHaveURL(/\/\?return=/);
  await unlockProfile(page, password);
  await page.getByRole("link", { name: "Export vault", exact: true }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Export vault" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Export vault" })).toHaveCount(1);
  const exportPassword = page.getByLabel("Vault master password", { exact: true });
  const downloadButton = page.getByRole("button", { name: "Download unencrypted export" });
  const downloads: string[] = [];
  page.on("download", (download) => downloads.push(download.suggestedFilename()));

  const format = page.getByLabel("File format");
  const warning = page.getByText("Anyone who opens this file can read your passwords");
  await expect(format).toHaveValue("encrypted");
  await expect(page.getByRole("button", { name: "Download encrypted export" })).toBeVisible();
  await expect(warning).toHaveCount(0);
  await format.selectOption("json");
  await expect(warning).toBeVisible();

  await expect(exportPassword).toHaveAttribute("required", "");
  await exportPassword.fill("wrong-transfer-master");
  await downloadButton.click();
  await expect(exportPassword).toHaveAccessibleDescription(
    "Could not confirm your vault master password. Check the password and try again."
  );
  await expect(exportPassword).toBeFocused();
  expect(downloads).toEqual([]);

  await format.selectOption("csv");
  await expect(warning).toBeVisible();
  await exportPassword.fill(password);
  await downloadButton.click();
  await expect(page.getByRole("alert")).toContainText("CSV supports only logins and secure notes");
  expect(downloads).toEqual([]);

  await format.selectOption("json");
  await exportPassword.fill(password);
  const [download] = await Promise.all([page.waitForEvent("download"), downloadButton.click()]);
  expect(download.suggestedFilename()).toBe("bitwarden-export.json");
  const stream = await download.createReadStream();
  const chunks = [];
  for await (const chunk of stream) chunks.push(chunk);
  const exported = JSON.parse(Buffer.concat(chunks).toString("utf8"));
  expect(exported.folders).toEqual([{ id: expect.any(String), name: folder.name }]);
  expect(exported.items).toHaveLength(5);
  expect(exported.items).toEqual(
    expect.arrayContaining([
      expect.objectContaining({
        ...item,
        name: editedName,
        login: expect.objectContaining(item.login),
        folderId: exported.folders[0].id,
      }),
      expect.objectContaining({ type: 2, name: "CSV note", folderId: exported.folders[0].id }),
      ...typed.map((item) => expect.objectContaining({ ...item, folderId: null })),
    ])
  );
  expect(downloads).toEqual(["bitwarden-export.json"]);
  await expect(exportPassword).toBeEmpty();
  await expect(downloadButton).toBeFocused();

  const filePassword = "synthetic-export-password";
  await format.selectOption("encrypted");
  await expect(warning).toHaveCount(0);
  await page.getByLabel("Export password", { exact: true }).fill(filePassword);
  await page.getByLabel("Confirm export password").fill(filePassword);
  await exportPassword.fill(password);
  const [encrypted] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("button", { name: "Download encrypted export" }).click(),
  ]);
  const encryptedChunks = [];
  for await (const chunk of await encrypted.createReadStream()) encryptedChunks.push(chunk);
  const encryptedFile = Buffer.concat(encryptedChunks);
  expect(encryptedFile.toString()).not.toContain("synthetic-password");
  expect(encryptedFile.toString()).not.toContain("synthetic-passkey-private-material");
  expect(JSON.parse(encryptedFile.toString())).toMatchObject({
    encrypted: true,
    passwordProtected: true,
  });
  await expect(page.getByLabel("Export password", { exact: true })).toBeEmpty();

  const clean = await page.context().browser()?.newContext();
  if (!clean) throw new Error("A clean browser context is required");
  try {
    const destination = await clean.newPage();
    await destination.goto(new URL("/", page.url()).href);
    await destination.waitForFunction(() => navigator.serviceWorker.controller !== null);
    await clean.setOffline(true);
    await setUpMasterPassword(destination, password);
    await createNamedVault(destination, "Clean recovery vault");
    await destination
      .getByRole("navigation", { name: "Main navigation" })
      .getByText("Tools", { exact: true })
      .click();
    await destination.getByRole("link", { name: "Import items", exact: true }).click();
    await destination.getByLabel("File format").selectOption("encrypted");
    await destination.getByLabel("Bitwarden file").setInputFiles({
      name: "bitwarden-encrypted.json",
      mimeType: "application/json",
      buffer: encryptedFile,
    });
    const importPassword = destination.getByLabel("Export password", { exact: true });
    const restore = destination.getByRole("button", { name: "Import items", exact: true });
    await importPassword.fill("wrong-export-password");
    await restore.click();
    await expect(importPassword).toHaveAccessibleDescription(
      /Wrong export password or damaged Bitwarden file\./
    );
    await expect(importPassword).toBeFocused();
    await importPassword.fill(filePassword);
    await restore.click();
    await expect(destination.getByText("Import complete: 5 items, 1 folder.")).toBeVisible();
    await destination.getByRole("link", { name: "Back to vault", exact: true }).click();
    for (const { name } of [{ name: editedName }, ...typed]) {
      await expect(destination.getByText(name, { exact: true }).first()).toBeVisible();
    }
  } finally {
    await clean.close();
  }
});

async function startLargeImport(page: Page, count: number) {
  await page.goto("/");
  await setUpMasterPassword(page, largeImportPassword);
  await createNamedVault(page, "Large import vault");
  await openImport(page);
  await uploadLogins(page, count);
}

async function openImport(page: Page) {
  await page
    .getByRole("navigation", { name: "Main navigation" })
    .getByText("Tools", { exact: true })
    .click();
  await page.getByRole("link", { name: "Import items", exact: true }).click();
}

async function uploadLogins(page: Page, count: number) {
  const items = Array.from({ length: count }, (_, index) => ({
    type: 1,
    name: `Login ${index}`,
    login: { username: `user-${index}`, password: "synthetic-password" },
  }));
  await page.getByLabel("Bitwarden file").setInputFiles({
    name: "large-vault.json",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify({ folders: [], items })),
  });
  await page.getByRole("button", { name: "Import items", exact: true }).click();
}

const largeImportPassword = "synthetic-large-import-master";

test("a large import shows its progress and stays responsive", async ({ page }) => {
  test.setTimeout(120_000);
  await startLargeImport(page, 150);
  await page.evaluate(() => {
    const announced: string[] = [];
    const status = document.querySelector("form [role=status]");
    if (!status) throw new Error("The form has no status region");
    new MutationObserver(() => announced.push(status.textContent ?? "")).observe(status, {
      characterData: true,
      childList: true,
      subtree: true,
    });
    Object.assign(window, { announced });
  });

  const progress = page.getByRole("progressbar", { name: /^Saving [\d,]+ of 150 items…$/ });
  await expect(progress).toHaveAttribute("max", "150");
  const saved = async () => Number(await progress.getAttribute("value"));
  const first = await saved();
  await expect.poll(saved).toBeGreaterThan(first);

  // The page still handles input while it saves the items.
  await page.getByRole("button", { name: "Lock vault" }).last().focus();
  await page.keyboard.press("Tab");
  await expect(progress).toBeVisible();

  await expect(page.getByText("Import complete: 150 items, 0 folders.")).toBeVisible({
    timeout: 90_000,
  });
  await expect(page.getByRole("progressbar")).toHaveCount(0);
  const announced = await page.evaluate(
    () => (window as unknown as { announced: string[] }).announced
  );
  expect(announced.some((text) => /^Saving [\d,]+ of 150 items…$/.test(text))).toBe(true);
  expect(announced.length).toBeLessThan(40);
});

test("leaving an import asks first, and a lock during it adds nothing", async ({ page }) => {
  test.setTimeout(120_000);
  await startLargeImport(page, 400);
  const progress = page.getByRole("progressbar", { name: /^Saving/ });
  await expect(progress).toBeVisible();

  const dialogs: string[] = [];
  page.on("dialog", async (dialog) => {
    dialogs.push(dialog.type());
    await dialog.dismiss();
  });
  await page.getByRole("link", { name: "Back to vault", exact: true }).click();
  await expect.poll(() => dialogs).toEqual(["confirm"]);
  await expect(page).toHaveURL(/\/tools\/import$/);
  await page.evaluate(() => location.reload());
  await expect.poll(() => dialogs).toEqual(["confirm", "beforeunload"]);
  await expect(progress).toBeVisible();

  await page.getByRole("button", { name: "Lock vault" }).last().click();
  await unlockProfile(page, largeImportPassword);
  expect(dialogs).toHaveLength(2);
  await expect(page).toHaveURL(/\/tools\/import$/);
  await page.getByRole("link", { name: "Back to vault", exact: true }).click();
  await expect(page.getByRole("button", { name: "New item", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Login \d/ })).toHaveCount(0);

  // The vault still accepts an import after the stopped one.
  await openImport(page);
  await uploadLogins(page, 1);
  await expect(page.getByText("Import complete: 1 item, 0 folders.")).toBeVisible();
  await page.getByRole("link", { name: "Back to vault", exact: true }).click();
  await expect(page.getByRole("button", { name: /^Login \d/ })).toHaveCount(1);
});

test("scrolls vault items without moving search or filters", async ({ page }) => {
  await page.goto("/");
  await setUpMasterPassword(page, "synthetic-scroll-vault");
  await createNamedVault(page, "Scrollable vault");
  await expect(page.getByRole("link", { name: "Import items", exact: true })).toHaveCount(0);
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("link", { name: "Export vault", exact: true })).toHaveCount(0);
  await page
    .getByRole("navigation", { name: "Main navigation" })
    .getByText("Tools", { exact: true })
    .click();
  await expect(page.getByRole("link", { name: "Password generator", exact: true })).toBeVisible();
  await page.getByRole("link", { name: "Import items", exact: true }).click();
  await page.getByLabel("Bitwarden file").setInputFiles({
    name: "notes.json",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        items: Array.from({ length: 30 }, (_, index) => ({
          name: `Note ${index + 1}`,
          type: 2,
          secureNote: { type: 0 },
        })),
      })
    ),
  });
  await page.getByRole("button", { name: "Import items", exact: true }).click();
  await expect(page.getByText("Import complete: 30 items, 0 folders.")).toBeVisible();
  await page.getByRole("link", { name: "Back to vault", exact: true }).click();

  const folders = page.getByRole("region", { name: "Folders", exact: true });
  await folders.getByRole("button", { name: "New folder" }).click();
  await folders.getByLabel("Folder name").fill("Folder to edit");
  await folders.getByRole("button", { name: "Save folder" }).click();
  const folderMenu = folders.getByRole("button", { name: "Actions for Folder to edit" });
  const rename = page.getByRole("menuitem", { name: "Rename folder" });
  const folderRow = folders.getByRole("button", { name: "Folder to edit", exact: true });
  const rowBounds = await folderRow.boundingBox();
  await folderMenu.click();
  await rename.click({ trial: true });
  expect(await folderRow.boundingBox()).toEqual(rowBounds);
  await page.getByRole("searchbox", { name: "Search items" }).click();
  await expect(rename).toBeHidden();
  await folderMenu.press("ArrowDown");
  await expect(rename).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(rename).toBeHidden();
  await expect(folderMenu).toBeFocused();
  await folderMenu.click();
  await rename.click();
  const renameDialog = page.getByRole("dialog", { name: "Rename folder" });
  await expect(renameDialog).toBeVisible();
  await renameDialog.getByLabel("Folder name").fill("Renamed folder");
  await renameDialog.getByRole("button", { name: "Save folder" }).click();
  await expect(renameDialog).toBeHidden();
  await folders.getByRole("button", { name: "Actions for Renamed folder" }).click();
  await page.getByRole("menuitem", { name: "Delete folder", exact: true }).click();
  const deleteDialog = page.getByRole("dialog", { name: "Delete folder" });
  await expect(deleteDialog).toContainText("Renamed folder");
  await deleteDialog.getByRole("button", { name: "Confirm folder delete" }).click();
  await expect(deleteDialog).toBeHidden();
  await expect(folders.getByRole("button", { name: "Renamed folder", exact: true })).toHaveCount(0);
  await expect(folders.getByRole("button", { name: "All items", exact: true })).toHaveAttribute(
    "aria-pressed",
    "true"
  );

  const results = page.getByRole("region", { name: "Vault results" });
  const search = page.getByRole("searchbox", { name: "Search items", exact: true });
  await expect(
    page
      .getByRole("complementary", { name: "Filters" })
      .getByText("Folders are not nested. Folders can share a name.")
  ).toBeVisible();
  await expect(results.getByText("Folders are not nested.", { exact: false })).toHaveCount(0);
  await expect(results.getByText("30 items found.", { exact: true })).toBeVisible();
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 740 });
    const filters =
      width === 390
        ? page.getByText("Filters and sort", { exact: true })
        : page.getByText("All types", { exact: true }).filter({ visible: true });
    await expect(filters).toBeInViewport();
    await results.evaluate((region) => region.scrollTo(0, 0));
    const before = await search.boundingBox();
    const bounds = await results.boundingBox();
    if (!bounds) throw new Error("Expected a visible item list");
    await page.mouse.move(bounds.x + bounds.width / 2, bounds.y + 8);
    await page.mouse.wheel(0, 450);
    await expect.poll(() => results.evaluate((region) => region.scrollTop)).toBeGreaterThan(0);
    const main = await page.getByRole("main").boundingBox();
    if (!main) throw new Error("Expected a visible main region");
    expect(bounds.y + bounds.height).toBeLessThanOrEqual(main.y + main.height);
    expect(await page.getByRole("main").evaluate((region) => region.scrollTop)).toBe(0);
    expect(await search.boundingBox()).toEqual(before);
    await expect(filters).toBeInViewport();
  }
});

test("a vault with 1,000 items renders only the rows near the view", async ({ page }) => {
  test.setTimeout(300_000);
  const total = 1_000;
  const longName = `Login 0500 ${"with a long name ".repeat(12)}`.trim();
  await page.goto("/");
  await setUpMasterPassword(page, "synthetic-large-vault");
  await createNamedVault(page, "Large vault");
  await page
    .getByRole("navigation", { name: "Main navigation" })
    .getByText("Tools", { exact: true })
    .click();
  await page.getByRole("link", { name: "Import items", exact: true }).click();
  await page.getByLabel("Bitwarden file").setInputFiles({
    name: "logins.json",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        items: Array.from({ length: total }, (_, index) => {
          const number = String(index + 1).padStart(4, "0");
          return {
            name: number === "0500" ? longName : `Login ${number}`,
            type: 1,
            login: { username: `user-${number}`, password: `synthetic-${number}` },
          };
        }),
      })
    ),
  });
  await page.getByRole("button", { name: "Import items", exact: true }).click();
  await expect(page.getByText("Import complete: 1000 items, 0 folders.")).toBeVisible({
    timeout: 240_000,
  });
  await page.getByRole("link", { name: "Back to vault", exact: true }).click();

  const results = page.getByRole("region", { name: "Vault results" });
  const rows = page.getByRole("list", { name: "Items", exact: true }).getByRole("listitem");
  const search = page.getByRole("searchbox", { name: "Search items" });
  const item = (name: string) => page.getByRole("button", { name, exact: true });
  const count = results.getByText(/^\d+ items? found\.$/);

  async function expectFewRows() {
    await expect(rows.first()).toBeVisible();
    expect(await rows.count()).toBeLessThan(40);
  }

  async function expectNoOverlap() {
    await expect
      .poll(async () => {
        const boxes = await rows.evaluateAll((elements) =>
          elements
            .map((element) => element.getBoundingClientRect())
            .map(({ top, bottom }) => ({ top, bottom }))
        );
        return boxes.every(({ top }, index) => {
          const previous = boxes[index - 1];
          return !previous || previous.bottom <= top + 1;
        });
      })
      .toBe(true);
  }

  await expect(count).toHaveText("1000 items found.");
  await expect(count).toHaveAttribute("aria-live", "polite");
  await expectFewRows();
  await expect(rows.first()).toHaveAttribute("aria-posinset", "1");
  await expect(rows.first()).toHaveAttribute("aria-setsize", String(total));

  for (const width of [1280, 390, 320]) {
    await page.setViewportSize({ width, height: 740 });
    await search.fill("login 0");
    await expect(count).toHaveText("999 items found.");
    await expectFewRows();
    await search.fill("long name");
    await expect(count).toHaveText("1 item found.");
    await expect(rows).toHaveCount(1);
    const name = await item(longName).getByText(longName).boundingBox();
    const row = await rows.boundingBox();
    if (!name || !row) throw new Error("Expected a visible row");
    expect(name.y).toBeGreaterThanOrEqual(row.y);
    expect(name.y + name.height).toBeLessThanOrEqual(row.y + row.height);
    expect(name.x + name.width).toBeLessThanOrEqual(width);
    await search.fill("");
    await expect(count).toHaveText("1000 items found.");
    await expectFewRows();

    // The Tab key goes to rows that the list did not render before.
    await results.evaluate((region) => region.scrollTo(0, 0));
    await expect(item("Login 0001")).toBeInViewport();
    await item("Login 0001").focus();
    for (let index = 0; index < 60; index += 1) await page.keyboard.press("Tab");
    await expect(item("Login 0016")).toBeFocused();
    await expect(item("Login 0016")).toBeInViewport({ ratio: 1 });
    await expectNoOverlap();
    await page.keyboard.press("Shift+Tab");
    await expect(item("Edit: Login 0015")).toBeFocused();

    // The end of the list, and then the row with the long name.
    await results.evaluate((region) => region.scrollTo(0, region.scrollHeight));
    await expect(async () => {
      await results.evaluate((region) => region.scrollTo(0, region.scrollHeight));
      await expect(item("Login 1000")).toBeInViewport({ ratio: 1, timeout: 500 });
    }).toPass();
    await expectFewRows();
    await expectNoOverlap();
    // A row keeps focus when it scrolls out of the view.
    await expect(item("Edit: Login 0015")).toBeFocused();

    // Focus returns to an item that scrolled out of the view while its details were open.
    await item("Login 1000").press("Enter");
    await expect(page.getByRole("heading", { name: "Login 1000", exact: true })).toBeFocused();
    if (width === 1280) {
      await results.evaluate((region) => region.scrollTo(0, 0));
      await expect(item("Login 0001")).toBeInViewport();
    }
    await page.getByRole("button", { name: "Close details", exact: true }).click();
    await expect(item("Login 1000")).toBeFocused();
    await expect(item("Login 1000")).toBeInViewport({ ratio: 1 });
    await expectFewRows();

    // The list does not go back to the closed item when the User does something else immediately.
    await item("Login 1000").press("Enter");
    await expect(page.getByRole("heading", { name: "Login 1000", exact: true })).toBeFocused();
    await page.getByRole("button", { name: "Close details", exact: true }).click();
    await expect(item("Login 1000")).toBeFocused();
    await search.fill("login 0");
    await expect(count).toHaveText("999 items found.");
    await results.evaluate((region) => region.scrollTo(0, 0));
    await item("Login 0001").focus();
    for (let index = 0; index < 60; index += 1) await page.keyboard.press("Tab");
    await expect(item("Login 0016")).toBeFocused();
    await expect(item("Login 0016")).toBeInViewport({ ratio: 1 });
    await search.fill("");
    await expect(count).toHaveText("1000 items found.");

    // Search while the details are open removes the item. Focus then returns to it after a clear.
    if (width === 1280) {
      await item("Login 0016").press("Enter");
      await search.fill("user-0002");
      await expect(rows).toHaveCount(1);
      await search.fill("");
      await results.evaluate((region) => region.scrollTo(0, region.scrollHeight));
      await page.getByRole("button", { name: "Close details", exact: true }).click();
      await expect(item("Login 0016")).toBeFocused();
      await expect(item("Login 0016")).toBeInViewport({ ratio: 1 });
    }
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)
    ).toBe(true);
  }

  // A reload opens the item again before the list renders its row. Focus still returns to that row.
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 740 });
    await search.fill("login 0700");
    await item("Login 0700").click();
    await expect(page.getByRole("heading", { name: "Login 0700", exact: true })).toBeFocused();
    await page.reload();
    await unlockProfile(page, "synthetic-large-vault");
    await expect(page.getByRole("heading", { name: "Login 0700", exact: true })).toBeFocused();
    await page.goBack();
    await expect(count).toHaveText("1000 items found.");
    await expect(item("Login 0700")).toBeFocused();
    await expect(item("Login 0700")).toBeInViewport({ ratio: 1 });
    await expectFewRows();
    await expectNoOverlap();
  }
});

test("one offline unlock opens two local vaults until the session locks", async ({
  page,
  context,
}) => {
  const password = "synthetic-local-profile-master";
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const masterPassword = page.getByLabel("Master password", { exact: true });
  async function addNote(name: string) {
    await button("New item").click();
    await page.getByRole("menuitem", { name: "New secure note" }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill(name);
    await button("Create item").click();
    await expect(button(name)).toBeVisible();
  }

  await page.clock.install();
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  await setUpMasterPassword(page, password);
  await createNamedVault(page, "Personal vault");
  await addNote("Personal note");

  await button("Switch vault").click();
  await createNamedVault(page, "Work vault");
  await addNote("Work note");
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  await page.getByRole("link", { name: "Security", exact: true }).click();
  await page.getByLabel("Lock after inactivity").selectOption("1");
  await button("Save lock settings").click();
  await expect(page.getByText("Lock settings saved.")).toBeVisible();
  await expect(button("Personal note")).toHaveCount(0);

  await button("Switch vault").click();
  await button("Personal vault").click();
  await expect(button("Personal note")).toBeVisible();
  await expect(button("Work note")).toHaveCount(0);
  await button("New item").click();
  await page.getByRole("menuitem", { name: "New secure note" }).click();
  await page.getByLabel("Notes", { exact: true }).fill("Unsaved secret draft");
  await page.getByRole("textbox", { name: "Name", exact: true }).fill("Uncommitted note");
  await page.evaluate(() => {
    const encrypt = crypto.subtle.encrypt.bind(crypto.subtle);
    let release: () => void;
    const pending = new Promise<void>((resolve) => {
      release = resolve;
    });
    window.addEventListener("release-test-encryption", () => release(), { once: true });
    crypto.subtle.encrypt = async (...args) => {
      document.documentElement.dataset["testEncrypting"] = "true";
      await pending;
      crypto.subtle.encrypt = encrypt;
      return encrypt(...args);
    };
  });
  await button("Create item").click();
  await expect(page.locator("html")).toHaveAttribute("data-test-encrypting", "true");
  await button("Lock vault").last().click();
  await page.evaluate(() => window.dispatchEvent(new Event("release-test-encryption")));
  await expect(page).toHaveURL(/\/\?return=/);
  await expect(page.getByLabel("Notes", { exact: true })).toHaveCount(0);
  await expect(button("Work vault")).toHaveCount(0);
  await unlockProfile(page, password);
  await button("Work vault").click();
  await page.getByRole("link", { name: "Vault", exact: true }).click();
  await expect(button("Work note")).toBeVisible();

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page).toHaveURL("/");
  await expect(button("Personal vault")).toHaveCount(0);
  await unlockProfile(page, password);
  await button("Personal vault").click();
  await expect(button("Personal note")).toBeVisible();
  await expect(button("Uncommitted note")).toHaveCount(0);
  await page.clock.fastForward(45_000);
  // Programmatic navigation and status checks must not count as user activity.
  await button("Switch vault").dispatchEvent("click");
  await button("Work vault").dispatchEvent("click");
  await expect(button("Work note")).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await page.clock.fastForward(15_000);
  await expect(page).toHaveURL("/");
  await expect(button("Work note")).toHaveCount(0);
  await expect(button("Personal vault")).toHaveCount(0);
  await expect(masterPassword).toBeVisible();
});

test("unlock opens the only vault and lists two or more vaults", async ({ page, context }) => {
  const password = "synthetic-only-vault-master";
  const button = (name: string) => page.getByRole("button", { name, exact: true });

  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  await setUpMasterPassword(page, password);
  await createNamedVault(page, "Only vault");
  await expect(button("New item")).toBeVisible();

  await page.goto("/");
  const master = page.getByLabel("Master password", { exact: true });
  await master.fill("wrong-only-vault-master");
  await button("Unlock").press("Enter");
  await expect(master).toHaveAccessibleDescription(/^Wrong master password\./);
  await expect(master).toBeFocused();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await master.fill(password);
  await expect(master).not.toHaveAttribute("aria-invalid");
  await master.press("Enter");
  await expect(page).toHaveURL("/vault");
  await expect(button("New item")).toBeVisible();

  await button("Switch vault").click();
  await expect(page.getByRole("heading", { name: "Switch vault" })).toBeVisible();
  await expect(button("Only vault")).toBeVisible();
  await createNamedVault(page, "Second vault");
  await expect(page).toHaveURL("/vault");

  await page.goto("/");
  await unlockProfile(page, password);
  await expect(page.getByRole("heading", { name: "Your vaults" })).toBeFocused();
  await expect(button("Only vault")).toBeEnabled();
  await button("Second vault").click();
  await expect(page).toHaveURL("/vault");
});

test("a vault that is only on this device says so until the User dismisses it", async ({
  page,
  context,
}) => {
  test.setTimeout(60_000);
  const password = "synthetic-local-only-master";
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  // The first time is an announcement. After that, the same element is only content.
  const results = page.getByRole("region", { name: "Vault results" });
  const notice = results
    .getByRole("status")
    .or(results.getByRole("note"))
    .filter({ hasText: "This vault is only on this device" });
  async function addNote(name: string) {
    await button("New item").click();
    await page.getByRole("menuitem", { name: "New secure note" }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill(name);
    await button("Create item").click();
    await button("Close details").click();
    await expect(button(name)).toBeVisible();
  }

  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  await page.reload();
  await expect(page.getByText(/data stays on this device.*cannot be reset/)).toBeVisible();
  await setUpMasterPassword(page, password);
  await createNamedVault(page, "First vault");
  await expect(page.getByText("No items yet.")).toBeVisible();
  await expect(notice).toHaveCount(0);
  await addNote("First note");
  await expect(notice).toBeVisible();
  const search = page.getByRole("searchbox", { name: "Search items" });
  await notice.evaluate((element) => {
    element.dataset["mounted"] = "true";
  });
  await search.fill("First");
  await expect(notice).toHaveCount(0);
  await search.fill("");
  await expect(notice).toBeVisible();
  await expect(notice).toHaveAttribute("data-mounted", "true");
  await expect(notice).toHaveRole("note");

  await page.setViewportSize({ width: 390, height: 400 });
  for (const [link, path, target] of [
    ["Export this vault", "/tools/export", "Export vault"],
    ["Add a device", "/settings#devices", "Sync with your devices"],
    ["Connect a server", "/settings#sync-server", "Sync Server"],
  ] as const) {
    await notice.getByRole("link", { name: link, exact: true }).click();
    await expect(page).toHaveURL(path);
    await expect(page.getByRole("heading", { name: target, exact: true })).toBeInViewport();
    await page.goBack();
    await expect(notice).toBeVisible();
  }

  for (const width of [1280, 390, 320]) {
    await page.setViewportSize({ width, height: 740 });
    for (const control of [
      button("New item"),
      page.getByRole("searchbox", { name: "Search items" }),
      button("First note"),
      button("Edit: First note"),
    ]) {
      await control.click({ trial: true });
    }
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)
    ).toBe(true);
  }

  await notice.getByRole("button", { name: "Dismiss", exact: true }).press("Enter");
  await expect(notice).toHaveCount(0);
  await expect(page.getByRole("searchbox", { name: "Search items" })).toBeFocused();
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await unlockProfile(page, password);
  await expect(button("First note")).toBeVisible();
  await expect(notice).toHaveCount(0);

  await button("Switch vault").click();
  await createNamedVault(page, "Second vault");
  await addNote("Second note");
  await expect(notice).toBeVisible();
  await button("Switch vault").click();
  await button("First vault").click();
  await expect(button("First note")).toBeVisible();
  await expect(notice).toHaveCount(0);
});

test("one sync status in words opens the sync settings on every layout", async ({ page }) => {
  await page.goto("/");
  await setUpMasterPassword(page, "synthetic-status-master");
  await createNamedVault(page, "Status vault");
  const status = page.getByRole("link", { name: "Sync status: Only on this device", exact: true });
  const words = status.getByText("Only on this device");

  for (const width of [1280, 390, 320]) {
    await page.setViewportSize({ width, height: 800 });
    await page.getByRole("link", { name: "Vault", exact: true }).click();
    await expect(status).toHaveCount(1);
    await expect(words).toBeInViewport({ ratio: 1 });
    await expect(page.getByRole("button", { name: "Lock vault" })).toBeInViewport({ ratio: 1 });
    await status.focus();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/\/settings$/);
    await expect(page.getByRole("status", { name: "Server sync: Off" })).toBeVisible();
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)
    ).toBe(true);
  }

  await page.setViewportSize({ width: 1280, height: 800 });
  await page.getByRole("button", { name: "Collapse sidebar" }).click();
  await expect(status).toHaveCount(1);
});

test("sync status and the local-only notice wait until the sync bindings are known", async ({
  page,
}) => {
  await page.goto("/");
  await setUpMasterPassword(page, "synthetic-unknown-master");
  await createNamedVault(page, "Unknown vault");
  await page.getByRole("button", { name: "New item", exact: true }).click();
  await page.getByRole("menuitem", { name: "New secure note" }).click();
  await page.getByRole("textbox", { name: "Name", exact: true }).fill("Unknown note");
  await page.getByRole("button", { name: "Create item", exact: true }).click();
  await expect(page.getByRole("link", { name: "Sync status: Only on this device" })).toBeVisible();

  // The saved device binding never answers.
  await page.addInitScript(() => {
    const open = IDBFactory.prototype.open;
    IDBFactory.prototype.open = function (name, version) {
      if (name !== "password-manager.peer") return open.call(this, name, version);
      return new EventTarget() as IDBOpenDBRequest;
    };
  });
  await page.reload();
  await unlockProfile(page, "synthetic-unknown-master");
  await expect(
    page.getByRole("link", { name: "Sync status: Checking sync", exact: true })
  ).toBeVisible();
  await expect(page.getByText("Only on this device")).toHaveCount(0);
  await expect(page.getByText("This vault is only on this device")).toHaveCount(0);
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("status", { name: "Device sync: Checking…" })).toBeVisible();
});

test("a page opened while locked returns after unlock", async ({ page, context }) => {
  test.setTimeout(60_000);
  const password = "synthetic-return-master";
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const name = page.getByRole("textbox", { name: "Name", exact: true });
  async function unlockVault(vault: string) {
    await unlockProfile(page, password);
    await button(vault).click();
  }

  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  await setUpMasterPassword(page, password);
  await createNamedVault(page, "Return vault");
  await button("New item").click();
  await page.getByRole("menuitem", { name: "New secure note" }).click();
  await name.fill("Return note");
  await button("Create item").click();
  await button("Return note").click();
  await button("Edit").click();
  await expect(name).toHaveValue("Return note");
  const editUrl = page.url();

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await unlockProfile(page, password);
  await expect(page).toHaveURL(editUrl);
  await expect(name).toHaveValue("Return note");

  // A locked session keeps the page but not the draft, also after a reload of the unlock page.
  await name.fill("Discarded draft");
  await button("Lock vault").last().click();
  await expect(page.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
  await page.reload();
  await unlockProfile(page, password);
  await expect(page).toHaveURL(editUrl);
  await expect(name).toHaveValue("Return note");

  // The item is not in the vault that the User chooses.
  await button("Switch vault").click();
  await createNamedVault(page, "Other vault");
  await expect(page).toHaveURL("/vault");
  await context.setOffline(false);
  await page.goto(editUrl);
  await unlockVault("Other vault");
  await expect(page).toHaveURL("/vault");
  await expect(page.getByRole("alert")).toContainText("Item not found");

  for (const path of ["/trash", "/tools/import", "/tools/export", "/vault/new?kind=card"]) {
    await page.goto(path);
    await unlockVault("Return vault");
    await expect(page).toHaveURL(path);
  }
  await button("Lock vault").last().click();
  await unlockVault("Return vault");
  await expect(page).toHaveURL("/vault/new?kind=card");

  for (const address of [
    "https://example.com/vault",
    "//example.com/vault",
    "/callback",
    "/none",
    "/vault/%E0%A4%A",
  ]) {
    await page.goto(`/?return=${encodeURIComponent(address)}`);
    await unlockVault("Return vault");
    await expect(page).toHaveURL("/vault");
  }
});

test("an unknown page keeps the app layout and links to the vault and Settings", async ({
  page,
}) => {
  await page.goto("/no-such-page");
  await expect(page.getByRole("heading", { level: 1, name: "Page not found" })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Main navigation" })).toBeVisible();
  const main = page.getByRole("main");
  await expect(main.getByRole("link", { name: "Open Settings" })).toHaveAttribute(
    "href",
    "/settings"
  );
  await main.getByRole("link", { name: "Open vault" }).click();
  await expect(page.getByRole("heading", { name: "Create master password" })).toBeVisible();
});

test("a page that fails to render keeps the app layout", async ({ page }) => {
  await page.addInitScript(() => {
    Math.log2 = () => {
      throw new Error("Synthetic render failure");
    };
  });
  await page.goto("/tools/generate");
  await expect(
    page.getByRole("heading", { level: 1, name: "This page could not open" })
  ).toBeVisible();
  await expect(page.getByText("Synthetic render failure")).toHaveCount(0);
  await page.getByRole("main").getByRole("link", { name: "Open Settings" }).click();
  await expect(page).toHaveURL("/settings");
  await expect(page.getByRole("heading", { level: 1, name: "Settings" })).toBeVisible();
});

test("Settings without a server is calm, and a saved server can be checked and removed", async ({
  page,
}) => {
  await checkSettingsWithoutServer(page);
});

test("failed callback allows one retry and a return to local work", async ({ page }) => {
  await retryFailedCallback(page, "password-manager");
  await page.getByRole("link", { name: "Continue with local vaults" }).click();
  await expect(page.getByRole("heading", { name: "Create master password" })).toBeVisible();
  await page.goto("/settings");
  await expect(page.getByText(/Signing in does not upload your local vault/)).toBeVisible();
});

test("each Settings section has its own address", async ({ page, context }) => {
  const sections = page.getByRole("navigation", { name: "Settings sections" });
  const section = (name: string) => sections.getByRole("link", { name, exact: true });
  await page.goto("/settings/security");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await expect(section("Security")).toHaveAttribute("aria-current", "page");
  await expect(page.getByText("Unlock and open a vault to change these settings.")).toBeVisible();
  await expect(page.getByLabel("Lock after inactivity")).toHaveCount(0);

  await page.goto("/settings/sharing");
  await expect(section("Sharing")).toHaveAttribute("aria-current", "page");
  await expect(page.getByText("Unlock and open the vault you want to share.")).toBeVisible();

  await page.goto("/");
  await setUpMasterPassword(page, "synthetic-settings-master");
  await createNamedVault(page, "Settings vault");
  await context.setOffline(true);
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  await expect(page).toHaveURL("/settings");
  await expect(section("Sync and devices")).toHaveAttribute("aria-current", "page");
  await expect(page.getByRole("button", { name: "Add a device" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Sign in to sync" })).toBeVisible();
  await expect(page.getByLabel("Current master password")).toHaveCount(0);

  await section("Security").click();
  await expect(page).toHaveURL("/settings/security");
  await expect(page).toHaveTitle("Security settings | Password Manager");
  await expect(page.getByRole("heading", { level: 1 })).toHaveCount(1);
  await expect(page.getByLabel("Lock after inactivity")).toBeVisible();
  await expect(page.getByLabel("Current master password")).toBeVisible();
  const color = (name: string) =>
    page
      .getByRole("main")
      .getByRole("button", { name, exact: true })
      .evaluate((element) => getComputedStyle(element).backgroundColor);
  expect(await color("Lock vault")).toBe(await color("Save lock settings"));

  await section("Sharing").click();
  await expect(page).toHaveURL("/settings/sharing");
  await expect(page.getByText(/^Sign in to your server before you share this vault/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Invite member" })).toHaveCount(0);
  await page.goBack();
  await expect(page).toHaveURL("/settings/security");
  await expect(section("Security")).toHaveAttribute("aria-current", "page");
  await page.goBack();
  await expect(page).toHaveURL("/settings");
  await expect(section("Sync and devices")).toHaveAttribute("aria-current", "page");

  await section("Security").click();
  await page.getByRole("main").getByRole("button", { name: "Lock vault", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
});

test("master password mismatch focuses the confirmation field", async ({ page }) => {
  await page.goto("/");
  await page.getByLabel("Master password", { exact: true }).fill("synthetic-mismatch-master");
  const confirm = page.getByLabel("Confirm master password", { exact: true });
  await confirm.fill("different-password");
  await page.getByRole("button", { name: "Create master password" }).click();
  await expect(confirm).toBeFocused();
  await expect(confirm).toHaveId("confirm");
  await expect(confirm).toHaveAccessibleDescription("The passwords do not match.");
  await page.getByRole("link", { name: /Skip to/ }).press("Enter");
  await expect(page.getByRole("main")).toBeFocused();
});

test("the vault keeps its place while the User opens and edits items", async ({ page }) => {
  test.setTimeout(120_000);
  const password = "synthetic-place-master";
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const heading = (name: string) => page.getByRole("heading", { name, exact: true });
  const name = page.getByRole("textbox", { name: "Name", exact: true });
  const list = page.getByRole("list", { name: "Items", exact: true });
  const search = page.getByRole("searchbox", { name: "Search items" });
  const folder = page
    .getByRole("region", { name: "Folders" })
    .getByRole("button", { name: "Work", exact: true });
  const type = page.locator('input[name="item-type"][value="secureNote"]');
  const sort = page.getByLabel("Order by");
  const itemUrl = /\/vault\?item=[0-9a-f-]+$/;

  async function expectPlace() {
    await expect(search).toHaveValue("shared");
    await expect(folder).toHaveAttribute("aria-pressed", "true");
    await expect(type).toBeChecked();
    await expect(sort).toHaveValue("nameAsc");
    await expect(list.getByRole("listitem")).toHaveCount(2);
  }

  await page.goto("/");
  await setUpMasterPassword(page, password);
  await createNamedVault(page, "Place vault");
  await button("New folder").click();
  await page.getByLabel("Folder name").fill("Work");
  await button("Save folder").click();
  for (const value of ["Shared one", "Shared two", "Private"]) {
    await button("New item").click();
    await page.getByRole("menuitem", { name: "New secure note" }).click();
    await name.fill(value);
    await button("Create item").click();
    await expect(heading(value)).toBeFocused();
    await expect(page).toHaveURL(itemUrl);
    await page.getByLabel("Move to folder").selectOption({ label: "Work" });
    await button("Move item").click();
    await expect(page.getByText("Item moved.")).toBeVisible();
    await expect(button("Move item")).toBeFocused();
  }
  // One Back closes the details, also after more than one item was open.
  await button("Shared one").click();
  await expect(heading("Shared one")).toBeFocused();
  await page.goBack();
  await expect(page).toHaveURL("/vault");
  await expect(button("Shared one")).toBeFocused();

  await search.fill("shared");
  await folder.click();
  await type.check();
  await sort.selectOption("nameAsc");
  await expectPlace();

  await button("Shared one").click();
  await button("Edit").click();
  await button("Cancel").click();
  await expect(heading("Shared one")).toBeFocused();
  await expectPlace();
  await button("Edit").click();
  await name.fill("Shared first");
  // The notices of the new items must go away first, so that only this save can show one.
  const saved = page.getByRole("status").filter({ hasText: "Item saved" });
  await expect(saved).toHaveCount(0);
  await button("Save changes").click();
  await expect(heading("Shared first")).toBeFocused();
  await expect(saved).toBeVisible();
  await expect(page).toHaveURL(itemUrl);
  await expectPlace();
  await button("Close details").click();
  await expect(page).toHaveURL("/vault");
  await expect(button("Shared first")).toBeFocused();
  await expectPlace();

  // The Edit action of the list opens the details after save and the list after cancel.
  await button("Edit: Shared two").click();
  await button("Cancel").click();
  await expect(page).toHaveURL("/vault");
  await expectPlace();
  await button("Edit: Shared two").click();
  await button("Save changes").click();
  await expect(heading("Shared two")).toBeFocused();
  await expectPlace();

  await page.setViewportSize({ width: 390, height: 844 });
  await expect(list).toBeHidden();
  await page.goBack();
  await expect(page).toHaveURL("/vault");
  await expect(button("Shared two")).toBeFocused();
  await button("Shared two").click();
  await expect(list).toBeHidden();
  const openUrl = page.url();

  // Lock ends the filters. The open item stays in the URL, and Back still returns to the list.
  await page.reload();
  await expect(search).toHaveCount(0);
  await unlockProfile(page, password);
  await expect(page).toHaveURL(openUrl);
  await expect(heading("Shared two")).toBeFocused();
  await button("Close details").click();
  await expect(page).toHaveURL("/vault");
  await expect(button("Shared two")).toBeFocused();
  await search.fill("shared");
  await button("Shared two").click();
  await button("Lock vault").click();
  await unlockProfile(page, password);
  await expect(page).toHaveURL(openUrl);
  await expect(search).toHaveValue("");

  // An editor that reloads adds no second entry for the same item.
  await button("Edit").click();
  await expect(name).toHaveValue("Shared two");
  await page.reload();
  await unlockProfile(page, password);
  await button("Save changes").click();
  await expect(heading("Shared two")).toBeFocused();
  await page.goBack();
  await expect(page).toHaveURL("/vault");
  await expect(list.getByRole("listitem")).toHaveCount(3);

  // The open item goes to Trash, and its old address explains why it does not open.
  const trash = page
    .getByRole("region", { name: "Private", exact: true })
    .getByRole("button", { name: "Move to Trash", exact: true });
  const confirmTrash = page
    .getByRole("dialog")
    .getByRole("button", { name: "Move to Trash", exact: true });
  await button("Private").click();
  await trash.click();
  await page.evaluate(failNextSave, { database: "password-manager.vault", commit: false });
  await confirmTrash.click();
  await expect(page.getByRole("alert").filter({ hasText: "Action failed" })).toBeInViewport();
  await expect(heading("Private")).toBeVisible();
  await expect(trash).toBeFocused();
  await trash.click();
  await expect(confirmTrash).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL("/vault");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(button("Private")).toBeFocused();
  await button("Private").click();
  await trash.click();
  await confirmTrash.click();
  await expect(page.getByText("Moved to Trash.")).toBeVisible();
  await expect(page).toHaveURL("/vault");
  await expect(search).toBeFocused();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await page.goto("/vault?item=unknown");
  await unlockProfile(page, password);
  await expect(page).toHaveURL("/vault");
  await expect(page.getByRole("alert")).toContainText("Item not found");
});

type StorageAnswer = "granted" | "refused" | "error" | "unsupported" | "pending";

/** Controls the browser's answer. The request count survives a reload. */
async function answerStorageRequests(page: Page, answer: StorageAnswer) {
  await page.addInitScript((value) => {
    if (value === "unsupported") {
      Object.defineProperty(Navigator.prototype, "storage", { value: undefined });
      return;
    }
    const requests = () => Number(localStorage.getItem("test-storage-requests"));
    StorageManager.prototype.persisted = async () => value === "granted" && requests() > 0;
    StorageManager.prototype.persist = async () => {
      localStorage.setItem("test-storage-requests", String(requests() + 1));
      if (value === "error") throw new TypeError("Storage request failed");
      if (value === "pending") return new Promise<boolean>(() => {});
      return value === "granted";
    };
  }, answer);
}

const storageRequests = (page: Page) =>
  page.evaluate(() => Number(localStorage.getItem("test-storage-requests")));

for (const { answer, afterReload } of [
  { answer: "granted", afterReload: 1 },
  { answer: "refused", afterReload: 2 },
] as const) {
  test(`a ${answer} persistent storage request is made once in each page session`, async ({
    page,
  }) => {
    const password = "synthetic-storage-master";
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await answerStorageRequests(page, answer);
    await page.goto("/");
    await setUpMasterPassword(page, password);
    await expect(button("Create new vault")).toBeVisible();
    expect(await storageRequests(page)).toBe(0);

    await createNamedVault(page, "First vault");
    await expect(button("New item")).toBeVisible();
    await expect.poll(() => storageRequests(page)).toBe(1);
    await button("Switch vault").click();
    await createNamedVault(page, "Second vault");
    await expect(button("New item")).toBeVisible();
    expect(await storageRequests(page)).toBe(1);

    await page.reload();
    await unlockProfile(page, password);
    await button("First vault").click();
    await expect(button("New item")).toBeVisible();
    await expect.poll(() => storageRequests(page)).toBe(afterReload);
    await button("Switch vault").click();
    await button("Second vault").click();
    await expect(button("New item")).toBeVisible();
    expect(await storageRequests(page)).toBe(afterReload);
  });
}

for (const answer of ["refused", "error", "unsupported", "pending"] as const) {
  test(`vault actions work when the persistent storage answer is ${answer}`, async ({ page }) => {
    const errors: Error[] = [];
    page.on("pageerror", (error) => errors.push(error));
    const password = "synthetic-storage-master";
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await answerStorageRequests(page, answer);
    await page.goto("/");
    await setUpMasterPassword(page, password);
    await createNamedVault(page, "Local vault");
    await button("New item").click();
    await page.getByRole("menuitem", { name: "New secure note" }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Kept note");
    await button("Create item").click();
    await expect(button("Kept note")).toBeVisible();
    expect(await storageRequests(page)).toBe(answer === "unsupported" ? 0 : 1);

    await page.reload();
    await unlockProfile(page, password);
    await expect(button("Kept note")).toBeVisible();
    expect(errors).toEqual([]);
  });
}

test("notifications leave the main action and search usable", async ({ page, context }) => {
  const notice = page.getByRole("status").filter({ hasText: "Network offline" });
  /** Shows a notification, then checks that a pointer can reach each control under it. */
  async function expectReachable(...controls: Locator[]) {
    await context.setOffline(true);
    await expect(notice).toBeVisible();
    for (const control of controls) await control.click({ trial: true, timeout: 2_000 });
    await expect(notice).toBeVisible();
    await notice.getByRole("button", { name: "Dismiss notification" }).click();
    await expect(notice).toHaveCount(0);
    await context.setOffline(false);
  }
  const sizes = [
    { width: 1280, height: 720 },
    { width: 390, height: 664 },
  ];

  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  for (const size of sizes) {
    await page.setViewportSize(size);
    await expectReachable(
      page.getByLabel("Master password", { exact: true }),
      page.getByRole("button", { name: "Create master password", exact: true })
    );
  }
  await setUpMasterPassword(page, "synthetic-notice-master");
  await createNamedVault(page, "Notice vault");
  for (const size of sizes) {
    await page.setViewportSize(size);
    await expectReachable(
      page.getByRole("searchbox", { name: "Search items" }),
      page.getByRole("button", { name: "New item", exact: true })
    );
  }
  await page.getByRole("button", { name: "New item", exact: true }).click();
  await page.getByRole("menuitem", { name: "New login" }).click();
  for (const size of sizes) {
    await page.setViewportSize(size);
    await expectReachable(page.getByRole("button", { name: "Create item", exact: true }));
  }
});

test("setup refuses a weak master password and generates a passphrase offline", async ({
  page,
  context,
}) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  await page.reload();
  const password = page.getByLabel("Master password", { exact: true });
  const confirm = page.getByLabel("Confirm master password", { exact: true });
  const create = page.getByRole("button", { name: "Create master password", exact: true });
  await expect(password).toBeFocused();

  await password.fill("password");
  await confirm.fill("password");
  await create.click();
  await expect(password).toBeFocused();
  await expect(password).toHaveAccessibleDescription(/too short.*at least 12 characters/);

  await password.fill("passwordpassword");
  await confirm.fill("passwordpassword");
  await expect(password).not.toHaveAttribute("aria-invalid");
  await create.click();
  await expect(password).toBeFocused();
  await expect(password).toHaveAccessibleDescription(/Avoid repeated words/);

  await page.getByRole("button", { name: "Generate passphrase" }).click();
  await expect(page.getByText("Save this passphrase")).toBeVisible();
  const passphrase = await password.inputValue();
  expect(passphrase.split(" ")).toHaveLength(6);
  await expect(page.getByText(passphrase, { exact: true })).toBeVisible();
  await expect(confirm).toHaveValue("");
  await confirm.fill(passphrase);
  await create.click();
  await createNamedVault(page, "Passphrase vault");

  await page.getByRole("link", { name: "Settings", exact: true }).click();
  await page.getByRole("link", { name: "Security", exact: true }).click();
  const current = page.getByLabel("Current master password", { exact: true });
  const next = page.getByLabel("New master password", { exact: true });
  const confirmNext = page.getByLabel("Confirm new master password", { exact: true });
  const change = page.getByRole("button", { name: "Change master password", exact: true });
  await current.fill(passphrase);
  await next.fill("Password123!");
  await confirmNext.fill("Password123!");
  await change.click();
  await expect(next).toBeFocused();
  await expect(next).toHaveAccessibleDescription(/similar to a commonly used password/);
  const replacement = "synthetic-replacement-master";
  await next.fill(replacement);
  await confirmNext.fill(replacement);
  await current.fill("wrong-current-master");
  await change.press("Enter");
  await expect(current).toHaveAccessibleDescription(/^Wrong master password\./);
  await expect(current).toBeFocused();
  await current.fill(passphrase);
  await change.press("Enter");
  await expect(page.getByText("Master password changed.", { exact: true })).toBeVisible();
  await expect(next).toHaveValue("");
  await expect(change).toBeFocused();

  await page.goto("/");
  await unlockProfile(page, replacement);
  await expect(page.getByRole("button", { name: "New item" })).toBeVisible();
});
