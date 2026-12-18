import { expect, type Page, test } from "@playwright/test";

const photo = {
  name: "photo.png",
  mimeType: "image/png",
  buffer: Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
    "base64"
  ),
};

async function addPhoto(page: Page) {
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Add image" }).click();
  await (await chooser).setFiles(photo);
  await expect(page.getByRole("img", { name: "New attachment preview" })).toBeVisible();
}

async function newEntry(page: Page, occurredAt: string) {
  await page.getByRole("button", { name: "Add Entry" }).click();
  await page.getByLabel("Date & Time").fill(occurredAt);
}

function historyGroup(page: Page, name: string) {
  return page.locator("section").filter({
    has: page.getByRole("heading", { name, exact: true, level: 2 }),
  });
}

/** A day card is one named region that holds every Entry and Summary of that day. */
function dayCard(page: Page, name: string) {
  return page.getByRole("region", { name, exact: true });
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

test.use({ locale: "en-US", timezoneId: "UTC" });

test.beforeEach(async ({ page, context }) => {
  await page.goto("/");
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(
    page.getByRole("status", { name: "Cloud backup: Local only", exact: true }).first()
  ).toBeVisible();
});

interface SickVariant {
  patient: "Child" | "Adult";
  logName: "Sick Child" | "Sick Adult";
  fields: readonly string[];
  tempTaken: string;
  liquidType?: string;
}

async function exerciseSickVariant(page: Page, variant: SickVariant) {
  await page.getByRole("button", { name: "New Log" }).click();
  const createDialog = page.getByRole("dialog", { name: "Create a Log" });
  await createDialog.getByRole("button", { name: /^Sick Tracker/ }).click();
  await createDialog
    .getByRole("combobox", { name: "Patient", exact: true })
    .selectOption({ label: variant.patient });
  await expect(
    createDialog.getByRole("region", { name: "Field preview" }).getByRole("listitem")
  ).toHaveText(variant.fields);
  await createDialog.getByRole("button", { name: `Create ${variant.logName}` }).click();
  await expect(page.getByRole("heading", { name: variant.logName, exact: true })).toBeVisible();

  await newEntry(page, "2026-06-08T08:00");
  await expect(page.getByLabel("Diapers", { exact: true })).toHaveCount(0);
  if (!variant.liquidType) {
    await expect(page.getByRole("combobox", { name: "Liquid type", exact: true })).toHaveCount(0);
  }
  await page
    .getByRole("combobox", { name: "Medicine", exact: true })
    .selectOption({ label: "Acetaminophen (Tylenol)" });
  await page.getByLabel("Dose", { exact: true }).fill("120");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  await newEntry(page, "2026-06-08T12:30");
  await page.getByLabel("Temperature", { exact: true }).fill("101.2");
  await page
    .getByRole("combobox", { name: "Temp taken", exact: true })
    .selectOption({ label: variant.tempTaken });
  await page.getByLabel("Liquids", { exact: true }).fill("90");
  if (variant.liquidType) {
    await page
      .getByRole("combobox", { name: "Liquid type", exact: true })
      .selectOption({ label: variant.liquidType });
  }
  await page.getByLabel("Ate food?", { exact: true }).click();
  await page.getByLabel("Notes", { exact: true }).fill("Care check");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  const day = dayCard(page, "Mon, Jun 8, 2026");
  await expect(day).toBeVisible();
  for (const text of [
    "120 mg",
    "Acetaminophen (Tylenol)",
    "101.2 °F",
    variant.tempTaken,
    "90 mL",
    ...(variant.liquidType ? [variant.liquidType] : []),
    "Care check",
  ]) {
    await expect(day.getByText(text, { exact: true })).toBeVisible();
  }

  await openEntry(page, "Acetaminophen");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(page.getByLabel("Dose", { exact: true })).toHaveValue("120");
  await page.getByLabel("Dose", { exact: true }).fill("160");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(day.getByText("160 mg", { exact: true })).toBeVisible();

  await openEntry(page, "Care check");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(page.getByLabel("Temperature", { exact: true })).toHaveValue("101.2");
  await expect(
    page
      .getByRole("combobox", { name: "Temp taken", exact: true })
      .getByRole("option", { selected: true })
  ).toHaveText(variant.tempTaken);
  if (variant.liquidType) {
    await expect(
      page
        .getByRole("combobox", { name: "Liquid type", exact: true })
        .getByRole("option", { selected: true })
    ).toHaveText(variant.liquidType);
  }
  await expect(page.getByLabel("Ate food?", { exact: true })).toBeChecked();
  await page.getByLabel("Temperature", { exact: true }).fill("100.8");
  await page.getByLabel("Liquids", { exact: true }).fill("80");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  const reloadedDay = dayCard(page, "Mon, Jun 8, 2026");
  for (const text of [
    "160 mg",
    "100.8 °F",
    variant.tempTaken,
    "80 mL",
    ...(variant.liquidType ? [variant.liquidType] : []),
    "Care check",
  ]) {
    await expect(reloadedDay.getByText(text, { exact: true })).toBeVisible();
  }
}

test("Sick Child supports configuration, partial Entries, editing, and offline history", async ({
  page,
}) => {
  await exerciseSickVariant(page, {
    patient: "Child",
    logName: "Sick Child",
    fields: [
      "Temperature",
      "Temp taken",
      "Medicine",
      "Dose",
      "Liquids",
      "Liquid type",
      "Ate food?",
      "Notes",
    ],
    tempTaken: "Oral",
    liquidType: "Juice",
  });
});

test("Sick Adult supports configuration, partial Entries, editing, and offline history", async ({
  page,
}) => {
  await exerciseSickVariant(page, {
    patient: "Adult",
    logName: "Sick Adult",
    fields: ["Temperature", "Temp taken", "Medicine", "Dose", "Liquids", "Ate food?", "Notes"],
    tempTaken: "Ear",
  });
});

test("Sick Baby supports configuration, partial Entries, editing, and offline history", async ({
  page,
}) => {
  await page.getByRole("button", { name: "New Log" }).click();
  const createDialog = page.getByRole("dialog", { name: "Create a Log" });
  await expect(createDialog.getByRole("button", { name: /^Sick Tracker/ })).toContainText(
    "Temperature"
  );
  await createDialog.getByRole("button", { name: /^Sick Tracker/ }).click();
  const patient = createDialog.getByRole("combobox", { name: "Patient", exact: true });
  await expect(patient).toHaveValue("baby");
  await expect(patient.getByRole("option")).toHaveText(["Baby", "Child", "Adult"]);
  for (const label of [
    "Temperature",
    "Temp taken",
    "Medicine",
    "Dose",
    "Diapers",
    "Liquids",
    "Liquid type",
    "Ate food?",
    "Notes",
  ]) {
    await expect(createDialog.getByText(label, { exact: true })).toBeVisible();
  }
  await createDialog.getByRole("button", { name: "All templates" }).click();
  await createDialog.getByRole("button", { name: /^Sick Tracker/ }).click();
  await expect(patient).toHaveValue("baby");
  await createDialog.getByRole("button", { name: "Create Sick Baby" }).click();
  await expect(page.getByRole("heading", { name: "Sick Baby", exact: true })).toBeVisible();

  await newEntry(page, "2026-06-08T08:00");
  await page
    .getByRole("combobox", { name: "Medicine", exact: true })
    .selectOption({ label: "Acetaminophen (Tylenol)" });
  await page.getByLabel("Dose", { exact: true }).fill("120");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("120 mg", { exact: true })).toBeVisible();

  await newEntry(page, "2026-06-08T12:30");
  await page.getByLabel("Temperature", { exact: true }).fill("101.2");
  await page
    .getByRole("combobox", { name: "Temp taken", exact: true })
    .selectOption({ label: "Rectal" });
  await page.getByLabel("Diapers", { exact: true }).fill("2");
  await page.getByLabel("Liquids", { exact: true }).fill("90");
  await page
    .getByRole("combobox", { name: "Liquid type", exact: true })
    .selectOption({ label: "Formula" });
  await page.getByLabel("Ate food?", { exact: true }).click();
  await page.getByLabel("Notes", { exact: true }).fill("Care check");
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  const day = dayCard(page, "Mon, Jun 8, 2026");
  await expect(day).toBeVisible();
  for (const text of [
    "120 mg",
    "Acetaminophen (Tylenol)",
    "101.2 °F",
    "Rectal",
    "2 diapers",
    "90 mL",
    "Formula",
    "Care check",
  ]) {
    await expect(day.getByText(text, { exact: true })).toBeVisible();
  }

  await openEntry(page, "Acetaminophen");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(page.getByLabel("Dose", { exact: true })).toHaveValue("120");
  await page.getByLabel("Dose", { exact: true }).fill("160");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(day.getByText("160 mg", { exact: true })).toBeVisible();

  await openEntry(page, "Care check");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(page.getByLabel("Temperature", { exact: true })).toHaveValue("101.2");
  await expect(page.getByLabel("Diapers", { exact: true })).toHaveValue("2");
  await expect(page.getByLabel("Ate food?", { exact: true })).toBeChecked();
  await page.getByLabel("Temperature", { exact: true }).fill("100.8");
  await page.getByLabel("Diapers", { exact: true }).fill("3");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  const reloadedDay = dayCard(page, "Mon, Jun 8, 2026");
  await expect(reloadedDay.getByText("160 mg", { exact: true })).toBeVisible();
  await expect(reloadedDay.getByText("100.8 °F", { exact: true })).toBeVisible();
  await expect(reloadedDay.getByText("3 diapers", { exact: true })).toBeVisible();
  await expect(reloadedDay.getByText("Care check", { exact: true })).toBeVisible();
});

