import { type BrowserContext, expect, type Page, test } from "@playwright/test";

declare global {
  interface Window {
    notificationProbe: {
      requests: number;
      delivered: { title: string; body?: string }[];
    };
  }
}

const beforeReminder = "2026-06-15T19:59:00Z";
const afterReminder = "2026-06-15T20:00:30Z";

test.use({ locale: "en-US", timezoneId: "UTC" });

async function installNotifications(
  context: BrowserContext,
  initial: NotificationPermission | "unsupported",
  response: NotificationPermission = "granted"
) {
  await context.addInitScript(
    ({ initial, response }) => {
      const probe: Window["notificationProbe"] = { requests: 0, delivered: [] };
      window.notificationProbe = probe;
      Object.defineProperty(window, "Notification", {
        configurable: true,
        value:
          initial === "unsupported"
            ? undefined
            : class TestNotification {
                static permission =
                  (sessionStorage.getItem(
                    "test-notification-permission"
                  ) as NotificationPermission | null) ?? initial;

                static async requestPermission() {
                  probe.requests++;
                  TestNotification.permission = response;
                  sessionStorage.setItem("test-notification-permission", response);
                  return response;
                }

                constructor(title: string, options?: NotificationOptions) {
                  probe.delivered.push({ title, body: options?.body });
                }
              },
      });
    },
    { initial, response }
  );
}

async function pauseClock(page: Page, time = beforeReminder) {
  await page.clock.install({ time: new Date(Date.parse(time) - 60_000) });
  await page.clock.pauseAt(time);
}

const notificationProbe = (page: Page) => page.evaluate(() => window.notificationProbe);
const reminderStatus = (page: Page) => page.getByRole("status").filter({ hasText: "Permission:" });
const nextReminder = (page: Page) => page.getByText(/^Next reminder:/);
const diaryReminder = {
  title: "Reminder: Diary",
  body: "Scheduled for 2026-06-15 20:00 (UTC).",
};

async function saveSchedule(page: Page, time: string) {
  await page.getByLabel("Reminder time 1", { exact: true }).fill(time);
  await page.getByRole("button", { name: "Save Schedule" }).click();
  await expect(page.getByText("Schedule saved.", { exact: true })).toBeVisible();
  await page.goto(page.url().replace(/\/settings$/, ""));
}

async function createDiary(page: Page) {
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await page.goto("/");
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /^Diary/ }).click();
  await expect(page.getByRole("heading", { name: "Diary", exact: true })).toBeVisible();
  await page.goto(`${page.url()}/settings`);
  await page.getByRole("checkbox", { name: "Reminder schedule enabled" }).click();
  await saveSchedule(page, "20:00");
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 8:00 PM");
}

test("focus after a late timer delivers the running occurrence once, even across reload", async ({
  page,
  context,
}) => {
  await installNotifications(context, "granted");
  await pauseClock(page);
  await page.goto("/settings");
  await expect(reminderStatus(page)).toHaveText("Permission: granted · Reminders: off");
  expect((await notificationProbe(page)).requests).toBe(0);
  await page.getByRole("button", { name: "Enable Notifications" }).click();
  await expect(page.getByRole("button", { name: "Disable Notifications" })).toBeVisible();
  expect((await notificationProbe(page)).requests).toBe(1);
  await createDiary(page);

  // Move wall time past the occurrence without running the pending timer.
  await page.clock.setSystemTime(afterReminder);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 16, 2026, 8:00 PM");
  expect((await notificationProbe(page)).delivered).toEqual([diaryReminder]);
  await page.clock.runFor(60_000);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  expect((await notificationProbe(page)).delivered).toEqual([diaryReminder]);

  // A clock correction makes the same occurrence future again before reload.
  await page.clock.setSystemTime(beforeReminder);
  await page.reload();
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 8:00 PM");
  await page.clock.fastForward(90_000);
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 16, 2026, 8:00 PM");
  expect(await notificationProbe(page)).toEqual({ requests: 0, delivered: [] });
});

