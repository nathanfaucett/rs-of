import { expect, type Page, test } from "@playwright/test";

const photo = {
  name: "evidence.png",
  mimeType: "image/png",
  buffer: Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
    "base64"
  ),
};

test.use({ locale: "en-US", timezoneId: "UTC" });

test.beforeEach(async ({ page, context }) => {
  await page.goto("/");
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
});

async function createBlankLog(page: Page, name: string) {
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /Start from blank/ }).click();
  await page.getByLabel("Log Name").fill(name);
  await page.getByRole("button", { name: "Create Blank Log" }).click();
  await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
  await page.getByRole("link", { name: "Log Settings" }).click();
}

async function addField(page: Page, kind: string, label: string) {
  await page.getByRole("combobox", { name: "New field kind" }).selectOption({ label: kind });
  await page.getByRole("button", { name: "Add Field" }).click();
  const field = page.locator("fieldset").last();
  await field.getByLabel("Label", { exact: true }).fill(label);
  return field;
}

async function addPhoto(page: Page) {
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Add image" }).click();
  await (await chooser).setFiles(photo);
  await expect(page.getByRole("img", { name: "New attachment preview" })).toBeVisible();
}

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

test("number units keep entered amounts and unit identities without conversion", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await createBlankLog(page, "Number units");

  const cups = await addField(page, "Number", "Cups");
  await cups.getByLabel("Default amount").fill("1");
  await cups.getByRole("combobox", { name: "Unit kind" }).selectOption({ label: "One fixed unit" });
  await cups.getByLabel("Fixed unit label").fill("cups");
  await cups.getByLabel("Fixed unit symbol").fill("cup");

  const distance = await addField(page, "Number", "Distance");
  await distance.getByLabel("Default amount").fill("2.5");
  await distance
    .getByRole("combobox", { name: "Unit kind" })
    .selectOption({ label: "Selectable units" });
  await distance.getByLabel("Unit label").first().fill("Kilometers");
  await distance.getByLabel("Unit symbol").first().fill("km");
  await distance.getByRole("button", { name: "Add unit" }).click();
  await distance.getByLabel("Unit label").nth(1).fill("Miles");
  await distance.getByLabel("Unit symbol").nth(1).fill("mi");

  await page.getByRole("button", { name: "Save Fields" }).click();
  await expect(page.getByText("Fields saved.")).toBeVisible();
  await page.getByRole("link", { name: "Back to History" }).click();
  await page.getByRole("button", { name: "Add Entry" }).click();

  await expect(page.getByText("cup", { exact: true })).toBeVisible();
  const cupsInput = page.getByLabel("Cups", { exact: true });
  await expect(cupsInput).toHaveValue("1");
  const distanceInput = page.getByLabel("Distance", { exact: true });
  await expect(distanceInput).toHaveValue("2.5");
  const unitSelect = page.getByRole("combobox", { name: "Unit", exact: true });
  await expect(unitSelect.getByRole("option", { selected: true })).toHaveText("Kilometers (km)");

  await distanceInput.fill("2.50");
  await unitSelect.selectOption({ label: "Miles (mi)" });
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Number units", exact: true })).toBeVisible();
  await expect(page.getByText("1 cup", { exact: true })).toBeVisible();
  await expect(page.getByText("2.50 mi", { exact: true })).toBeVisible();

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByText("1 cup", { exact: true })).toBeVisible();
  await expect(page.getByText("2.50 mi", { exact: true })).toBeVisible();
  await openEntry(page, "2.50 mi");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(cupsInput).toHaveValue("1");
  await expect(distanceInput).toHaveValue("2.50");
  await expect(unitSelect.getByRole("option", { selected: true })).toHaveText("Miles (mi)");
  await unitSelect.selectOption({ label: "Kilometers (km)" });
  await expect(distanceInput).toHaveValue("2.50");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("2.50 km", { exact: true })).toBeVisible();
  await expect(page.getByText("2.50 mi", { exact: true })).toHaveCount(0);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByText("2.50 km", { exact: true })).toBeVisible();
});

