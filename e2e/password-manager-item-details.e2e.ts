import { expect, test } from "@playwright/test";
import { passwordManagerURL } from "./backend.mjs";

test.beforeEach(async ({ page }) => {
  await page.goto(passwordManagerURL);
  await page.getByRole("button", { name: "Create new vault", exact: true }).click();
  await page.getByLabel(/^Vault name/).fill("Item details vault");
  await page.getByLabel(/^Master password/).fill("synthetic-details-password");
  await page.getByLabel(/^Confirm password/).fill("synthetic-details-password");
  await page.getByRole("button", { name: "Create vault", exact: true }).click();
  await expect(page).toHaveURL(`${passwordManagerURL}/vault`);
  await page.getByRole("button", { name: "New item", exact: true }).click();
  await page.getByRole("menuitem", { name: "New login", exact: true }).click();
  await page.getByRole("textbox", { name: "Name", exact: true }).fill(loginName);
  await page.getByLabel("Username", { exact: true }).fill("synthetic@example.invalid");
  await page.getByLabel("Password", { exact: true }).fill("SYNTHETIC-NOT-A-CREDENTIAL");
  await page.getByLabel("Confirm password", { exact: true }).fill("SYNTHETIC-NOT-A-CREDENTIAL");

  const websites = [
    "https://default.example.invalid/",
    "https://domain.example.invalid/",
    "https://host.example.invalid:8443/",
    "https://prefix.example.invalid/path/",
    "https://exact.example.invalid/path?q=1",
    "^https://[a-z]+\\.example\\.invalid/",
    "androidapp://invalid.example.synthetic",
  ];
  for (const [index, website] of websites.entries()) {
    await page.getByRole("button", { name: "Add website" }).click();
    await page.getByRole("textbox", { name: `Website ${index + 1}`, exact: true }).fill(website);
  }
  for (const [index, match] of [
    null,
    "domain",
    "host",
    "startsWith",
    "exact",
    "regex",
    "never",
  ].entries()) {
    if (match) {
      await page
        .getByRole("combobox", { name: `Match rule ${index + 1}`, exact: true })
        .selectOption(match);
    }
  }

  await page.getByRole("button", { name: "Add custom field" }).click();
  await page.getByLabel("Field name 1", { exact: true }).fill("label");
  await page.getByLabel("Field value 1", { exact: true }).fill("synthetic text");
  await page.getByRole("button", { name: "Add custom field" }).click();
  await page.getByLabel("Field name 2", { exact: true }).fill("hidden");
  await page.getByLabel("Field type 2", { exact: true }).selectOption({ label: "Hidden" });
  await page.getByLabel("Field value 2", { exact: true }).fill("NOT-A-REAL-SECRET");
  await page.getByRole("button", { name: "Create item", exact: true }).click();
  await expect(page).toHaveURL(`${passwordManagerURL}/vault`);

  await page.getByRole("button", { name: "New folder", exact: true }).click();
  await page.getByRole("textbox", { name: "Folder name", exact: true }).fill("Details folder");
  await page.getByRole("button", { name: "Save folder", exact: true }).click();
  await expect(page.getByText("Folder created.", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: loginName, exact: true }).click();
  const initialDetails = page.getByRole("region", { name: "Item details" });
  await initialDetails
    .getByRole("combobox", { name: "Move to folder" })
    .selectOption({ label: "Details folder" });
  await initialDetails.getByRole("button", { name: "Move item", exact: true }).click();
  await expect(page.getByText("Item moved.", { exact: true })).toBeVisible();
  await initialDetails.getByRole("button", { name: "Close details", exact: true }).click();

  for (const password of ["SYNTHETIC-PRIOR-ONE", "SYNTHETIC-CURRENT"]) {
    await page.getByRole("button", { name: loginName, exact: true }).click();
    await page
      .getByRole("region", { name: "Item details" })
      .getByRole("button", { name: "Edit", exact: true })
      .click();
    await page.getByLabel("Password", { exact: true }).fill(password);
    await page.getByLabel("Confirm password", { exact: true }).fill(password);
    await page.getByRole("button", { name: "Save changes", exact: true }).click();
    await expect(page).toHaveURL(`${passwordManagerURL}/vault`);
  }
});

test.afterEach(async ({ page }) => {
  expect(await page.pageErrors()).toEqual([]);
  const messages = await page.consoleMessages();
  expect(
    messages.filter((message) => message.type() === "error").map((message) => message.text())
  ).toEqual([]);
});

const loginName = "SYNTHETIC Login café 日本語 🔐";