test("a granted request delivers at the edited schedule time in the Log time zone", async ({
  page,
  context,
}) => {
  await installNotifications(context, "default");
  await pauseClock(page);
  await page.goto("/settings");
  await expect(reminderStatus(page)).toHaveText("Permission: default · Reminders: off");
  expect((await notificationProbe(page)).requests).toBe(0);
  await page.getByRole("button", { name: "Enable Notifications" }).click();
  await expect(reminderStatus(page)).toHaveText("Permission: granted · Reminders: on");
  expect((await notificationProbe(page)).requests).toBe(1);
  await createDiary(page);

  await page.goto(`${page.url()}/settings`);
  await saveSchedule(page, "20:02");
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 8:02 PM");

  await page.goto(`${page.url()}/settings`);
  await page.getByLabel("Time Zone").fill("America/New_York");
  await page.getByRole("button", { name: "Save Settings" }).click();
  await expect(page.getByText("Settings saved.", { exact: true })).toBeVisible();
  await page.goto(page.url().replace(/\/settings$/, ""));
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 8:02 PM");

  // Both old UTC times pass before 20:02 New York time (00:02 UTC).
  await page.clock.fastForward("04:02:59");
  expect(await notificationProbe(page)).toEqual({ requests: 0, delivered: [] });
  await page.clock.runFor(1_000);
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 16, 2026, 8:02 PM");
  expect((await notificationProbe(page)).delivered).toEqual([
    { title: "Reminder: Diary", body: "Scheduled for 2026-06-15 20:02 (America/New_York)." },
  ]);
});

for (const permission of ["denied", "unsupported"] as const) {
  test(`${permission} notifications leave Entry creation and the next reminder intact`, async ({
    page,
    context,
  }) => {
    await installNotifications(context, permission === "denied" ? "default" : permission, "denied");
    await pauseClock(page);
    await page.goto("/settings");
    await expect(reminderStatus(page)).toHaveText(
      `Permission: ${permission === "denied" ? "default" : permission} · Reminders: off`
    );
    await page.getByRole("button", { name: "Enable Notifications" }).click();
    await expect(reminderStatus(page)).toHaveText(`Permission: ${permission} · Reminders: off`);
    expect((await notificationProbe(page)).requests).toBe(permission === "denied" ? 1 : 0);
    await createDiary(page);

    await page.getByRole("button", { name: "Add Entry" }).click();
    await expect(page.getByRole("heading", { name: "New Entry" })).toBeVisible();
    await page.getByLabel("Date & Time").fill("2026-06-15T18:00");
    await page.getByLabel("Entry", { exact: true }).fill("Written without notifications");
    await page.getByRole("button", { name: "Save Entry" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByText("Written without notifications", { exact: true })).toBeVisible();
    await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 8:00 PM");

    await page.clock.setSystemTime(afterReminder);
    await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
    await expect(nextReminder(page)).toHaveText("Next reminder: Jun 16, 2026, 8:00 PM");
    expect(await notificationProbe(page)).toEqual({
      requests: 0,
      delivered: [],
    });
  });
}

test("reopening Logger skips closed periods and still delivers the next running occurrence", async ({
  page,
  context,
}) => {
  await installNotifications(context, "granted");
  await pauseClock(page);
  await page.goto("/settings");
  await page.getByRole("button", { name: "Enable Notifications" }).click();
  await expect(reminderStatus(page)).toHaveText("Permission: granted · Reminders: on");
  await createDiary(page);
  const logUrl = page.url();
  await page.close();

  const reopened = await context.newPage();
  await reopened.clock.setSystemTime("2026-06-17T19:59:00Z");
  await reopened.goto(logUrl);
  await expect(nextReminder(reopened)).toHaveText("Next reminder: Jun 17, 2026, 8:00 PM");
  expect(await notificationProbe(reopened)).toEqual({ requests: 0, delivered: [] });
  await reopened.clock.runFor(60_000);
  await expect(nextReminder(reopened)).toHaveText("Next reminder: Jun 18, 2026, 8:00 PM");
  expect((await notificationProbe(reopened)).delivered).toEqual([
    { title: "Reminder: Diary", body: "Scheduled for 2026-06-17 20:00 (UTC)." },
  ]);
});

test("a second browser profile with granted permission still requires explicit enablement", async ({
  page,
  context,
  browser,
  baseURL,
}) => {
  await installNotifications(context, "granted");
  await pauseClock(page);
  await page.goto("/settings");
  await page.getByRole("button", { name: "Enable Notifications" }).click();
  await expect(reminderStatus(page)).toHaveText("Permission: granted · Reminders: on");
  await createDiary(page);
  await page.close();

  const otherContext = await browser.newContext({ baseURL, locale: "en-US", timezoneId: "UTC" });
  try {
    await installNotifications(otherContext, "granted");
    const otherPage = await otherContext.newPage();
    await pauseClock(otherPage);
    await otherPage.goto("/settings");
    await expect(reminderStatus(otherPage)).toHaveText("Permission: granted · Reminders: off");
    await createDiary(otherPage);
    await otherPage.clock.runFor(60_000);
    expect(await notificationProbe(otherPage)).toEqual({ requests: 0, delivered: [] });
  } finally {
    await otherContext.close();
  }
});

const weekdayNames = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/** Create a Log from the Diary template and land on its history page. */
async function openDiary(page: Page) {
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await page.goto("/");
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /^Diary/ }).click();
  await expect(page.getByRole("heading", { name: "Diary", exact: true })).toBeVisible();
}