test("choice fields keep option and field history through archive and replacement", async ({
  page,
}) => {
  test.setTimeout(180_000);
  await createBlankLog(page, "Choice lifecycle");

  const mood = await addField(page, "Single choice", "Mood");
  await mood.getByLabel("Option label").first().fill("Calm");
  await mood.getByRole("button", { name: "Add option" }).click();
  await mood.getByLabel("Option label").nth(1).fill("Tired");

  const activities = await addField(page, "Multiple choice", "Activities");
  await activities.getByLabel("Option label").first().fill("Walk outside");
  await activities.getByRole("button", { name: "Add option" }).click();
  await activities.getByLabel("Option label").nth(1).fill("Read");
  await activities.getByRole("button", { name: "Add option" }).click();
  await activities.getByLabel("Option label").nth(2).fill("Swim");

  await page.getByRole("button", { name: "Save Fields" }).click();
  await expect(page.getByText("Fields saved.")).toBeVisible();
  await page.getByRole("link", { name: "Back to History" }).click();
  await page.getByRole("button", { name: "Add Entry" }).click();

  await page.getByRole("combobox", { name: "Mood" }).selectOption({ label: "Calm" });
  await page.getByRole("checkbox", { name: "Walk outside" }).check();
  await page.getByRole("checkbox", { name: "Read" }).check();
  await page.getByLabel("Date & Time").fill("2026-06-15T09:00");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("Calm", { exact: true })).toBeVisible();
  await expect(page.getByText("Walk outside, Read", { exact: true })).toBeVisible();

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByText("Calm", { exact: true })).toBeVisible();
  await expect(page.getByText("Walk outside, Read", { exact: true })).toBeVisible();

  await page.getByRole("link", { name: "Log Settings" }).click();
  const moodEditor = page.getByRole("main").locator("fieldset").first();
  const activitiesEditor = page.getByRole("main").locator("fieldset").nth(1);
  await moodEditor.getByLabel("Label", { exact: true }).fill("Feeling");
  await activitiesEditor.getByLabel("Option label").first().fill("Walking");
  await activitiesEditor.getByRole("checkbox", { name: "Archived" }).nth(1).check();
  const energy = await addField(page, "Single choice", "Energy");
  await energy.getByLabel("Option label").first().fill("High");
  await energy.getByRole("button", { name: "Add option" }).click();
  await energy.getByLabel("Option label").nth(1).fill("Low");
  await energy.getByRole("checkbox", { name: "Required" }).click();
  await page.getByRole("button", { name: "Save Fields" }).click();
  await expect(page.getByText("Fields saved.")).toBeVisible();
  expect((await page.reload())?.fromServiceWorker()).toBe(true);

  await page.getByRole("link", { name: "Back to History" }).click();
  await expect(page.getByText("Calm", { exact: true })).toBeVisible();
  await expect(page.getByText("Walking, Read", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Add Entry" }).click();
  await expect(page.getByRole("combobox", { name: "Energy" })).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Mood" })).toHaveCount(0);
  await expect(page.getByRole("checkbox", { name: "Read" })).toBeDisabled();
  await expect(page.getByRole("checkbox", { name: "Walking" })).toBeEnabled();
  await page.getByRole("checkbox", { name: "Walking" }).check();
  await page.getByLabel("Date & Time").fill("2026-06-16T09:00");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByText("Energy is required.", { exact: true })).toBeVisible();
  await page.getByRole("combobox", { name: "Energy" }).selectOption({ label: "High" });
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("Walking", { exact: true })).toBeVisible();
  await expect(page.getByText("High", { exact: true })).toBeVisible();

  const historicalCard = page.locator("section").filter({ hasText: "Calm" }).first();
  await historicalCard.getByRole("button", { name: /Calm/ }).first().click();
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(
    page.getByRole("combobox", { name: "Feeling" }).getByRole("option", { selected: true })
  ).toHaveText("Calm");
  await expect(page.getByRole("checkbox", { name: "Read" })).toBeChecked();
  await expect(page.getByLabel("Date & Time")).toHaveValue("2026-06-15T09:00");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByText("Energy is required.", { exact: true })).toBeVisible();
  await expect(page.getByRole("checkbox", { name: "Read" })).toBeChecked();
  await page.getByRole("combobox", { name: "Energy" }).selectOption({ label: "Low" });
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("Low", { exact: true })).toBeVisible();
  await expect(page.getByText("Calm", { exact: true })).toBeVisible();
  await expect(page.getByText("Walking, Read", { exact: true })).toBeVisible();

  await page.getByRole("link", { name: "Log Settings" }).click();
  await page
    .getByRole("main")
    .locator("fieldset")
    .first()
    .getByRole("button", { name: "Archive (keeps history)" })
    .click();
  await page.getByRole("button", { name: "Save Fields" }).click();
  await expect(page.getByText("Fields saved.")).toBeVisible();
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await page.getByRole("link", { name: "Back to History" }).click();
  await expect(page.getByText("Feeling (archived)", { exact: true }).first()).toBeVisible();
  await expect(page.getByText("Calm", { exact: true })).toBeVisible();
  await expect(page.getByText("Walking, Read", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Add Entry" }).click();
  await expect(page.getByRole("combobox", { name: "Feeling" })).toHaveCount(0);
  await page.getByRole("button", { name: "Cancel", exact: true }).click();

  const archivedFieldCard = page.locator("section").filter({ hasText: "Calm" }).first();
  await archivedFieldCard.getByRole("button", { name: /Calm/ }).first().click();
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(page.getByRole("combobox", { name: "Feeling" })).toHaveCount(0);
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("Calm", { exact: true })).toBeVisible();
  await expect(page.getByText("Walking, Read", { exact: true })).toBeVisible();
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByText("Calm", { exact: true })).toBeVisible();
  await expect(page.getByText("Walking, Read", { exact: true })).toBeVisible();
});

