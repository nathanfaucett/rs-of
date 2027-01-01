import { expect, type Page, test } from "@playwright/test";
import { retryFailedCallback } from "../../../tests/callback.js";
import { failNextSave } from "../../../tests/local-save-fault.js";
import { checkSettingsWithoutServer } from "../../../tests/no-server.js";
import { checkLoggerOfflineRoutes } from "./offline-routes.js";

test("Logger routes start offline with an empty HTTP cache", async ({ page, context }) => {
  await checkLoggerOfflineRoutes(page, context);
});

test("missing startup file reports incomplete offline setup", async ({ page }) => {
  await page.addInitScript(() => {
    const postMessage = ServiceWorker.prototype.postMessage;
    ServiceWorker.prototype.postMessage = function (
      this: ServiceWorker,
      message: unknown,
      options?: StructuredSerializeOptions
    ) {
      if (message !== "offline-status") return postMessage.call(this, message, options);
      // The app has loaded env.js. Damage its stored copy just before the readiness check.
      void caches.keys().then(async (names) => {
        for (const name of names) await (await caches.open(name)).delete("/app/env.js");
        postMessage.call(this, message, options);
      });
    } as typeof postMessage;
  });
  await page.goto("/");
  await expect(page.getByText("Offline assets missing", { exact: true })).toBeVisible();
  await expect(page.getByText("Ready for offline use", { exact: true })).toHaveCount(0);
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);

  // Keep the network on to prove the worker does not fill the damaged copy.
  const response = await page.evaluate(async () => {
    const asset = await fetch("/app/env.js");
    return { status: asset.status, message: await asset.text() };
  });
  expect(response.status).toBe(503);
  expect(response.message).toBe(
    "Offline assets are missing. Connect and retry offline setup. Do not clear Logger storage."
  );
});

/** Selecting a tile or card opens the record; edit and delete live in that dialog. */
async function openEntry(page: Page, text: string) {
  await page
    .getByRole("button", { name: new RegExp(text) })
    .first()
    .click();
  await expect(page.getByRole("dialog")).toBeVisible();
}

/** Deletes the open Entry through its details dialog and the confirmation dialog. */
async function deleteOpenEntry(page: Page) {
  await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  const confirm = page.getByRole("dialog").filter({ hasText: "Delete this entry?" });
  await expect(confirm).toBeVisible();
  await confirm.getByRole("button", { name: "Delete entry" }).click();
}

// 1x1 PNG; the app re-encodes through canvas, so any valid image works.
const png = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64"
);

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

test("offline setup failure keeps local data and explains how to retry", async ({ page }) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: "Diary" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();

  await page.addInitScript(() => {
    ServiceWorkerContainer.prototype.register = async () => {
      throw new DOMException("Registration denied", "SecurityError");
    };
  });
  await page.reload();
  await expect(
    page.getByText(/^Local storage is denied.*reload to retry.*Do not clear existing Logger data/)
  ).toBeVisible();
  await page.reload();
  await expect(page.getByText("Offline setup failed", { exact: true })).toBeVisible();
  await expect(page.getByText("Back online", { exact: true })).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();
});

test("a user can create a Log and Entries fully offline and reload from the service worker", async ({
  page,
  context,
}) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await expect(
    page.getByRole("link", { name: "Sync status: Only on this device", exact: true })
  ).toBeVisible();

  // Create a Log from a built-in template while offline.
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: "Diary" }).click();
  await expect(page.getByRole("heading", { name: "Diary" })).toBeVisible();

  // Add an Entry offline.
  await page.getByRole("button", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-15T20:00");
  await page.getByLabel("Entry", { exact: true }).fill("Written while offline");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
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
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);

  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /Start from blank/ }).click();
  await page.getByLabel("Log Name").fill("Offline blank");
  await page.getByRole("button", { name: "Create Blank Log" }).click();
  await expect(page.getByRole("heading", { name: "Offline blank" })).toBeVisible();

  await page.getByRole("button", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-15T09:30");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Offline blank" })).toBeVisible();

  // Edit the entry: change the occurrence time.
  await openEntry(page, "9:30 AM");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-15T18:45");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Offline blank" })).toBeVisible();

  // Delete the entry with confirmation.
  await openEntry(page, "6:45 PM");
  await deleteOpenEntry(page);
  await expect(page.getByText("No Entries Yet", { exact: true })).toBeVisible();
});