interface ScheduleDraft {
  enabled?: boolean;
  times?: string[];
  kind?: "everyNDays" | "everyNWeeks" | "everyNMonths";
  n?: number;
  weekdays?: number[];
  monthDays?: string;
  startDate?: string;
  endDate?: string;
  offsetMinutes?: number;
}

/**
 * Configure the Log's Reminder Schedule through the public UI and return to
 * history. The editor opens from the saved schedule, so only listed fields
 * change; weekday checkboxes are forced to the exact requested set because the
 * weekly editor preselects Monday.
 */
async function configureSchedule(page: Page, draft: ScheduleDraft) {
  await page.goto(`${page.url()}/settings`);
  const enabledBox = page.getByRole("checkbox", { name: "Reminder schedule enabled" });
  if (draft.enabled ?? true) {
    if (!(await enabledBox.isChecked())) await enabledBox.click();
  } else if (await enabledBox.isChecked()) {
    await enabledBox.click();
  }
  if (draft.enabled ?? true) {
    if (draft.kind) await page.getByLabel("Recurrence kind").selectOption(draft.kind);
    if (draft.n !== undefined) await page.getByLabel("Interval N").fill(String(draft.n));
    if (draft.times) {
      // The editor opens with the saved schedule's times (one input for a fresh Diary).
      for (let index = 1; index < draft.times.length; index++) {
        await page.getByRole("button", { name: "Add Time" }).click();
      }
      for (let index = 0; index < draft.times.length; index++) {
        const time = draft.times[index] ?? "";
        await page.getByLabel(`Reminder time ${index + 1}`, { exact: true }).fill(time);
      }
    }
    if (draft.kind === "everyNWeeks") {
      const desired = draft.weekdays ?? [];
      for (let weekday = 0; weekday < weekdayNames.length; weekday++) {
        const name = weekdayNames[weekday];
        if (!name) continue;
        const box = page.getByRole("checkbox", { name, exact: true });
        if ((await box.isChecked()) !== desired.includes(weekday)) await box.click();
      }
    }
    if (draft.kind === "everyNMonths" && draft.monthDays !== undefined) {
      await page.getByLabel("Month days").fill(draft.monthDays);
    }
    if (draft.startDate !== undefined) {
      await page.getByLabel("Start date (optional)").fill(draft.startDate);
    }
    if (draft.endDate !== undefined) {
      await page.getByLabel("End date (optional)").fill(draft.endDate);
    }
    if (draft.offsetMinutes !== undefined) {
      await page.getByLabel("Remind minutes before").fill(String(draft.offsetMinutes));
    }
  }
  await page.getByRole("button", { name: "Save Schedule" }).click();
  await expect(page.getByText("Schedule saved.", { exact: true })).toBeVisible();
  await page.goto(page.url().replace(/\/settings$/, ""));
}