test("number fields enforce integer and decimal validation, limits, and defaults", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await createBlankLog(page, "Number limits");

  const count = await addField(page, "Number", "Count");
  await count.getByLabel("Help text").fill("Whole groups");
  await count
    .getByRole("combobox", { name: "Number mode" })
    .selectOption({ label: "Whole numbers only" });
  await count.getByLabel("Minimum").fill("1");
  await count.getByLabel("Maximum").fill("8");
  await count.getByLabel("Step").fill("1");
  await count.getByLabel("Default amount").fill("2");
  await count.getByRole("checkbox", { name: "Required" }).click();

  const ratio = await addField(page, "Number", "Ratio");
  await ratio.getByRole("combobox", { name: "Number mode" }).selectOption({ label: "Decimal" });
  await ratio.getByLabel("Minimum").fill("0");
  await ratio.getByLabel("Maximum").fill("5");
  await ratio.getByLabel("Step").fill("0.25");
  await ratio.getByLabel("Default amount").fill("1.5");

  await page.getByRole("button", { name: "Save Fields" }).click();
  await expect(page.getByText("Fields saved.")).toBeVisible();
  await page.getByRole("link", { name: "Back to History" }).click();
  await page.getByRole("button", { name: "Add Entry" }).click();

  const countInput = page.getByLabel("Count", { exact: true });
  const ratioInput = page.getByLabel("Ratio", { exact: true });
  await expect(countInput).toHaveValue("2");
  await expect(ratioInput).toHaveValue("1.5");
  await expect(page.getByText("Whole groups", { exact: true })).toBeVisible();

  await countInput.fill("");
  await ratioInput.fill("");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByText("Count is required.", { exact: true })).toBeVisible();

  await countInput.fill("2.5");
  await ratioInput.fill("1.3");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(
    page.getByText("This field only accepts whole numbers.", { exact: true })
  ).toBeVisible();
  await expect(page.getByText("Must be in steps of 0.25.", { exact: true })).toBeVisible();

  await countInput.fill("0");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByText("Must be at least 1.", { exact: true })).toBeVisible();

  await countInput.fill("9");
  await ratioInput.fill("5.5");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByText("Must be at most 8.", { exact: true })).toBeVisible();
  await expect(page.getByText("Must be at most 5.", { exact: true })).toBeVisible();

  await countInput.fill("8");
  await ratioInput.fill("5");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Number limits", exact: true })).toBeVisible();
  await expect(page.getByText("8", { exact: true })).toBeVisible();
  await expect(page.getByText("5", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Add Entry" }).click();
  await expect(countInput).toHaveValue("2");
  await expect(ratioInput).toHaveValue("1.5");
  await countInput.fill("1");
  await ratioInput.fill("");
  await page.getByLabel("Date & Time").fill("2026-06-15T08:00");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Number limits", exact: true })).toBeVisible();
  await expect(page.getByText("No Entries Yet", { exact: true })).toHaveCount(0);

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByText("8", { exact: true })).toBeVisible();
  await expect(page.getByText("1", { exact: true })).toBeVisible();
});