test("temporary grouping survives history navigation but resets on reload", async ({ page }) => {
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /^Meals/ }).click();
  const grouping = page.getByRole("combobox", { name: "History grouping" });
  await grouping.selectOption("week");
  await page.getByRole("link", { name: "Log Settings" }).click();
  await page.getByRole("link", { name: "Back to History" }).click();
  await expect(grouping).toHaveValue("week");
  await expect(page.getByText("Temporary", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Restore default" }).click();
  await expect(grouping).toHaveValue("day");
  await grouping.selectOption("month");
  await page.reload();
  await expect(grouping).toHaveValue("day");
  await expect(page.getByText("Temporary", { exact: true })).toHaveCount(0);
});

test("Meals keeps repeated and unscheduled Entries and a Summary across offline history views", async ({
  page,
  context,
}) => {
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /^Meals/ }).click();
  await page.getByRole("link", { name: "Log Settings" }).click();
  const schedule = page.getByRole("checkbox", { name: "Reminder schedule enabled" });
  await expect(schedule).not.toBeChecked();
  await schedule.click();
  await expect(page.getByLabel("Reminder time 1", { exact: true })).toHaveValue("08:00");
  await expect(page.getByLabel("Reminder time 2", { exact: true })).toHaveValue("12:30");
  await expect(page.getByLabel("Reminder time 3", { exact: true })).toHaveValue("18:30");
  await page.getByRole("button", { name: "Save Schedule" }).click();
  await expect(page.getByText("Schedule saved.")).toBeVisible();
  await page.getByRole("link", { name: "Back to History" }).click();

  for (const [time, note] of [
    ["2026-06-08T08:00", "Oatmeal"],
    ["2026-06-08T15:45", "Afternoon snack"],
    ["2026-06-07T13:00", "Sunday lunch"],
    ["2026-06-08T08:00", "Toast"],
  ] as const) {
    await newEntry(page, time);
    await addPhoto(page);
    await page.getByLabel("Notes", { exact: true }).fill(note);
    await page.getByRole("button", { name: "Save Entry" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    // Wait for the history page, then read the note of that day card.
    await expect(page.getByRole("heading", { name: "Meals", exact: true })).toBeVisible();
    await expect(
      page.getByText(note, { exact: true }).locator("xpath=self::p").last()
    ).toBeVisible();
  }

  const summary = "More fruit this week";
  const summaryTime = "Summary · Jun 8, 2026, 2:15 AM";
  // The Add Summary button sits on the group the new Summary joins.
  await dayCard(page, "Mon, Jun 8, 2026").getByRole("button", { name: "Add Summary" }).click();
  await page.getByLabel("Summary Time", { exact: true }).fill("2026-06-08T02:15");
  await page.getByLabel("Summary", { exact: true }).fill(summary);
  await page.getByRole("button", { name: "Save Summary" }).click();
  await expect(
    dayCard(page, "Mon, Jun 8, 2026").getByRole("button", { name: "Add Summary" })
  ).toBeEnabled();

  const grouping = page.getByRole("combobox", { name: "History grouping" });
  const headings = page.getByRole("heading", { level: 2 });
  const assertDayCards = async (owner: Page, recent: string, older?: string) => {
    // One card per day: each day is a single named region; its photos are grid
    // tiles and its Summary stays a row.
    for (const label of older ? [recent, older] : [recent]) {
      await expect(dayCard(owner, label)).toHaveCount(1);
    }
    const current = dayCard(owner, recent);
    await expect(current.getByRole("listitem")).toHaveCount(3);
    await expect(current.getByRole("article")).toHaveCount(1);
    // Record actions live in the details dialog, so no tile carries one.
    await expect(current.getByRole("button", { name: "Edit", exact: true })).toHaveCount(0);
    await expect(current.getByRole("button", { name: "Delete", exact: true })).toHaveCount(0);
    await expect(current.getByRole("button", { name: /^(Show|Hide) notes$/ })).toHaveCount(0);
    for (const text of ["Oatmeal", "Toast", "Afternoon snack", summary, summaryTime]) {
      await expect(current.getByText(text, { exact: true }).last()).toBeVisible();
    }
    // Each Entry keeps its photo inside the day card.
    await expect(current.getByRole("img")).toHaveCount(3);
    await expect(current.getByRole("img", { name: "New attachment preview" })).toHaveCount(0);
    if (older) {
      await expect(dayCard(owner, older).getByRole("listitem")).toHaveCount(1);
      await expect(
        dayCard(owner, older).getByText("Sunday lunch").locator("xpath=self::p").last()
      ).toBeVisible();
    }
  };
  const assertGroups = async (recent: string, older?: string) => {
    await expect(headings).toHaveText(older ? [recent, older] : [recent]);
    const current = historyGroup(page, recent);
    for (const text of ["Oatmeal", "Toast", "Afternoon snack", summary, summaryTime]) {
      await expect(current.getByText(text, { exact: true }).last()).toBeVisible();
    }
    await expect(
      historyGroup(page, older ?? recent)
        .getByText("Sunday lunch")
        .locator("xpath=self::p")
        .last()
    ).toBeVisible();
  };

  await expect(grouping.getByRole("option", { selected: true })).toHaveText("By day (default)");
  await assertGroups("Mon, Jun 8, 2026", "Sun, Jun 7, 2026");
  await assertDayCards(page, "Mon, Jun 8, 2026", "Sun, Jun 7, 2026");
  await grouping.selectOption({ label: "By week" });
  await assertGroups("Week of Mon, Jun 8, 2026", "Week of Mon, Jun 1, 2026");
  await expect(historyGroup(page, "Week of Mon, Jun 8, 2026").getByRole("article")).toHaveCount(0);
  await grouping.selectOption({ label: "By month" });
  await assertGroups("June 2026");
  await expect(historyGroup(page, "June 2026").getByRole("article")).toHaveCount(0);
  await grouping.selectOption({ label: "No grouping" });
  await assertGroups("All history");
  await expect(page.getByText(/^(Summary · )?Jun [78], 2026, /)).toHaveText([
    "Jun 8, 2026, 3:45 PM",
    "Jun 8, 2026, 8:00 AM",
    "Jun 8, 2026, 8:00 AM",
    summaryTime,
    "Jun 7, 2026, 1:00 PM",
  ]);

  await page.close();
  const reopened = await context.newPage();
  expect((await reopened.goto("/"))?.fromServiceWorker()).toBe(true);
  await reopened
    .getByRole("main")
    .getByRole("link", { name: /^Meals/ })
    .click();
  await expect(reopened.getByRole("heading", { level: 2 })).toHaveText([
    "Mon, Jun 8, 2026",
    "Sun, Jun 7, 2026",
  ]);
  await expect(reopened.getByRole("button", { name: "Edit", exact: true })).toHaveCount(0);
  await expect(reopened.getByText(summaryTime, { exact: true })).toBeVisible();
  await expect(reopened.getByText(summary, { exact: true })).toBeVisible();
  // The day cards survive the offline reopen.
  await assertDayCards(reopened, "Mon, Jun 8, 2026", "Sun, Jun 7, 2026");

  await reopened.getByRole("link", { name: "Log Settings" }).click();
  await reopened.getByLabel("Time Zone").fill("America/New_York");
  await reopened.getByRole("button", { name: "Save Settings" }).click();
  await expect(reopened.getByText("Settings saved.")).toBeVisible();
  await reopened.getByRole("link", { name: "Back to History" }).click();
  await expect(reopened.getByRole("heading", { name: "Meals", exact: true })).toBeVisible();
  const sunday = historyGroup(reopened, "Sun, Jun 7, 2026");
  // The time zone change puts the Sunday Entry and the Summary in one card.
  await expect(sunday.getByText(summary, { exact: true })).toBeVisible();
  await expect(sunday.getByText("Summary · Jun 7, 2026, 10:15 PM", { exact: true })).toBeVisible();
  await reopened
    .getByRole("combobox", { name: "History grouping" })
    .selectOption({ label: "By month" });
  const june = historyGroup(reopened, "June 2026");
  await expect(reopened.getByRole("heading", { name: "June 2026", exact: true })).toBeVisible();
  await expect(june.getByText(summary, { exact: true })).toBeVisible();

  const edited = "More fruit and oats";
  await reopened.getByRole("button", { name: new RegExp(summary) }).click();
  await reopened.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(reopened.getByLabel("Summary Time", { exact: true })).toHaveValue(
    "2026-06-07T22:15"
  );
  await expect(reopened.getByLabel("Summary", { exact: true })).toHaveValue(summary);
  await reopened.getByLabel("Summary Time", { exact: true }).fill("2026-06-09T09:30");
  await reopened.getByLabel("Summary", { exact: true }).fill(edited);
  await reopened.getByRole("button", { name: "Save Summary" }).click();
  await expect(june.getByRole("button", { name: "Add Summary" })).toBeEnabled();
  await expect(reopened.getByText(edited, { exact: true })).toBeVisible();
  await expect(reopened.getByText(summary, { exact: true })).toHaveCount(0);
  expect((await reopened.reload())?.fromServiceWorker()).toBe(true);
  const tuesday = historyGroup(reopened, "Tue, Jun 9, 2026");
  await expect(tuesday.getByText(edited, { exact: true })).toBeVisible();
  await expect(tuesday.getByText("Summary · Jun 9, 2026, 9:30 AM")).toBeVisible();
  await tuesday.getByRole("button", { name: new RegExp(edited) }).click();
  await reopened.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  const confirm = reopened.getByRole("dialog").filter({ hasText: "Delete this summary?" });
  await expect(confirm).toBeVisible();
  await confirm.getByRole("button", { name: "Delete summary" }).click();
  await expect(tuesday).toHaveCount(0);
  expect((await reopened.reload())?.fromServiceWorker()).toBe(true);
  await expect(
    reopened.getByRole("heading", { name: "Mon, Jun 8, 2026", exact: true })
  ).toBeVisible();
  await expect(
    reopened.getByText("Oatmeal", { exact: true }).locator("xpath=self::p").last()
  ).toBeVisible();
  await expect(reopened.getByText(edited, { exact: true })).toHaveCount(0);
});