test("a disabled default reminder shows no next reminder until it is enabled and stays hidden after disabling", async ({
  page,
}) => {
  await pauseClock(page);
  await page.goto("/settings");
  await openDiary(page);
  await expect(
    page.getByText("Your entries and summaries, newest first.", { exact: true })
  ).toBeVisible();
  await expect(nextReminder(page)).toHaveCount(0);

  await configureSchedule(page, { enabled: true, times: ["20:00"] });
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 8:00 PM");

  await configureSchedule(page, { enabled: false });
  await expect(
    page.getByText("Your entries and summaries, newest first.", { exact: true })
  ).toBeVisible();
  await expect(nextReminder(page)).toHaveCount(0);
});

test("a user can configure daily times and see the earliest next reminder", async ({ page }) => {
  await pauseClock(page, "2026-06-15T08:00:00Z");
  await page.goto("/settings");
  await openDiary(page);
  await configureSchedule(page, { enabled: true, times: ["09:00", "20:00"] });
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 9:00 AM");
});

test("a user can configure weekly weekdays and the next reminder survives a reload", async ({
  page,
}) => {
  await pauseClock(page, "2026-06-15T12:00:00Z");
  await page.goto("/settings");
  await openDiary(page);
  await configureSchedule(page, {
    enabled: true,
    kind: "everyNWeeks",
    n: 1,
    weekdays: [3],
    times: ["09:00"],
  });
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 17, 2026, 9:00 AM");
  await page.reload();
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 17, 2026, 9:00 AM");
});

test("a user can configure monthly month days and see the next existing day", async ({ page }) => {
  await pauseClock(page, "2026-02-01T00:00:00Z");
  await page.goto("/settings");
  await openDiary(page);
  await configureSchedule(page, {
    enabled: true,
    kind: "everyNMonths",
    n: 1,
    monthDays: "31",
    times: ["09:00"],
  });
  await expect(nextReminder(page)).toHaveText("Next reminder: Mar 31, 2026, 9:00 AM");
});

test("a user can configure a custom interval that skips days", async ({ page }) => {
  await pauseClock(page, "2026-06-15T10:00:00Z");
  await page.goto("/settings");
  await openDiary(page);
  await configureSchedule(page, { enabled: true, kind: "everyNDays", n: 3, times: ["09:00"] });
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 18, 2026, 9:00 AM");
});

test("a start date delays the next reminder until the schedule begins", async ({ page }) => {
  await pauseClock(page, "2026-06-15T12:00:00Z");
  await page.goto("/settings");
  await openDiary(page);
  await configureSchedule(page, { enabled: true, times: ["09:00"], startDate: "2026-06-20" });
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 20, 2026, 9:00 AM");
});

test("an end date in the past leaves no future reminder", async ({ page }) => {
  await pauseClock(page, "2026-06-15T12:00:00Z");
  await page.goto("/settings");
  await openDiary(page);
  await configureSchedule(page, { enabled: true, times: ["09:00"], endDate: "2026-06-14" });
  await expect(
    page.getByText("Reminders are on. No future occurrence is scheduled.")
  ).toBeVisible();
  await expect(nextReminder(page)).toHaveCount(0);
});

test("a reminder offset shows the earlier reminder time", async ({ page }) => {
  await pauseClock(page, "2026-06-15T18:50:00Z");
  await page.goto("/settings");
  await openDiary(page);
  await configureSchedule(page, { enabled: true, times: ["20:00"], offsetMinutes: 15 });
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 7:45 PM");
});
