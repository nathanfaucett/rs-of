import { expect, test } from "@playwright/test";

test("signed-out startup reports readiness, not a reconnect", async ({ page, context }) => {
  await page.goto("/");
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  const reconnect = page.getByText("Back online", { exact: true });
  await expect(reconnect).toHaveCount(0);

  await context.setOffline(true);
  await expect(page.getByText(/^Network is offline/)).toBeVisible();
  await context.setOffline(false);
  await expect(reconnect).toBeVisible();
});

test("signed-out startup reports a service worker registration failure", async ({ page }) => {
  // Service worker script requests are not intercepted by Playwright routing.
  await page.addInitScript(() => {
    ServiceWorkerContainer.prototype.register = async () => {
      throw new DOMException("Registration denied", "SecurityError");
    };
  });
  await page.goto("/");
  await expect(page.getByText(/^Local storage is denied/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Create new vault" })).toBeVisible();
});

test("a logged-out user can unlock a local vault after an offline reload", async ({
  page,
  context,
}) => {
  const password = "synthetic-offline-master";
  await page.goto("/");
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "Sync and device settings" })).toBeVisible();
  await page.getByRole("button", { name: "Create new vault" }).click();
  await page.getByLabel("Vault name").fill("Offline vault");
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByLabel("Confirm password").fill(password);
  await page.getByRole("button", { name: "Create vault", exact: true }).click();

  await page.getByRole("button", { name: "New item", exact: true }).click();
  await page.getByRole("menuitem", { name: "New secure note" }).click();
  await page.getByRole("textbox", { name: "Name", exact: true }).fill("Offline note");
  await page.getByLabel("Notes", { exact: true }).fill("Saved without a network");
  await page.getByRole("button", { name: "Create item" }).click();
  await expect(page.getByRole("button", { name: "Offline note", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Lock vault" }).click();
  await expect(page).toHaveURL("/");

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("link", { name: "Sync and device settings" })).toBeVisible();
  await expect(page.getByText("Offline note", { exact: true })).toBeHidden();
  await page.getByRole("button", { name: "Offline vault", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Unlock vault: Offline vault" })).toBeVisible();
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByRole("button", { name: "Unlock", exact: true }).click();
  await page.getByRole("button", { name: "Offline note", exact: true }).click();
  await page.getByRole("button", { name: "Show Notes", exact: true }).click();
  await expect(page.getByText("Saved without a network", { exact: true })).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  const navigation = page.getByRole("navigation", { name: "Main navigation" });
  await expect(navigation.getByRole("link", { name: "Vault", exact: true })).toHaveAttribute(
    "aria-current",
    "page"
  );
  await navigation.getByRole("link", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("link", { name: "Sign in to sync" })).toBeVisible();
});

test("transfers Bitwarden JSON through the unlocked local vault", async ({ page, context }) => {
  test.setTimeout(60_000);
  const password = "synthetic-transfer-master";
  await page.goto("/");
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await context.setOffline(true);
  await page.getByRole("button", { name: "Create new vault" }).click();
  await page.getByLabel("Vault name").fill("Transfer vault");
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByLabel("Confirm password").fill(password);
  await page.getByRole("button", { name: "Create vault", exact: true }).click();
  await page.getByRole("link", { name: "Import", exact: true }).click();

  const input = page.getByLabel("Bitwarden file");
  const importButton = page.getByRole("button", { name: "Import items", exact: true });
  const folder = { id: "folder-id", name: "Example folder" };
  const item = {
    folderId: folder.id,
    type: 1,
    name: "Imported login",
    login: { username: "example", password: "synthetic-password" },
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
    page.getByText("Invalid or unsupported Bitwarden data at item 2. No items were imported.")
  ).toBeVisible();
  await upload([folder], [item, ...typed]);
  await expect(page.getByText("Import complete: 4 items, 1 folder.")).toBeVisible();

  await page.getByRole("link", { name: "Back to vault", exact: true }).click();
  await page.getByRole("link", { name: "Import", exact: true }).click();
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
  await expect(page).toHaveURL("/");
  await page.getByRole("button", { name: "Transfer vault", exact: true }).click();
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByRole("button", { name: "Unlock", exact: true }).click();
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  await page.getByRole("link", { name: "Export vault", exact: true }).click();
  const exportPassword = page.getByLabel("Vault master password", { exact: true });
  const downloadButton = page.getByRole("button", { name: "Download unencrypted export" });
  const downloads: string[] = [];
  page.on("download", (download) => downloads.push(download.suggestedFilename()));

  await expect(exportPassword).toHaveAttribute("required", "");
  await exportPassword.fill("wrong-transfer-master");
  await downloadButton.click();
  await expect(page.getByRole("alert")).toHaveText(
    "Could not confirm your vault master password. Check the password and try again."
  );
  expect(downloads).toEqual([]);

  await page.getByLabel("File format").selectOption("csv");
  await exportPassword.fill(password);
  await downloadButton.click();
  await expect(page.getByRole("alert")).toContainText("CSV supports only logins and secure notes");
  expect(downloads).toEqual([]);

  await page.getByLabel("File format").selectOption("json");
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
        login: expect.objectContaining(item.login),
        folderId: exported.folders[0].id,
      }),
      expect.objectContaining({ type: 2, name: "CSV note", folderId: exported.folders[0].id }),
      ...typed.map((item) => expect.objectContaining({ ...item, folderId: null })),
    ])
  );
  expect(downloads).toEqual(["bitwarden-export.json"]);
  await expect(exportPassword).toBeEmpty();

  const filePassword = "synthetic-export-password";
  await page.getByLabel("File format").selectOption("encrypted");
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
    await expect(destination.getByText("Offline ready", { exact: true })).toBeVisible();
    await clean.setOffline(true);
    await destination.getByRole("button", { name: "Create new vault" }).click();
    await destination.getByLabel("Vault name").fill("Clean recovery vault");
    await destination.getByLabel("Master password", { exact: true }).fill(password);
    await destination.getByLabel("Confirm password").fill(password);
    await destination.getByRole("button", { name: "Create vault", exact: true }).click();
    await destination.getByRole("link", { name: "Import", exact: true }).click();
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
    await expect(
      destination.getByText("Wrong export password or damaged Bitwarden file.")
    ).toBeVisible();
    await importPassword.fill(filePassword);
    await restore.click();
    await expect(destination.getByText("Import complete: 5 items, 1 folder.")).toBeVisible();
    await destination.getByRole("link", { name: "Back to vault", exact: true }).click();
    for (const { name } of [item, ...typed]) {
      await expect(destination.getByText(name, { exact: true }).first()).toBeVisible();
    }
  } finally {
    await clean.close();
  }
});
