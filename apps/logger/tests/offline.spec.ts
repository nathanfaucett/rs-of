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

test("a user can create a Log and Entries fully offline and reload from the service worker", async ({
  page,
  context,
}) => {
  await page.goto("/");
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Sign in to sync" })).toBeVisible();

  // Create a Log from a built-in template while offline.
  await page.getByRole("button", { name: "Diary" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();

  // Add an Entry offline.
  await page.getByRole("button", { name: "Add entry" }).click();
  await page.getByLabel("Occurred at").fill("2026-06-15T20:00");
  await page.getByLabel("Entry", { exact: true }).fill("Written while offline");
  await page.getByRole("button", { name: "Save entry" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await expect(page.getByText("Written while offline", { exact: true })).toBeVisible();

  // Reload from the service worker: the Log and Entry survive offline.
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await expect(page.getByText("Written while offline", { exact: true })).toBeVisible();

  // The home list shows the Log after another offline reload.
  await page.getByRole("button", { name: "All logs" }).click();
  await expect(page.getByText("Your logs")).toBeVisible();
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("link", { name: /Diary/ })).toBeVisible();
});

test("a blank Log supports entry edit and delete offline", async ({ page, context }) => {
  await page.goto("/");
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);

  await page.getByLabel("Log name").fill("Offline blank");
  await page.getByRole("button", { name: "Create blank log" }).click();
  await expect(page.getByRole("heading", { name: "Offline blank" })).toBeVisible();

  await page.getByRole("button", { name: "Add entry" }).click();
  await page.getByLabel("Occurred at").fill("2026-06-15T09:30");
  await page.getByRole("button", { name: "Save entry" }).click();
  await expect(page.getByRole("heading", { name: "Offline blank" })).toBeVisible();

  // Edit the entry: change the occurrence time.
  await page.getByRole("button", { name: "Edit" }).click();
  await page.getByLabel("Occurred at").fill("2026-06-15T18:45");
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(page.getByRole("heading", { name: "Offline blank" })).toBeVisible();

  // Delete the entry with confirmation.
  await page.getByRole("button", { name: "Delete" }).click();
  await page.getByRole("button", { name: "Confirm delete" }).click();
  await expect(page.getByText("Nothing here.", { exact: true })).toBeVisible();
});