test("a Meals Entry with an image, caption, edit, and delete works fully offline", async ({
  page,
  context,
}) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);

  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: "Meals" }).click();
  await expect(page.getByRole("heading", { name: "Meals" })).toBeVisible();

  // The required Photo field rejects an empty save.
  await page.getByRole("button", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-15T12:30");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("heading", { name: "New entry" })).toBeVisible();
  await expect(page.getByText("Photo needs at least 1 image.", { exact: true })).toBeVisible();

  // The image control states the one-photo limit before a photo is attached.
  await expect(page.getByText("0 of 1 image · up to 5 MiB each")).toBeVisible();

  // Attach one photo, caption it, and note the meal.
  await page.locator('[data-testid="image-file-input"]').setInputFiles({
    name: "meal.png",
    mimeType: "image/png",
    buffer: png,
  });
  await expect(page.getByRole("img", { name: "New attachment preview" })).toBeVisible();
  await expect(page.getByText("1 of 1 image · up to 5 MiB each")).toBeVisible();
  await page.getByLabel("Image caption").fill("Lunch salad");
  await page.getByLabel("Notes", { exact: true }).fill("With avocado");

  // A second photo stops at the limit; the first photo and the draft stay intact.
  await page.locator('[data-testid="image-camera-input"]').setInputFiles({
    name: "second-meal.png",
    mimeType: "image/png",
    buffer: png,
  });
  await expect(page.getByRole("alert")).toHaveText("At most 1 image for this field.");
  // The kept photo keeps its preview; the caption is already shown as its name.
  await expect(page.getByRole("img", { name: "Lunch salad" })).toBeVisible();
  await expect(page.getByLabel("Image caption")).toHaveValue("Lunch salad");
  await expect(page.getByLabel("Notes", { exact: true })).toHaveValue("With avocado");
  await expect(page.getByLabel("Date & Time")).toHaveValue("2026-06-15T12:30");

  await page.evaluate(failNextSave, { database: "logger.records", commit: true });
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  await expect(page.getByRole("heading", { name: "Meals" })).toBeVisible();
  await expect(page.getByRole("img", { name: "Lunch salad", exact: true })).toHaveCount(1);
  await expect(page.getByText("Lunch salad", { exact: true })).toBeVisible();
  await expect(
    page.getByText("With avocado", { exact: true }).locator("xpath=self::p")
  ).toBeVisible();

  // Offline reload from the service worker keeps the image content (OPFS/IndexedDB).
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("img", { name: "Lunch salad" })).toBeVisible();
  await expect(
    page.getByText("With avocado", { exact: true }).locator("xpath=self::p")
  ).toBeVisible();

  const waiting = await context.newPage();
  await waiting.goto(page.url());
  await expect(waiting.getByText("With avocado", { exact: true }).first()).toBeVisible();
  await expect(
    waiting.getByText("Close other Logger tabs, then reload to open images")
  ).toBeVisible();
  await expect(waiting.getByRole("img", { name: "Lunch salad" })).toHaveCount(0);

  // Edit the entry offline.
  await openEntry(page, "Lunch salad");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await page.getByLabel("Notes", { exact: true }).fill("With avocado and seeds");
  await page.evaluate(failNextSave, { database: "logger.records", commit: true });
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Meals" })).toBeVisible();
  await expect(
    page.getByText("With avocado and seeds", { exact: true }).locator("xpath=self::p")
  ).toBeVisible();
  await expect(page.getByRole("img", { name: "Lunch salad" })).toBeVisible();

  // The fault hid the completion callback, so resume checks the stored revision.
  await waiting.evaluate(() => window.dispatchEvent(new Event("pageshow")));
  await expect(waiting.getByText("With avocado and seeds", { exact: true }).first()).toBeVisible();
  await page.close();
  await waiting.evaluate(() => window.dispatchEvent(new Event("pageshow")));
  await expect(waiting.getByRole("img", { name: "Lunch salad" })).toBeVisible();

  // Delete removes the Entry; the image content follows after the SQL reference.
  await openEntry(waiting, "Lunch salad");
  await deleteOpenEntry(waiting);
  await expect(waiting.getByText("No Entries Yet", { exact: true })).toBeVisible();
});