test("field configuration changes keep stable identities and historical values", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await createBlankLog(page, "Field configuration");

  const region = await addField(page, "Short text", "Region");
  await region.getByLabel("Help text").fill("Where this happened");
  await addField(page, "Multiline text", "Note");
  await page.getByRole("button", { name: "Save Fields" }).click();
  await expect(page.getByText("Fields saved.")).toBeVisible();
  await page.getByRole("link", { name: "Back to History" }).click();
  await page.getByRole("button", { name: "Add Entry" }).click();

  const regionInput = page.getByLabel("Region", { exact: true });
  const noteInput = page.getByLabel("Note", { exact: true });
  await regionInput.fill("East");
  await noteInput.fill("Original note");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("East", { exact: true })).toBeVisible();
  await expect(page.getByText("Original note", { exact: true })).toBeVisible();

  await page.getByRole("link", { name: "Log Settings" }).click();
  const first = page.getByRole("main").locator("fieldset").first();
  const second = page.getByRole("main").locator("fieldset").nth(1);
  await first.getByLabel("Label", { exact: true }).fill("Area");
  await first.getByLabel("Help text").fill("Where the event happened");
  await first.getByLabel("Default value", { exact: true }).fill("New default");
  await first.getByLabel("Order").fill("1");
  await second.getByLabel("Order").fill("0");
  const followUp = await addField(page, "Short text", "Follow-up");
  await followUp.getByRole("checkbox", { name: "Required" }).click();
  await page.getByRole("button", { name: "Save Fields" }).click();
  await expect(page.getByText("Fields saved.")).toBeVisible();
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await page.getByRole("link", { name: "Back to History" }).click();

  await expect(page.getByText("Where the event happened", { exact: true })).toHaveCount(0);
  await expect(
    page.getByRole("heading", { name: "Field configuration", exact: true })
  ).toBeVisible();
  await expect(page.getByText("East", { exact: true })).toBeVisible();
  await expect(page.getByText("Original note", { exact: true })).toBeVisible();
  await expect(page.getByText("Area", { exact: true })).toBeVisible();
  await expect(page.getByText("Note", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Add Entry" }).click();
  const areaInput = page.getByLabel("Area", { exact: true });
  const newNoteInput = page.getByLabel("Note", { exact: true });
  const followUpInput = page.getByLabel("Follow-up", { exact: true });
  await expect(areaInput).toHaveValue("New default");
  await expect(newNoteInput).toHaveValue("");
  await expect(followUpInput).toHaveValue("");
  const noteControlId = await newNoteInput.getAttribute("id");
  const areaControlId = await areaInput.getAttribute("id");
  const followUpControlId = await followUpInput.getAttribute("id");
  expect(
    await page.evaluate(
      ({ note, area, followUp }: { note: string; area: string; followUp: string }) => {
        const noteElement = document.getElementById(note);
        const areaElement = document.getElementById(area);
        const followUpElement = document.getElementById(followUp);
        if (!noteElement || !areaElement || !followUpElement) {
          return { noteBeforeArea: false, areaBeforeFollowUp: false };
        }
        return {
          noteBeforeArea: (noteElement.compareDocumentPosition(areaElement) & 4) !== 0,
          areaBeforeFollowUp: (areaElement.compareDocumentPosition(followUpElement) & 4) !== 0,
        };
      },
      {
        note: noteControlId ?? "",
        area: areaControlId ?? "",
        followUp: followUpControlId ?? "",
      }
    )
  ).toEqual({ noteBeforeArea: true, areaBeforeFollowUp: true });

  await page.getByLabel("Date & Time").fill("2026-06-15T11:00");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByText("Follow-up is required.", { exact: true })).toBeVisible();
  await followUpInput.fill("Ask about photos");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  // Wait for the history page, then open the notes of the shared day card.
  await expect(
    page.getByRole("heading", { name: "Field configuration", exact: true })
  ).toBeVisible();
  await expect(page.getByText("Ask about photos", { exact: true })).toBeVisible();

  await openEntry(page, "Original note");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(areaInput).toHaveValue("East");
  await expect(newNoteInput).toHaveValue("Original note");
  await expect(followUpInput).toHaveValue("");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByText("Follow-up is required.", { exact: true })).toBeVisible();
  await expect(newNoteInput).toHaveValue("Original note");
  await followUpInput.fill("Confirm the area");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(
    page.getByRole("heading", { name: "Field configuration", exact: true })
  ).toBeVisible();
  await expect(page.getByText("Confirm the area", { exact: true })).toBeVisible();
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(
    page.getByRole("heading", { name: "Field configuration", exact: true })
  ).toBeVisible();
  await expect(page.getByText("Confirm the area", { exact: true })).toBeVisible();
  await expect(page.getByText("East", { exact: true })).toBeVisible();
});

