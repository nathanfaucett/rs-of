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
  const password = "synthetic-transfer-master";
  await page.goto("/");
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await context.setOffline(true);
  await page.getByRole("button", { name: "Create new vault" }).click();
  await page.getByLabel("Vault name").fill("Transfer vault");
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByLabel("Confirm password").fill(password);
  await page.getByRole("button", { name: "Create vault", exact: true }).click();
  await page.getByRole("link", { name: "Settings", exact: true }).click();

  const input = page.getByLabel("Unencrypted Bitwarden JSON file");
  const importButton = page.getByRole("button", { name: "Import Bitwarden JSON" });
  const downloadButton = page.getByRole("button", { name: "Download unencrypted Bitwarden JSON" });
  const consent = page.getByRole("checkbox", { name: "I understand the export is not encrypted." });
  const folder = { id: "folder-id", name: "Example folder" };
  const item = {
    folderId: folder.id,
    type: 1,
    name: "Imported login",
    login: { username: "example", password: "synthetic-password" },
  };
  async function upload(items: unknown[]) {
    await input.setInputFiles({
      name: "personal-vault.json",
      mimeType: "application/json",
      buffer: Buffer.from(JSON.stringify({ encrypted: false, folders: [folder], items })),
    });
    await importButton.click();
  }

  await expect(downloadButton).toBeDisabled();
  await upload([
    { ...item, name: "Must not write" },
    { type: 3, name: "Unsupported card" },
  ]);
  await expect(
    page.getByText("Invalid or unsupported Bitwarden data at item 2. No items were imported.")
  ).toBeVisible();
  await upload([item]);
  await expect(page.getByText("Import complete: 1 item, 1 folder.")).toBeVisible();

  await page.getByRole("button", { name: "Lock vault" }).last().click();
  await expect(downloadButton).toHaveCount(0);
  await page.getByRole("button", { name: "Transfer vault", exact: true }).click();
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByRole("button", { name: "Unlock", exact: true }).click();
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  await consent.check();
  const downloadEvent = page.waitForEvent("download");
  await downloadButton.click();
  const download = await downloadEvent;
  expect(download.suggestedFilename()).toBe("bitwarden-export.json");
  const stream = await download.createReadStream();
  const chunks = [];
  for await (const chunk of stream) chunks.push(chunk);
  const exported = JSON.parse(Buffer.concat(chunks).toString("utf8"));
  expect(exported.folders).toEqual([{ id: expect.any(String), name: folder.name }]);
  expect(exported.items).toHaveLength(1);
  expect(exported.items[0]).toMatchObject({ ...item, folderId: exported.folders[0].id });
  await expect(downloadButton).toBeDisabled();
});
