import { expect, test } from "@playwright/test";

const photo = {
  name: "photo.png",
  mimeType: "image/png",
  buffer: Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
    "base64"
  ),
};

test.beforeEach(async ({ page, context }) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
});

test("mobile template list fits without scrolling", async ({ page, isMobile }) => {
  test.skip(!isMobile, "The no-scroll requirement applies to the mobile viewport.");
  await page.getByRole("button", { name: "Create Your First Log" }).click();
  const dialog = page.getByRole("dialog", { name: "Create a Log" });
  const blank = dialog.getByRole("button", { name: /Start from blank/ });
  await expect(blank).toBeVisible();
  const dimensions = await blank.evaluate((button) => {
    let body = button.parentElement;
    while (body && !["auto", "scroll"].includes(getComputedStyle(body).overflowY)) {
      body = body.parentElement;
    }
    if (!body?.closest('[role="dialog"]')) {
      throw new Error("Template list has no scrollable dialog body");
    }
    return { scrollHeight: body.scrollHeight, clientHeight: body.clientHeight };
  });
  expect(dimensions.scrollHeight, "Template list must fit without scrolling").toBeLessThanOrEqual(
    dimensions.clientHeight
  );
});

test("create dialog and Log card actions", async ({ page }) => {
  await page.getByRole("button", { name: "Create Your First Log" }).click();
  const dialog = page.getByRole("dialog", { name: "Create a Log" });
  await expect(dialog.getByRole("button", { name: /^Meals/ })).toContainText("Photo");
  await expect(dialog.getByRole("button", { name: "Close", exact: true })).toHaveCount(1);
  const blank = dialog.getByRole("button", { name: /Start from blank/ });
  await blank.scrollIntoViewIfNeeded();
  const box = await dialog.boundingBox();
  const viewport = page.viewportSize();
  if (!box || !viewport) throw new Error("Dialog or viewport has no bounds");
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(viewport.width);
  expect(box.y + box.height).toBeLessThanOrEqual(viewport.height);
  await blank.click();
  await dialog.getByLabel("Log Name").fill("Personal log");
  await dialog.getByRole("button", { name: "All templates" }).click();
  await expect(dialog.getByRole("button", { name: /^Meals/ })).toBeVisible();
  await blank.click();
  await dialog.getByLabel("Log Name").fill("Personal log");
  await dialog.getByLabel("Log Name").press("Enter");
  await expect(page.getByRole("heading", { name: "Personal log" })).toBeVisible();
  await page
    .getByRole("navigation", { name: "Breadcrumb" })
    .getByRole("link", { name: "Logs" })
    .click();

  const actions = page.getByRole("button", { name: "Actions for Personal log" });
  await actions.click();
  await expect(actions).toHaveAttribute("aria-expanded", "true");
  await page.getByRole("button", { name: "Rename", exact: true }).click();
  const rename = page.getByRole("dialog", { name: "Rename Log" });
  await rename.getByLabel("Name").fill("Renamed log");
  await rename.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("main").getByRole("link", { name: /Renamed log/ })).toBeVisible();
  const renamedActions = page.getByRole("button", { name: "Actions for Renamed log" });
  await expect(rename).toBeHidden();
  await renamedActions.click();
  await page.getByRole("button", { name: "Delete", exact: true }).focus();
  await page.keyboard.press("Enter");
  const confirm = page.getByRole("dialog", { name: "Delete this log?" });
  await expect(confirm).toContainText("Renamed log");
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(renamedActions).toBeFocused();
  await expect(renamedActions).toHaveAttribute("aria-expanded", "false");
  await renamedActions.press("Enter");
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await page.keyboard.press("Escape");
  await expect(confirm).toBeHidden();
  await expect(renamedActions).toBeFocused();
  await renamedActions.click();
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await confirm.getByRole("button", { name: "Delete log" }).click();
  await expect(page.getByRole("heading", { name: "Start Your First Log" })).toBeVisible();
});