test("image retirement resumes after a restart with the File System root busy", async ({
  page,
  context,
}) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);

  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: "Meals" }).click();
  await expect(page.getByRole("heading", { name: "Meals" })).toBeVisible();
  const logUrl = page.url();
  for (const [caption, time] of [
    ["Remove this image", "12:30"],
    ["Keep this image", "13:30"],
  ] as const) {
    await page.getByRole("button", { name: "Add Entry" }).click();
    await page.getByLabel("Date & Time").fill(`2026-06-15T${time}`);
    await page.getByTestId("image-file-input").setInputFiles({
      name: "meal.png",
      mimeType: "image/png",
      buffer: png,
    });
    await page.getByLabel("Image caption").fill(caption);
    await page.getByRole("button", { name: "Save Entry" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByRole("img", { name: caption, exact: true })).toBeVisible();
  }

  // Hold the image root without running Logger's cleanup subscriber.
  await page.close();
  const owner = await context.newPage();
  await owner.route("**/root-lock-fixture", (route) => route.fulfill({ body: "" }));
  await owner.goto(new URL("/root-lock-fixture", logUrl).href);
  await owner.evaluate(
    () =>
      new Promise<void>((acquired) => {
        void navigator.locks.request("offs:logger.images", () => {
          acquired();
          return new Promise(() => {});
        });
      })
  );
  const waiting = await context.newPage();
  await waiting.goto(logUrl);
  await openEntry(waiting, "Remove this image");
  await expect(waiting.getByRole("dialog").getByText(/Close other Logger tabs/)).toBeVisible();
  await deleteOpenEntry(waiting);
  await expect(waiting.getByRole("dialog")).toHaveCount(0);
  await expect(waiting.getByRole("button", { name: /Remove this image/ })).toHaveCount(0);
  await waiting.getByRole("link", { name: "All Logs" }).click();
  await expect(
    waiting.getByRole("status").filter({ hasText: /Removing image content/ })
  ).toBeVisible();
  await expect(waiting.getByRole("link", { name: "Meals", exact: true })).toBeVisible();

  expect((await waiting.reload())?.fromServiceWorker()).toBe(true);
  await expect(
    waiting.getByRole("status").filter({ hasText: /Removing image content/ })
  ).toBeVisible();
  await owner.close();
  expect((await waiting.reload())?.fromServiceWorker()).toBe(true);
  await expect(waiting.getByRole("link", { name: "Meals", exact: true })).toBeVisible();
  await expect(
    waiting.getByRole("status").filter({ hasText: /Removing image content/ })
  ).toHaveCount(0);
  await waiting.getByRole("link", { name: "Meals", exact: true }).click();
  await expect(waiting.getByRole("img", { name: "Keep this image", exact: true })).toBeVisible();
  await expect(waiting.getByRole("button", { name: /Remove this image/ })).toHaveCount(0);
});

test("a stale draft cannot remove a photo added in another tab", async ({ page, context }) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: "Diary" }).click();
  await page.getByRole("button", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-15T12:30");
  await page.getByLabel("Entry", { exact: true }).fill("Original diary note");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  const stale = await context.newPage();
  await stale.goto(page.url());
  for (const tab of [page, stale]) {
    await openEntry(tab, "Original diary note");
    await tab.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  }
  await stale.getByLabel("Entry", { exact: true }).fill("Unsaved diary draft");
  await page.getByTestId("image-file-input").setInputFiles({
    name: "diary.png",
    mimeType: "image/png",
    buffer: png,
  });
  await page.getByLabel("Image caption").fill("New diary photo");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("img", { name: "New diary photo", exact: true })).toBeVisible();

  await stale.getByRole("button", { name: "Save Changes" }).click();
  await expect(stale.getByText("This Entry changed. Open it again before editing.")).toBeVisible();
  await expect(stale.getByLabel("Entry", { exact: true })).toHaveValue("Unsaved diary draft");
  await expect(page.getByRole("img", { name: "New diary photo", exact: true })).toBeVisible();
});