test("basic fields provide defaults, validation, history, editing, and offline persistence", async ({
  page,
}) => {
  test.setTimeout(120_000);
  await createBlankLog(page, "Basic fields");

  const title = await addField(page, "Short text", "Title");
  await title.getByLabel("Help text").fill("A short Entry title");
  await title.getByLabel("Max length (optional)").fill("40");
  await title.getByLabel("Default value", { exact: true }).fill("Default title");
  await title.getByRole("checkbox", { name: "Required" }).click();

  const notes = await addField(page, "Multiline text", "Notes");
  await notes.getByLabel("Help text").fill("Details on separate lines");
  await notes.getByLabel("Max length (optional)").fill("100");
  await notes.getByLabel("Default value", { exact: true }).fill("First line\nSecond line");

  const completed = await addField(page, "Yes/No", "Completed");
  await completed.getByLabel("Help text").fill("Whether this is complete");
  await completed.getByRole("checkbox", { name: "Default value", exact: true }).click();

  const date = await addField(page, "Date", "Due date");
  await date.getByLabel("Default value", { exact: true }).fill("2026-06-15");
  await date.getByRole("checkbox", { name: "Required" }).click();

  const time = await addField(page, "Time", "Due time");
  await time.getByLabel("Default value", { exact: true }).fill("08:30");
  await time.getByRole("checkbox", { name: "Required" }).click();

  const dateTime = await addField(page, "Date and time", "Review at");
  await dateTime.getByLabel("Default value", { exact: true }).fill("2026-06-15T09:45");
  await dateTime.getByRole("checkbox", { name: "Required" }).click();

  const image = await addField(page, "Image", "Evidence");
  await image.getByLabel("Help text").fill("Attach supporting evidence");
  await image.getByLabel("Minimum images").fill("1");

  await page.getByRole("button", { name: "Save Fields" }).click();
  await expect(page.getByText("Fields saved.")).toBeVisible();
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await page.getByRole("link", { name: "Back to History" }).click();
  await page.getByRole("button", { name: "Add Entry" }).click();

  const titleInput = page.getByLabel("Title", { exact: true });
  const notesInput = page.getByLabel("Notes", { exact: true });
  const completedInput = page.getByRole("checkbox", { name: "Completed", exact: true });
  const dateInput = page.getByLabel("Due date", { exact: true });
  const timeInput = page.getByLabel("Due time", { exact: true });
  const dateTimeInput = page.getByLabel("Review at", { exact: true });
  await expect(titleInput).toHaveValue("Default title");
  await expect(page.getByText("A short Entry title", { exact: true })).toBeVisible();
  await expect(notesInput).toHaveValue("First line\nSecond line");
  await expect(completedInput).toBeChecked();
  await expect(dateInput).toHaveValue("2026-06-15");
  await expect(timeInput).toHaveValue("08:30");
  await expect(dateTimeInput).toHaveValue("2026-06-15T09:45");
  await expect(page.getByText("Attach supporting evidence", { exact: true })).toBeVisible();

  await page.getByLabel("Date & Time").fill("2026-06-15T10:00");
  await titleInput.fill("   ");
  await notesInput.fill("x".repeat(101));
  await dateInput.fill("");
  await timeInput.fill("");
  await dateTimeInput.fill("");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByText("Title is required.", { exact: true })).toBeVisible();
  await expect(
    page.getByText("Notes must be at most 100 characters.", { exact: true })
  ).toBeVisible();
  await expect(page.getByText("Due date is required.", { exact: true })).toBeVisible();
  await expect(page.getByText("Due time is required.", { exact: true })).toBeVisible();
  await expect(page.getByText("Review at is required.", { exact: true })).toBeVisible();
  await expect(page.getByText("Evidence needs at least 1 image.", { exact: true })).toBeVisible();

  await dateInput.fill("2026-06-16");
  await timeInput.fill("07:15");
  await dateTimeInput.fill("2026-06-16T07:30");
  await titleInput.fill("Morning record");
  await notesInput.fill("Persistent notes");
  await addPhoto(page);
  await page.getByLabel("Image caption").fill("Evidence attachment");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  await expect(page.getByRole("heading", { name: "Basic fields", exact: true })).toBeVisible();
  await expect(page.getByText("Morning record", { exact: true })).toBeVisible();
  await expect(page.getByText("Persistent notes", { exact: true })).toBeVisible();
  await expect(page.getByText("Yes", { exact: true })).toBeVisible();
  await expect(page.getByText("2026-06-16", { exact: true })).toBeVisible();
  await expect(page.getByText("07:15", { exact: true })).toBeVisible();
  await expect(page.getByText("2026-06-16T07:30:00.000Z", { exact: true })).toBeVisible();
  await expect(page.getByRole("img", { name: "Evidence attachment" })).toBeVisible();

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByText("Morning record", { exact: true })).toBeVisible();
  await openEntry(page, "Morning record");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(titleInput).toHaveValue("Morning record");
  await expect(notesInput).toHaveValue("Persistent notes");
  await expect(dateInput).toHaveValue("2026-06-16");
  await expect(timeInput).toHaveValue("07:15");
  await expect(dateTimeInput).toHaveValue("2026-06-16T07:30");
  await titleInput.fill("Edited record");
  await completedInput.click();
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("Edited record", { exact: true })).toBeVisible();
  await expect(page.getByText("No", { exact: true })).toBeVisible();
  await openEntry(page, "Edited record");
  await deleteOpenEntry(page);
  await expect(page.getByText("No Entries Yet", { exact: true })).toBeVisible();
});

