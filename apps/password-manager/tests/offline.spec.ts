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