test("Walks preserves selectable units and does not convert amounts when edited offline", async ({
  page,
}) => {
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /^Walks/ }).click();
  await expect(page.getByRole("heading", { name: "Walks", exact: true })).toBeVisible();
  await newEntry(page, "2026-06-08T07:00");
  const distance = page.getByLabel("Distance", { exact: true });
  const duration = page.getByLabel("Duration", { exact: true });
  const units = page.getByRole("combobox", { name: "Unit", exact: true });
  const distanceUnit = units.filter({ has: page.getByRole("option", { name: "Kilometers (km)" }) });
  const durationUnit = units.filter({ has: page.getByRole("option", { name: "Minutes (min)" }) });
  const notes = page.getByLabel("Notes", { exact: true });
  await expect(distanceUnit.getByRole("option", { selected: true })).toHaveText("Kilometers (km)");
  await expect(durationUnit.getByRole("option", { selected: true })).toHaveText("Minutes (min)");
  await expect(page.getByRole("button", { name: "Add image" })).toBeVisible();
  await distance.fill("2.50");
  await duration.fill("1");
  await notes.fill("Riverside path\nSteep climb at the end");
  await distanceUnit.selectOption({ label: "Miles (mi)" });
  await durationUnit.selectOption({ label: "Hours (h)" });
  await page.getByRole("button", { name: "Save Entry" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("2.50 mi", { exact: true })).toBeVisible();

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByText("2.50 mi", { exact: true })).toBeVisible();
  await expect(page.getByText("1 h", { exact: true })).toBeVisible();
  await openEntry(page, "Riverside");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(notes).toHaveValue("Riverside path\nSteep climb at the end");
  await expect(distanceUnit.getByRole("option", { selected: true })).toHaveText("Miles (mi)");
  await expect(durationUnit.getByRole("option", { selected: true })).toHaveText("Hours (h)");
  await distanceUnit.selectOption({ label: "Kilometers (km)" });
  await durationUnit.selectOption({ label: "Minutes (min)" });
  await expect(distance).toHaveValue("2.50");
  await expect(duration).toHaveValue("1");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("2.50 km", { exact: true })).toBeVisible();
  await expect(page.getByText("1 min", { exact: true })).toBeVisible();
  await openEntry(page, "Riverside");
  await deleteOpenEntry(page);
  await expect(page.getByText("No Entries Yet", { exact: true })).toBeVisible();
});

