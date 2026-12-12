import { expect, test } from "@playwright/test";

// 1x1 PNG; the app re-encodes through canvas, so any valid image works.
const png = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64"
);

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
  await expect(page.getByText("Local only", { exact: true }).first()).toBeVisible();

  // Create a Log from a built-in template while offline.
  await page.getByRole("link", { name: "New Log" }).click();
  await page.getByRole("button", { name: "Diary" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();

  // Add an Entry offline.
  await page.getByRole("link", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-15T20:00");
  await page.getByLabel("Entry", { exact: true }).fill("Written while offline");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await expect(page.getByText("Written while offline", { exact: true })).toBeVisible();

  // Reload from the service worker: the Log and Entry survive offline.
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
  await expect(page.getByText("Written while offline", { exact: true })).toBeVisible();

  // The home list shows the Log after another offline reload.
  await page.getByRole("link", { name: "All Logs" }).click();
  await expect(page.getByRole("heading", { name: "Your Logs" })).toBeVisible();
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("link", { name: /Diary/ }).first()).toBeVisible();
});

test("a blank Log supports entry edit and delete offline", async ({ page, context }) => {
  await page.goto("/");
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);

  await page.getByRole("link", { name: "New Log" }).click();
  await page.getByLabel("Log Name").fill("Offline blank");
  await page.getByRole("button", { name: "Create Blank Log" }).click();
  await expect(page.getByRole("heading", { name: "Offline blank" })).toBeVisible();

  await page.getByRole("link", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-15T09:30");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("heading", { name: "Offline blank" })).toBeVisible();

  // Edit the entry: change the occurrence time.
  await page.getByRole("link", { name: "Edit" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-15T18:45");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("heading", { name: "Offline blank" })).toBeVisible();

  // Delete the entry with confirmation.
  await page.getByRole("button", { name: "Delete" }).click();
  await page.getByRole("button", { name: "Confirm Delete" }).click();
  await expect(page.getByText("No Entries Yet", { exact: true })).toBeVisible();
});

test("a Meals Entry with an image, caption, edit, and delete works fully offline", async ({
  page,
  context,
}) => {
  await page.goto("/");
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);

  await page.getByRole("link", { name: "New Log" }).click();
  await page.getByRole("button", { name: "Meals" }).click();
  await expect(page.getByRole("heading", { name: "Meals" })).toBeVisible();

  // The required Photo field rejects an empty save.
  await page.getByRole("link", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-15T12:30");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("heading", { name: "New entry" })).toBeVisible();

  // Attach a photo, caption it, and note the meal.
  await page.locator('[data-testid="image-file-input"]').setInputFiles({
    name: "meal.png",
    mimeType: "image/png",
    buffer: png,
  });
  await expect(page.getByRole("img", { name: "New attachment preview" })).toBeVisible();
  await page.getByLabel("Image caption").fill("Lunch salad");
  // Extra files stop at the field's limit; removed previews leave no partial attachment.
  await page
    .locator('[data-testid="image-file-input"]')
    .setInputFiles(
      [1, 2, 3, 4].map((n) => ({ name: `extra-${n}.png`, mimeType: "image/png", buffer: png }))
    );
  await expect(page.getByRole("alert")).toHaveText(
    "At most 4 images per Entry (application limit 10, 5 MiB each)."
  );
  await expect(page.getByRole("img", { name: "New attachment preview" })).toHaveCount(3);
  for (let n = 0; n < 3; n++) {
    await page.getByRole("button", { name: "Remove image" }).last().click();
  }
  await expect(page.getByRole("img", { name: "New attachment preview" })).toHaveCount(0);
  await expect(page.getByRole("img", { name: "Lunch salad" })).toBeVisible();
  await page.getByLabel("Notes", { exact: true }).fill("With avocado");
  await page.getByRole("button", { name: "Save Entry" }).click();

  await expect(page.getByRole("heading", { name: "Meals" })).toBeVisible();
  await expect(page.getByRole("img", { name: "Lunch salad" })).toBeVisible();
  await expect(page.getByText("Lunch salad", { exact: true })).toBeVisible();
  await expect(page.getByText("With avocado", { exact: true })).toBeVisible();

  // Offline reload from the service worker keeps the image content (OPFS/IndexedDB).
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("img", { name: "Lunch salad" })).toBeVisible();
  await expect(page.getByText("With avocado", { exact: true })).toBeVisible();

  // Edit the entry offline.
  await page.getByRole("link", { name: "Edit" }).click();
  await page.getByLabel("Notes", { exact: true }).fill("With avocado and seeds");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("heading", { name: "Meals" })).toBeVisible();
  await expect(page.getByText("With avocado and seeds", { exact: true })).toBeVisible();
  await expect(page.getByRole("img", { name: "Lunch salad" })).toBeVisible();

  // Delete removes the Entry; the image content follows after the SQL reference.
  await page.getByRole("button", { name: "Delete" }).click();
  await page.getByRole("button", { name: "Confirm Delete" }).click();
  await expect(page.getByText("No Entries Yet", { exact: true })).toBeVisible();
});