test("required choice group announces help and focuses its error", async ({ page }) => {
  await createBlankLog(page, "Checklist");
  const field = await addField(page, "Multiple choice", "Activities");
  await field.getByLabel("Help text").fill("Select an activity");
  await field.getByRole("checkbox", { name: "Required" }).click();
  await field.getByLabel("Option label").first().fill("Walk");
  await page.getByRole("button", { name: "Save Fields" }).click();
  await expect(page.getByText("Fields saved.")).toBeVisible();
  await page.getByRole("link", { name: "Back to History" }).click();
  await page.getByRole("button", { name: "Add Entry" }).click();
  await page.getByRole("button", { name: "Save Entry" }).click();
  const group = page.getByRole("group", { name: "Activities" });
  await expect(group).toBeFocused();
  await expect(group).toHaveAccessibleDescription("Select an activity Activities is required.");
  await expect(page.getByLabel("Date & Time")).toHaveId("occurred-at");
});

test("collapsed rail keeps names and returns focus after a short dialog", async ({ page }) => {
  const skip = page.getByRole("link", { name: /Skip to/ });
  await expect(skip).toHaveCount(1);
  await skip.press("Enter");
  await expect(page.getByRole("main")).toBeFocused();
  await page.getByRole("button", { name: "Collapse sidebar" }).click();
  const rail = page.getByRole("complementary");
  await expect(rail.getByRole("link", { name: /Logger/ })).toBeVisible();
  const create = rail.getByRole("button", { name: "New Log" });
  await create.press("Enter");
  await page.setViewportSize({ width: 1100, height: 340 });
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeInViewport({ ratio: 1 });
  await dialog.getByRole("button", { name: /Start from blank/ }).click();
  await page.keyboard.press("Escape");
  await expect(create).toBeFocused();
  await page.setViewportSize({ width: 375, height: 600 });
  await expect(page.getByRole("link", { name: "Logs", exact: true })).toHaveAttribute(
    "aria-current",
    "page"
  );
});
