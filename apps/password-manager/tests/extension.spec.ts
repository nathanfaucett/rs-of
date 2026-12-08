import { createHash } from "node:crypto";
import { resolve } from "node:path";

import { chromium, expect, test } from "@playwright/test";

const extensionPath = resolve(import.meta.dirname, "../build-extension");
// Chrome derives unpacked extension IDs from the absolute path:
// first 32 hex chars of SHA256(path), each nibble mapped to a-p.
const extensionId = createHash("sha256")
  .update(extensionPath)
  .digest("hex")
  .slice(0, 32)
  .replace(/[0-9a-f]/g, (c) => String.fromCharCode(97 + Number.parseInt(c, 16)));

async function launchExtension(profile: string) {
  const context = await chromium.launchPersistentContext(profile, {
    channel: "chromium",
    headless: true,
    args: [`--disable-extensions-except=${extensionPath}`, `--load-extension=${extensionPath}`],
  });
  const page = context.pages()[0] ?? (await context.newPage());
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(`chrome-extension://${extensionId}/index.html`);
  return { context, page, errors };
}

test("the extension page renders the vault selector without offline setup errors", async ({
  browserName: _browserName,
}, testInfo) => {
  const { context, page, errors } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await expect(page.getByRole("button", { name: "Create new vault" })).toBeVisible();
    await expect(page.getByText("Offline setup failed", { exact: false })).toHaveCount(0);
    expect(await page.evaluate(() => location.protocol)).toBe("chrome-extension:");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a vault can be created, used, and unlocked in the extension", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120000);
  const { context, page, errors } = await launchExtension(testInfo.outputPath("profile"));
  try {
    const password = "extension-test-master";
    await page.getByRole("button", { name: "Create new vault" }).click();
    await page.getByLabel("Vault name").fill("Extension vault");
    await page.getByLabel("Master password", { exact: true }).fill(password);
    await page.getByLabel("Confirm password", { exact: true }).fill(password);
    await page.getByRole("button", { name: "Create vault", exact: true }).click();
    await expect(page).toHaveURL(/\/vault$/, { timeout: 60000 });
    await expect(page.getByRole("link", { name: "New login" })).toBeVisible({ timeout: 30000 });

    // Client-side routing works from the extension page.
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await expect(page).toHaveURL(/\/settings$/);

    // The vault persists in extension IndexedDB and can be unlocked again.
    await page
      .getByRole("navigation", { name: "Main navigation" })
      .getByRole("button", { name: "Lock vault" })
      .click();
    // Extension pages have no SPA fallback server: reloading a client-side
    // route fails, so re-enter through index.html (as the popup always does).
    await page.goto(`chrome-extension://${extensionId}/index.html`);
    await page.getByRole("button", { name: /ID: [a-f0-9-]+/i }).click();
    await page.getByLabel("Master password", { exact: true }).fill(password);
    await page.getByRole("button", { name: "Unlock", exact: true }).click();
    await expect(page).toHaveURL(/\/vault$/, { timeout: 60000 });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});
