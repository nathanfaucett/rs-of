import { expect, type Page } from "@playwright/test";

export async function setUpMasterPassword(page: Page, password: string) {
  await expect(page.getByRole("heading", { name: "Create master password" })).toBeVisible({
    timeout: 60_000,
  });
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByLabel("Confirm master password", { exact: true }).fill(password);
  await page.getByRole("button", { name: "Create master password", exact: true }).click();
}

export async function createNamedVault(
  page: Page,
  name: string,
  kind: "local" | "account" = "local"
) {
  await page
    .getByRole("button", {
      name: kind === "local" ? "Create new vault" : "Create account vault",
      exact: true,
    })
    .click();
  await expect(page.getByLabel("Vault name", { exact: true })).toBeVisible();
  await expect(page.locator('input[type="password"]')).toHaveCount(0);
  await page.getByLabel("Vault name", { exact: true }).fill(name);
  await page.getByRole("button", { name: "Create vault", exact: true }).click();
}

export async function unlockProfile(page: Page, password: string) {
  await expect(page.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible({
    timeout: 60_000,
  });
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByRole("button", { name: "Unlock", exact: true }).click();
}