// Chromium cannot launch a native camera. This check proves the browser capture
// contract of the camera input and that a captured File follows the same path as
// a selected File; physical Device qualification stays a manual check.
test("a camera-captured photo follows the same offline path as a selected photo", async ({
  page,
  context,
}) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);

  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: "Meals" }).click();
  await expect(page.getByRole("heading", { name: "Meals" })).toBeVisible();
  await page.getByRole("button", { name: "Add Entry" }).click();

  // Take photo and Add image are distinct actions over the same image field.
  await expect(page.getByRole("button", { name: "Take photo" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Add image" })).toBeVisible();

  // The camera input asks for one image and hints at the rear camera.
  const camera = page.locator('[data-testid="image-camera-input"]');
  await expect(camera).toHaveAttribute("accept", "image/*");
  await expect(camera).toHaveAttribute("capture", "environment");
  await expect(camera).not.toHaveAttribute("multiple", /.*/);

  await page.getByLabel("Date & Time").fill("2026-06-15T19:15");
  await page.getByLabel("Notes", { exact: true }).fill("Camera dinner");

  // A capture with no chosen file adds no attachment and keeps the draft.
  await camera.setInputFiles([]);
  await expect(page.getByRole("img", { name: "New attachment preview" })).toHaveCount(0);
  await expect(page.getByLabel("Notes", { exact: true })).toHaveValue("Camera dinner");
  await expect(page.getByLabel("Date & Time")).toHaveValue("2026-06-15T19:15");

  // Take photo opens a file chooser; on a mobile Device it opens the camera.
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Take photo" }).click();
  await (await chooser).setFiles({ name: "captured.png", mimeType: "image/png", buffer: png });
  await expect(page.getByRole("img", { name: "New attachment preview" })).toBeVisible();
  // The captured PNG is re-encoded by the same bounded image import as a picked file.
  await expect(page.getByText(/^image\/webp · \d+ KiB · \d+×\d+$/)).toBeVisible();
  await page.getByLabel("Image caption").fill("Captured meal");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  await expect(page.getByRole("heading", { name: "Meals" })).toBeVisible();
  await expect(page.getByRole("img", { name: "Captured meal" })).toBeVisible();
  await expect(
    page.getByText("Camera dinner", { exact: true }).locator("xpath=self::p")
  ).toBeVisible();

  // The captured photo survives an offline reload through the service worker.
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("img", { name: "Captured meal" })).toBeVisible();
  await expect(
    page.getByText("Camera dinner", { exact: true }).locator("xpath=self::p")
  ).toBeVisible();

  // Add image still selects an existing picture and reaches the same saved state.
  await page.getByRole("button", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-14T08:00");
  await page.getByLabel("Notes", { exact: true }).fill("From the gallery");
  const addImage = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Add image" }).click();
  await (await addImage).setFiles({ name: "gallery.png", mimeType: "image/png", buffer: png });
  await expect(page.getByRole("img", { name: "New attachment preview" })).toBeVisible();
  await page.getByLabel("Image caption").fill("Gallery breakfast");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("img", { name: "Gallery breakfast" })).toBeVisible();
  await expect(
    page.getByText("From the gallery", { exact: true }).locator("xpath=self::p")
  ).toBeVisible();
});

test("Settings without a server is calm, and a saved server can be checked and removed", async ({
  page,
}) => {
  await checkSettingsWithoutServer(page);
});

test("failed callback allows one retry and a return to local work", async ({ page }) => {
  await retryFailedCallback(page, "logger");
  await page.getByRole("link", { name: "Continue with local logs" }).click();
  await expect(page.getByRole("button", { name: "New Log" })).toBeVisible();
  await page.goto("/settings");
  await expect(
    page.getByText(/first account you sign in with will own this workspace/)
  ).toBeVisible();
});