test("Kick Counts validates whole kicks and keeps history when a field is replaced offline", async ({
  page,
}) => {
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /^Kick Counts/ }).click();
  await newEntry(page, "2026-06-08T21:00");
  const count = page.getByLabel("Kicks", { exact: true });
  const save = page.getByRole("button", { name: "Save Entry" });
  await expect(page.getByText("kicks", { exact: true })).toBeVisible();
  await count.fill("2.5");
  await save.click();
  await expect(page.getByText("This field only accepts whole numbers.")).toBeVisible();
  await count.fill("3");
  await page.getByLabel("Notes", { exact: true }).fill("Before bed");
  await save.click();
  await expect(page.getByText("3 kicks", { exact: true })).toBeVisible();
  await openEntry(page, "Before bed");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(count).toHaveValue("3");
  await count.fill("4");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("4 kicks", { exact: true })).toBeVisible();

  await page.getByRole("link", { name: "Log Settings" }).click();
  await expect(page.getByRole("checkbox", { name: "Reminder schedule enabled" })).not.toBeChecked();
  await page.getByLabel("Log Name").fill("Night kicks");
  await page.getByRole("button", { name: "Save Settings" }).click();
  await expect(page.getByText("Settings saved.")).toBeVisible();
  await page
    .getByRole("group", { name: /^Kicks\b/ })
    .getByRole("button", { name: "Archive (keeps history)" })
    .click();
  await page
    .getByRole("combobox", { name: "New field kind" })
    .selectOption({ label: "Single choice" });
  await page.getByRole("button", { name: "Add Field" }).click();
  const replacement = page.getByRole("group", { name: /^Single choice/ });
  await replacement.getByLabel("Option label").fill("Small group");
  await replacement.getByRole("checkbox", { name: "Required" }).click();
  await replacement.getByLabel("Label", { exact: true }).fill("Group size");
  await page.getByRole("button", { name: "Save Fields" }).click();
  await expect(page.getByText("Fields saved.")).toBeVisible();
  await page.getByRole("link", { name: "Back to History" }).click();
  await expect(page.getByText("Kicks (archived)", { exact: true })).toBeVisible();
  await expect(page.getByText("4 kicks", { exact: true })).toBeVisible();

  await newEntry(page, "2026-06-09T21:00");
  await page.getByRole("combobox", { name: "Group size" }).selectOption({ label: "Small group" });
  await expect(count).toHaveCount(0);
  await save.click();
  await expect(page.getByText("Small group", { exact: true })).toBeVisible();
  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("heading", { name: "Night kicks", exact: true })).toBeVisible();
  await expect(page.getByText("4 kicks", { exact: true })).toBeVisible();
  await expect(page.getByText("Before bed", { exact: true })).toBeVisible();
  await expect(page.getByText("Small group", { exact: true })).toBeVisible();
  const oldDay = historyGroup(page, "Mon, Jun 8, 2026");
  await openEntry(page, "Before bed");
  await deleteOpenEntry(page);
  await expect(oldDay).toHaveCount(0);
  await expect(page.getByText("Small group", { exact: true })).toBeVisible();

  await page.getByRole("link", { name: "All Logs" }).click();
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /^Kick Counts/ }).click();
  await expect(page.getByRole("heading", { name: "Kick Counts", exact: true })).toBeVisible();
  await expect(page.getByText("No Entries Yet", { exact: true })).toBeVisible();
  await newEntry(page, "2026-06-09T21:00");
  await expect(count).toBeVisible();
  await expect(page.getByText("kicks", { exact: true })).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Group size" })).toHaveCount(0);
});