test("item details sit beside the list on desktop and stack at narrow widths", async ({ page }) => {
  const list = page.getByRole("region", { name: "Items", exact: true });
  const item = list.getByRole("button", { name: loginName, exact: true });
  const details = page.getByRole("region", { name: "Item details" });
  const close = details.getByRole("button", { name: "Close details" });
  const move = details.getByRole("button", { name: "Move item" });
  const edit = details.getByRole("button", { name: "Edit", exact: true });

  const checkLayout = async (split: boolean) => {
    await item.press("Enter");
    await expect(details.getByRole("heading", { name: loginName })).toBeFocused();
    const listBox = await list.boundingBox();
    const detailsBox = await details.boundingBox();
    if (!listBox || !detailsBox) throw new Error("Items or details missing");
    if (split) {
      expect(detailsBox.x).toBeGreaterThanOrEqual(listBox.x + listBox.width);
      expect(detailsBox.y).toBe(listBox.y);
      expect((await item.boundingBox())?.width).toBeGreaterThanOrEqual(120);
    } else {
      expect(detailsBox.x).toBe(listBox.x);
      expect(detailsBox.y).toBeGreaterThanOrEqual(listBox.y + listBox.height);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(
      await page.evaluate(() => innerWidth)
    );
    for (const action of [close, move, edit]) {
      await action.scrollIntoViewIfNeeded();
      await expect(action).toBeInViewport({ ratio: 1 });
    }
    await close.click();
    await expect(item).toBeFocused();
  };

  for (const width of [1024, 1440, 390, 320]) {
    await page.setViewportSize({ width, height: 800 });
    await checkLayout(width >= 1024);
  }

  // Match the browsing suite's 200% layout viewport, not native browser zoom.
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 640,
    height: 400,
    deviceScaleFactor: 2,
    mobile: false,
  });
  await expect.poll(() => page.evaluate(() => [innerWidth, devicePixelRatio])).toEqual([640, 2]);
  await checkLayout(false);
  await cdp.detach();

  await item.click();
  const destination = details.getByRole("combobox", { name: "Move to folder" });
  await destination.selectOption({ label: "Unfiled" });
  await move.click();
  await expect(page.getByText("Item moved.")).toBeVisible();
  await expect(destination).toHaveValue("");
  await edit.click();
  await expect(page.getByRole("textbox", { name: "Name", exact: true })).toHaveValue(loginName);
});

test.describe("localized details", () => {
  test.use({ locale: "en-GB", timezoneId: "America/New_York" });

  test("displays local dates but preserves the exact timestamps", async ({ page }) => {
    await page.getByRole("button", { name: loginName, exact: true }).click();
    const details = page.getByRole("region", { name: "Item details" });
    const times = details.locator("time");
    await expect(times).toHaveCount(4);
    const format = new Intl.DateTimeFormat("en-GB", {
      dateStyle: "medium",
      timeStyle: "short",
      timeZone: "America/New_York",
    });
    for (const time of await times.all()) {
      const instant = await time.getAttribute("datetime");
      expect(instant).not.toBeNull();
      await expect(time).toHaveText(format.format(new Date(instant as string)));
    }
  });
});

test("Launch opens only valid websites in an isolated new tab", async ({ page, context }) => {
  const item = page.getByRole("button", { name: loginName, exact: true });
  const details = page.getByRole("region", { name: "Item details" });
  const https = "https://default.example.invalid/";
  const http = "http://launch.example.invalid/sign-in";
  const malformed = "https:///missing-authority.example.invalid";
  const unsafe = "javascript:void(0)";
  const control = "https://control.example.invalid/\u0000";

  await item.click();
  await details.getByRole("button", { name: "Edit", exact: true }).click();
  for (const [index, value] of [http, malformed, unsafe, control].entries()) {
    await page.getByRole("button", { name: "Add website" }).click();
    await page.getByRole("textbox", { name: `Website ${index + 8}`, exact: true }).fill(value);
  }
  await page.getByRole("combobox", { name: "Match rule 9", exact: true }).selectOption("exact");
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(page).toHaveURL(`${passwordManagerURL}/vault`);
  await item.click();

  const launches = details.getByRole("link", { name: /^Launch / });
  const controlWebsite = details.getByRole("group", {
    name: "Website 11",
    exact: true,
  });
  await expect(controlWebsite.getByRole("button", { name: "Copy Website 11" })).toBeEnabled();
  await expect(controlWebsite.getByRole("link")).toHaveCount(0, {
    timeout: 4000,
  });
  await expect(launches).toHaveCount(6, { timeout: 4000 });
  for (const address of [https, http]) {
    await context.route(address, (route) => route.fulfill({ body: "Synthetic sign-in page" }));
    const launch = details.getByRole("link", {
      name: `Launch ${address}`,
      exact: true,
    });
    await expect(launch).toHaveAttribute("href", address);
    const [tab] = await Promise.all([context.waitForEvent("page"), launch.click()]);
    await expect(tab).toHaveURL(address);
    expect(await tab.evaluate(() => window.opener)).toBeNull();
    await tab.close();
  }

  for (const [number, value] of [
    [6, "^https://[a-z]+\\.example\\.invalid/"],
    [7, "androidapp://invalid.example.synthetic"],
    [9, malformed],
    [10, unsafe],
  ] as const) {
    const website = details.getByRole("group", {
      name: `Website ${number}`,
      exact: true,
    });
    await expect(website.getByText(value, { exact: true })).toBeVisible();
    await expect(website.getByRole("link")).toHaveCount(0);
    await expect(website.getByRole("button", { name: `Copy Website ${number}` })).toBeEnabled();
  }
  // Both of the explicitly Exact websites still use their saved match rule.
  await expect(details.getByText("Match rule: exact", { exact: true })).toHaveCount(2);
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await details.getByRole("button", { name: "Copy Website 9", exact: true }).click();
  await expect(details.getByRole("status")).toContainText("Copied.");
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(malformed);
});
