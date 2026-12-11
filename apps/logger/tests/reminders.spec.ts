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
                static permission = initial;

                static async requestPermission() {
                  probe.requests++;
                  TestNotification.permission = response;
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
  await page.getByRole("button", { name: "Save schedule" }).click();
  await expect(page.getByText("Schedule saved.", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Back to history" }).click();
}

async function createDiary(page: Page) {
  await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: /^Diary/ }).click();
  await page.getByRole("button", { name: "Settings" }).click();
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
  await page.goto("/");
  await expect(reminderStatus(page)).toHaveText("Permission: granted · Reminders: off");
  expect((await notificationProbe(page)).requests).toBe(0);
  await page.getByRole("button", { name: "Enable notifications" }).click();
  await expect(page.getByRole("button", { name: "Disable notifications" })).toBeVisible();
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
  await page.goto("/");
  await expect(reminderStatus(page)).toHaveText("Permission: default · Reminders: off");
  expect((await notificationProbe(page)).requests).toBe(0);
  await page.getByRole("button", { name: "Enable notifications" }).click();
  await expect(reminderStatus(page)).toHaveText("Permission: granted · Reminders: on");
  await createDiary(page);

  await page.getByRole("button", { name: "Settings" }).click();
  await saveSchedule(page, "20:02");
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 8:02 PM");

  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByLabel("Time zone").fill("America/New_York");
  await page.getByRole("button", { name: "Save settings" }).click();
  await expect(page.getByText("Settings saved.", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Back to history" }).click();
  await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 8:02 PM");

  // Both old UTC times pass before 20:02 New York time (00:02 UTC).
  await page.clock.fastForward("04:02:59");
  expect(await notificationProbe(page)).toEqual({ requests: 1, delivered: [] });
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
    await page.goto("/");
    await expect(reminderStatus(page)).toHaveText(
      `Permission: ${permission === "denied" ? "default" : permission} · Reminders: off`
    );
    await page.getByRole("button", { name: "Enable notifications" }).click();
    await expect(reminderStatus(page)).toHaveText(`Permission: ${permission} · Reminders: off`);
    await createDiary(page);

    await page.getByRole("button", { name: "Add entry" }).click();
    await page.getByLabel("Occurred at").fill("2026-06-15T18:00");
    await page.getByLabel("Entry", { exact: true }).fill("Written without notifications");
    await page.getByRole("button", { name: "Save entry" }).click();
    await expect(page.getByText("Written without notifications", { exact: true })).toBeVisible();
    await expect(nextReminder(page)).toHaveText("Next reminder: Jun 15, 2026, 8:00 PM");

    await page.clock.setSystemTime(afterReminder);
    await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
    await expect(nextReminder(page)).toHaveText("Next reminder: Jun 16, 2026, 8:00 PM");
    expect(await notificationProbe(page)).toEqual({
      requests: permission === "denied" ? 1 : 0,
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
  await page.goto("/");
  await page.getByRole("button", { name: "Enable notifications" }).click();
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
  await page.goto("/");
  await page.getByRole("button", { name: "Enable notifications" }).click();
  await expect(reminderStatus(page)).toHaveText("Permission: granted · Reminders: on");
  await createDiary(page);
  await page.close();

  const otherContext = await browser.newContext({ baseURL, locale: "en-US", timezoneId: "UTC" });
  try {
    await installNotifications(otherContext, "granted");
    const otherPage = await otherContext.newPage();
    await pauseClock(otherPage);
    await otherPage.goto("/");
    await expect(reminderStatus(otherPage)).toHaveText("Permission: granted · Reminders: off");
    await createDiary(otherPage);
    await otherPage.clock.runFor(60_000);
    expect(await notificationProbe(otherPage)).toEqual({ requests: 0, delivered: [] });
  } finally {
    await otherContext.close();
  }
});
