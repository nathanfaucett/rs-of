import { expect, test } from "@playwright/test";
import { passwordManagerURL } from "./backend.mjs";

test("encrypted backup restores and unlocks in a clean browser profile", async ({ browser }) => {
  const source = await browser.newContext({ acceptDownloads: true });
  const destination = await browser.newContext({ acceptDownloads: true });
  const vaultName = "Backup recovery test vault";
  const masterPassword = "synthetic-backup-master-password";
  const secret = "SYNTHETIC-BACKUP-RECOVERY-SECRET";

  try {
    const page = await source.newPage();
    await page.goto(passwordManagerURL);
    await page.getByRole("button", { name: "Create new vault", exact: true }).click();
    await page.getByLabel("Vault name", { exact: true }).fill(vaultName);
    await page.getByLabel("Master password", { exact: true }).fill(masterPassword);
    await page.getByLabel("Confirm password", { exact: true }).fill(masterPassword);
    await page.getByRole("button", { name: "Create vault", exact: true }).click();
    await expect(page).toHaveURL(`${passwordManagerURL}/vault`);

    await page.getByRole("button", { name: "New item", exact: true }).click();
    await page.getByRole("menuitem", { name: "New login", exact: true }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Recovery login");
    await page.getByLabel("Password", { exact: true }).fill(secret);
    await page.getByLabel("Confirm password", { exact: true }).fill(secret);
    await page.getByRole("button", { name: "Create item", exact: true }).click();
    await expect(page.getByRole("button", { name: "Recovery login", exact: true })).toBeVisible();

    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const download = page.waitForEvent("download");
    await page.getByRole("button", { name: "Download encrypted backup", exact: true }).click();
    const file = await download;
    const stream = await file.createReadStream();
    const chunks: Buffer[] = [];
    for await (const chunk of stream) chunks.push(Buffer.from(chunk));
    const backup = Buffer.concat(chunks).toString("utf8");
    expect(backup).not.toContain(vaultName);
    expect(backup).not.toContain(masterPassword);
    expect(backup).not.toContain(secret);

    const restoredPage = await destination.newPage();
    await restoredPage.goto(passwordManagerURL);
    await restoredPage
      .getByRole("button", { name: "Restore encrypted backup", exact: true })
      .click();
    await restoredPage.getByLabel("Encrypted backup file", { exact: true }).setInputFiles({
      name: "encrypted-backup.json",
      mimeType: "application/json",
      buffer: Buffer.from(backup),
    });
    await restoredPage.getByLabel("Backup master password", { exact: true }).fill("wrong-password");
    await restoredPage.getByRole("button", { name: "Validate backup", exact: true }).click();
    await expect(restoredPage.getByRole("alert")).toContainText(
      "Wrong password or invalid encrypted backup"
    );

    await restoredPage.getByLabel("Backup master password", { exact: true }).fill(masterPassword);
    await restoredPage.getByRole("button", { name: "Validate backup", exact: true }).click();
    const validation = restoredPage
      .getByRole("status")
      .filter({ hasText: `Validated encrypted backup. ID:` });
    await expect(validation).toBeVisible();
    await expect(validation).not.toContainText(vaultName);
    const summary = await validation.innerText();
    const vaultId = /ID: ([0-9a-f-]+)/.exec(summary)?.[1];
    expect(vaultId).toBeTruthy();

    await restoredPage.getByRole("button", { name: "Restore vault", exact: true }).click();
    await expect(
      restoredPage.getByText(new RegExp(`Restore verified. ID: ${vaultId}`))
    ).toBeVisible();
    await expect(restoredPage.getByText(vaultName, { exact: true })).toHaveCount(0);
    await restoredPage.reload();
    await restoredPage
      .getByRole("button", { name: new RegExp(`Encrypted vault.*${vaultId}`) })
      .click();
    await restoredPage.getByLabel("Master password", { exact: true }).fill(masterPassword);
    await restoredPage.getByRole("button", { name: "Unlock", exact: true }).click();
    await expect(restoredPage).toHaveURL(`${passwordManagerURL}/vault`);
    await expect(restoredPage.getByRole("heading", { name: vaultName, exact: true })).toBeVisible();

    await restoredPage.getByRole("button", { name: "Recovery login", exact: true }).click();
    const details = restoredPage.getByRole("region", { name: "Item details" });
    await expect(details.getByText(secret, { exact: true })).toHaveCount(0);
    await details.getByRole("button", { name: "Show Password", exact: true }).click();
    await expect(details.getByText(secret, { exact: true })).toBeVisible();
  } finally {
    await source.close();
    await destination.close();
  }
});