test("Bowel Movements requires a photo and keeps its history editable after offline reload", async ({
  page,
}) => {
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /^Bowel Movements/ }).click();
  await expect(page.getByRole("heading", { name: "Bowel Movements", exact: true })).toBeVisible();
  await newEntry(page, "2026-06-08T07:30");
  const description = page.getByLabel("Description", { exact: true });
  const save = page.getByRole("button", { name: "Save Entry" });
  await description.fill("Morning record");
  await save.click();
  await expect(page.getByText("Photo needs at least 1 image.", { exact: true })).toBeVisible();
  await addPhoto(page);
  await page.getByLabel("Image caption").fill("Reference photo");
  await save.click();
  await expect(
    historyGroup(page, "Mon, Jun 8, 2026").getByText("Morning record").locator("xpath=self::p")
  ).toBeVisible();

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  const image = page.getByRole("img", { name: "Reference photo", exact: true });
  await expect(image).toBeVisible();
  await expect(image).toHaveJSProperty("naturalWidth", 1);
  await openEntry(page, "Morning record");
  await page.getByRole("dialog").getByRole("button", { name: "Edit" }).click();
  await expect(description).toHaveValue("Morning record");
  await description.fill("Corrected record");
  await page.getByLabel("Date & Time").fill("2026-06-07T07:30");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const sunday = historyGroup(page, "Sun, Jun 7, 2026");
  await expect(sunday.getByText("Corrected record").locator("xpath=self::p")).toBeVisible();
  await expect(sunday.getByRole("img", { name: "Reference photo" })).toBeVisible();
  await expect(historyGroup(page, "Mon, Jun 8, 2026")).toHaveCount(0);

  await openEntry(page, "Corrected record");
  await deleteOpenEntry(page);
  await expect(page.getByText("No Entries Yet", { exact: true })).toBeVisible();
});