test("image tile, Summary, and temporary grouping work offline", async ({ page, isMobile }) => {
  await page.getByRole("button", { name: "Create Your First Log" }).click();
  await page.getByRole("button", { name: /^Meals/ }).click();
  await expect(page.getByRole("heading", { name: "Meals", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill("2026-06-08T12:30");
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Add image" }).click();
  await (await chooser).setFiles(photo);
  await expect(page.getByRole("img", { name: "New attachment preview" })).toBeVisible();
  const remove = page.getByRole("button", { name: "Remove image" });
  const row = page.getByRole("listitem").filter({ has: remove });
  const rowBox = await row.boundingBox();
  const removeBox = await remove.boundingBox();
  if (!rowBox || !removeBox) throw new Error("Attachment row or remove button has no bounds");
  expect(removeBox.x).toBeGreaterThanOrEqual(rowBox.x);
  expect(removeBox.y).toBeGreaterThanOrEqual(rowBox.y);
  expect(removeBox.x + removeBox.width).toBeLessThanOrEqual(rowBox.x + rowBox.width);
  expect(removeBox.y + removeBox.height).toBeLessThanOrEqual(rowBox.y + rowBox.height);
  await page.getByLabel("Image caption").fill("Lunch photo");
  await page.getByLabel("Notes", { exact: true }).fill("Original lunch");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const day = page.getByRole("region", { name: "Mon, Jun 8, 2026" });
  const tile = day.getByRole("button", { name: /Lunch photo/ });
  await expect(tile).toBeVisible();
  const tileBox = await tile.boundingBox();
  if (!tileBox) throw new Error("Tile has no bounds");
  expect(tileBox.width).toBeGreaterThanOrEqual(44);
  expect(tileBox.height).toBeGreaterThanOrEqual(44);
  const note = tile.getByText("Original lunch", { exact: true }).locator("xpath=self::p");
  await expect(note).toBeVisible();
  if (isMobile) await note.tap();
  else await note.click();
  const details = page.getByRole("dialog");
  await page.keyboard.press("Escape");
  await expect(tile).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(details.getByText("Original lunch", { exact: true })).toBeVisible();
  await details.getByRole("button", { name: "Edit" }).click();
  const savedRemove = page.getByRole("button", { name: "Remove image" });
  const savedRow = page.getByRole("listitem").filter({ has: savedRemove });
  await expect(savedRow.getByText("Lunch photo", { exact: true })).toBeVisible();
  const savedRowBox = await savedRow.boundingBox();
  const savedRemoveBox = await savedRemove.boundingBox();
  if (!savedRowBox || !savedRemoveBox)
    throw new Error("Saved attachment row or remove button has no bounds");
  expect(savedRemoveBox.x).toBeGreaterThanOrEqual(savedRowBox.x);
  expect(savedRemoveBox.y).toBeGreaterThanOrEqual(savedRowBox.y);
  expect(savedRemoveBox.x + savedRemoveBox.width).toBeLessThanOrEqual(
    savedRowBox.x + savedRowBox.width
  );
  expect(savedRemoveBox.y + savedRemoveBox.height).toBeLessThanOrEqual(
    savedRowBox.y + savedRowBox.height
  );
  await savedRemove.click();
  await expect(savedRow).toHaveCount(0);
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByText("Photo needs at least 1 image.")).toBeVisible();
  const replacementChooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Add image" }).click();
  await (await replacementChooser).setFiles(photo);
  await page.getByLabel("Image caption").fill("Replacement photo");
  await page.getByLabel("Notes", { exact: true }).fill("Edited lunch");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(
    day.getByText("Edited lunch", { exact: true }).locator("xpath=self::p")
  ).toBeVisible();

  await day.getByRole("button", { name: /Replacement photo/ }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(
    page.getByRole("listitem").filter({ has: page.getByRole("button", { name: "Remove image" }) })
  ).toContainText("Replacement photo");
  await expect(page.getByText("Lunch photo", { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Close" }).click();

  await day.getByRole("button", { name: "Add Summary" }).click();
  await page.getByLabel("Summary", { exact: true }).fill("Discarded draft");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(day.getByText("Discarded draft")).toHaveCount(0);
  await day.getByRole("button", { name: "Add Summary" }).click();
  const summary = page.getByRole("dialog", { name: "New Summary" });
  await expect(summary.getByLabel("Summary Time")).toHaveValue("2026-06-08T00:00");
  await summary.getByLabel("Summary", { exact: true }).fill("A good day");
  await summary.getByRole("button", { name: "Save Summary" }).click();
  await day.getByRole("button", { name: /A good day/ }).click();
  const summaryDetails = page.getByRole("dialog", { name: "Summary", exact: true });
  await expect(summaryDetails.getByText("A good day")).toBeVisible();
  await summaryDetails.getByRole("button", { name: "Edit" }).click();
  await expect(page.getByLabel("Summary Time")).toHaveValue("2026-06-08T00:00");
  await expect(page.getByLabel("Summary", { exact: true })).toHaveValue("A good day");
  await page.getByLabel("Summary", { exact: true }).fill("A better day");
  await page.getByRole("button", { name: "Save Summary" }).click();
  await expect(day.getByText("A better day")).toBeVisible();

  const grouping = page.getByRole("combobox", { name: "History grouping" });
  await grouping.selectOption({ label: "By week" });
  await expect(page.getByText("Temporary", { exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Week of Mon, Jun 8, 2026" })).toBeVisible();
  await page.getByRole("button", { name: "Restore default" }).click();
  await expect(grouping.getByRole("option", { selected: true })).toHaveText("By day (default)");
  await expect(page.getByText("Temporary", { exact: true })).toHaveCount(0);
  await grouping.selectOption({ label: "By week" });
  await page.reload();
  await expect(grouping.getByRole("option", { selected: true })).toHaveText("By day (default)");
  await expect(page.getByText("Temporary", { exact: true })).toHaveCount(0);

  await day.getByRole("button", { name: /A better day/ }).click();
  await page
    .getByRole("dialog", { name: "Summary", exact: true })
    .getByRole("button", { name: "Delete" })
    .click();
  const summaryConfirm = page.getByRole("dialog", { name: "Delete this summary?" });
  await summaryConfirm.getByRole("button", { name: "Cancel" }).click();
  await expect(day.getByText("A better day")).toBeVisible();
  await page
    .getByRole("dialog", { name: "Summary", exact: true })
    .getByRole("button", { name: "Delete" })
    .click();
  await summaryConfirm.getByRole("button", { name: "Delete summary" }).click();
  await expect(day.getByText("A better day")).toHaveCount(0);
  await day.getByRole("button", { name: /Replacement photo/ }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  const entryConfirm = page.getByRole("dialog", { name: "Delete this entry?" });
  await expect(entryConfirm).toContainText("Deleting removes this entry and its images.");
  await entryConfirm.getByRole("button", { name: "Delete entry" }).click();
  await expect(page.getByText("No Entries Yet", { exact: true })).toBeVisible();
});
