import { expect, type Locator, type Page, test } from "@playwright/test";
import { createNamedVault, setUpMasterPassword } from "./vault-flow.js";

test("creates, edits, reveals and filters typed vault items", async ({ page }) => {
  await page.goto("/");
  await setUpMasterPassword(page, "synthetic-master-password");
  await createNamedVault(page, "Typed items vault");

  const cases = [
    { kind: "card", label: "Card", name: "Test card", field: "Card number", value: "00001234" },
    {
      kind: "identity",
      label: "Identity",
      name: "Test identity",
      field: "Passport number",
      value: "synthetic-passport",
    },
    {
      kind: "sshKey",
      label: "SSH key",
      name: "Test SSH",
      field: "Private key",
      value: "synthetic key\nsecond line",
    },
  ];
  const list = page.getByRole("list", { name: "Items" });
  for (const { label, name, field, value } of cases) {
    const menuLabel = label === "SSH key" ? label : label.toLowerCase();
    await page.getByRole("button", { name: "New item", exact: true }).click();
    await page.getByRole("menuitem", { name: `New ${menuLabel}`, exact: true }).click();
    await page.getByLabel("Name", { exact: true }).fill(name);
    const input = page.getByLabel(field, { exact: true });
    if (label === "SSH key") {
      await page.getByRole("button", { name: "Create item" }).click();
      await expect(page.getByText("Enter an SSH private key.")).toBeVisible();
      await expect(input).toHaveCount(0);
      await page.getByRole("button", { name: `Show ${field}`, exact: true }).click();
    } else {
      await expect(input).toHaveAttribute("type", "password");
    }
    await input.fill(value);
    await page.getByRole("button", { name: "Create item" }).click();

    const item = list.getByRole("button", { name, exact: true });
    const row = list.getByRole("listitem").filter({
      has: page.getByRole("button", { name, exact: true }),
    });
    await expect(row).toContainText(label);
    expect(await row.textContent()).not.toContain(value);
    await item.click();
    const detail = page.getByRole("group", { name: field, exact: true });
    await expect(detail).toContainText("••••••••");
    expect(await detail.textContent()).not.toContain(value);
    await detail.getByRole("button", { name: `Show ${field}`, exact: true }).click();
    await expect(detail).toContainText(value);
    await page.getByRole("button", { name: "Edit", exact: true }).click();
    if (label === "SSH key") {
      await expect(input).toHaveCount(0);
      await page.getByRole("button", { name: `Show ${field}`, exact: true }).click();
    } else {
      await expect(input).toHaveAttribute("type", "password");
    }
    await expect(input).toHaveValue(value);
    await input.fill(`${value} updated`);
    await page.getByRole("button", { name: "Save changes" }).click();
    await item.click();
    await expect(detail).toContainText("••••••••");
    await detail.getByRole("button", { name: `Show ${field}`, exact: true }).click();
    await expect(detail).toContainText(`${value} updated`);
    await page.getByRole("button", { name: "Close details" }).click();
  }

  await expect(list.getByRole("listitem")).toHaveCount(3);
  for (const { kind, name } of cases) {
    await page.locator(`input[name="item-type"][value="${kind}"]`).check();
    await expect(list.getByRole("listitem")).toHaveCount(1);
    await expect(list.getByRole("listitem")).toContainText(name);
  }

  await expect(page.getByRole("heading", { level: 1 })).toHaveCount(1);
  await page.setViewportSize({ width: 390, height: 844 });
  const filters = page.getByRole("button", { name: "Filters and sort" });
  for (const { kind, name } of cases) {
    await filters.click();
    await page.locator(`input[name="item-type"][value="${kind}"]`).check();
    await filters.click();
    await expect(filters).toHaveAccessibleName("Filters and sort (1 active)");
    await expect(filters).toHaveText("Filters and sort (1 active)");
    await expect(list.getByRole("listitem")).toHaveCount(1);
    await expect(list.getByRole("listitem")).toContainText(name);
  }
  await filters.click();
  await page.getByLabel("Favorites only").check();
  await expect(filters).toHaveAccessibleName("Filters and sort (2 active)");
  await page.getByRole("button", { name: "Clear filters" }).first().click();
  await expect(filters).toHaveAccessibleName("Filters and sort");
});

test("shows login fields first and copies them in place", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.goto("/");
  await setUpMasterPassword(page, "synthetic-master-password");
  await createNamedVault(page, "Login details vault");
  await page.getByRole("button", { name: "New item", exact: true }).click();
  await page.getByRole("menuitem", { name: "New login", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Test login");
  await page.getByLabel("Username", { exact: true }).fill("synthetic-user");
  await page.getByLabel("Password", { exact: true }).fill("synthetic-secret");
  await page.getByRole("button", { name: "Add website" }).click();
  await page.getByLabel("Website 1", { exact: true }).fill("example.test/login");
  await page.getByRole("button", { name: "Add website" }).click();
  await page.getByLabel("Website 2", { exact: true }).fill("https://exact.example.test/");
  await page.getByLabel("Match rule 2", { exact: true }).selectOption("exact");
  await page.getByRole("button", { name: "Create item" }).click();
  await page.getByRole("button", { name: "Test login", exact: true }).click();

  await expect(page.getByRole("heading", { level: 1 })).toHaveCount(1);
  const details = page.getByRole("region", { name: "Test login", exact: true });
  const field = (name: string) => details.getByRole("group", { name, exact: true });
  const fields = ["Username", "Password", "Website 1", "Website 2"].map(field);
  const top = async (locator: Locator) => {
    const box = await locator.boundingBox();
    if (!box) throw new Error("Expected a visible field");
    return box.y;
  };

  for (const text of ["Notes", "Custom fields", "Password history", "Not a favorite", "Not set"]) {
    await expect(details.getByText(text)).toHaveCount(0);
  }
  await expect(details.getByText("Match rule")).toHaveText(["Match rule: Exact"]);
  await expect(details.getByRole("link", { name: "Launch example.test/login" })).toHaveAttribute(
    "href",
    "https://example.test/login"
  );

  for (const width of [1280, 1024, 390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    const positions = await Promise.all(
      [...fields, details.getByLabel("Move to folder"), details.getByText("Created:")].map(top)
    );
    expect(positions).toEqual(positions.toSorted((a, b) => a - b));

    for (const [name, value] of [
      ["Username", "synthetic-user"],
      ["Password", "synthetic-secret"],
      ["Website 2", "https://exact.example.test/"],
    ] as const) {
      const copy = field(name).getByRole("button", { name: `Copy ${name}`, exact: true });
      const target = await copy.boundingBox();
      expect(target?.width).toBeGreaterThanOrEqual(44);
      expect(target?.height).toBeGreaterThanOrEqual(44);
      await copy.focus();
      const before = await Promise.all(fields.map((item) => item.boundingBox()));
      await page.keyboard.press("Enter");
      const message = field(name).getByText(/^Copied\./);
      await expect(message).toBeInViewport({ ratio: 1 });
      const [inner, outer] = await Promise.all([message.boundingBox(), field(name).boundingBox()]);
      if (!inner || !outer) throw new Error("Expected a visible message");
      expect(inner.y).toBeGreaterThanOrEqual(outer.y);
      expect(inner.y + inner.height).toBeLessThanOrEqual(outer.y + outer.height);
      expect(await Promise.all(fields.map((item) => item.boundingBox()))).toEqual(before);
      expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(value);
      await expect(copy).toBeFocused();
    }
  }
  await expect(details.getByText(/^Copied\./)).toHaveCount(0, { timeout: 10_000 });

  const reveal = field("Password").getByRole("button", { name: "Show Password", exact: true });
  await expect(field("Password")).not.toContainText("synthetic-secret");
  await reveal.press("Enter");
  await expect(field("Password")).toContainText("synthetic-secret");
  await expect(field("Password").getByRole("button", { name: "Hide Password" })).toBeFocused();
});

async function openLoginDetails(page: Page) {
  await page.clock.install();
  await page.goto("/");
  await setUpMasterPassword(page, "synthetic-master-password");
  await createNamedVault(page, "Clipboard vault");
  await page.getByRole("button", { name: "New item", exact: true }).click();
  await page.getByRole("menuitem", { name: "New login", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Test login");
  await page.getByLabel("Username", { exact: true }).fill("synthetic-user");
  await page.getByLabel("Password", { exact: true }).fill("synthetic-secret");
  await page.getByRole("button", { name: "Create item" }).click();
  await page.getByRole("button", { name: "Test login", exact: true }).click();
  const details = page.getByRole("region", { name: "Test login", exact: true });
  return async (name: string, message: string) => {
    const field = details.getByRole("group", { name, exact: true });
    await field.getByRole("button", { name: `Copy ${name}`, exact: true }).click();
    await expect(field.getByText(message, { exact: true })).toBeVisible();
  };
}

const cleared = "Copied. Clears in 60 s if page is in focus.";
const kept = "Copied. Not cleared automatically.";

test("clears only its own copied password after 60 seconds or on lock", async ({
  page,
  context,
}) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const copy = await openLoginDetails(page);
  const clipboard = () => page.evaluate(() => navigator.clipboard.readText());

  await copy("Password", cleared);
  await page.clock.fastForward(50_000);
  expect(await clipboard()).toBe("synthetic-secret");
  await page.clock.fastForward(10_000);
  await expect.poll(clipboard).toBe("");

  await copy("Password", cleared);
  await copy("Username", kept);
  await page.clock.fastForward(61_000);
  expect(await clipboard()).toBe("synthetic-user");

  await copy("Password", cleared);
  await page.evaluate(() => navigator.clipboard.writeText("text from another app"));
  await page.clock.fastForward(61_000);
  expect(await clipboard()).toBe("text from another app");

  await copy("Password", cleared);
  await page.getByRole("button", { name: "Lock vault", exact: true }).first().click();
  await expect(page.getByRole("button", { name: "Unlock", exact: true })).toBeVisible();
  await expect.poll(clipboard).toBe("");
});

test("leaves the clipboard unchanged when a check needs permission", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-write"]);
  await page.addInitScript(() => {
    navigator.clipboard.readText = () => {
      document.documentElement.dataset["clipboardRead"] = "true";
      return Promise.reject(new Error("Unexpected clipboard read"));
    };
  });
  const copy = await openLoginDetails(page);
  await copy("Password", kept);
  await page.clock.fastForward(61_000);
  await page.getByRole("button", { name: "Lock vault", exact: true }).first().click();
  await expect(page.getByRole("button", { name: "Unlock", exact: true })).toBeVisible();
  await expect(page.locator("html")).not.toHaveAttribute("data-clipboard-read");

  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const reader = await context.newPage();
  await reader.goto("/");
  await reader.getByRole("button", { name: "Unlock", exact: true }).waitFor();
  expect(await reader.evaluate(() => navigator.clipboard.readText())).toBe("synthetic-secret");
});

test("enters an item password once and keeps the old one in the history", async ({ page }) => {
  await page.goto("/");
  await setUpMasterPassword(page, "synthetic-master-password");
  await createNamedVault(page, "Single password vault");
  await page.getByRole("button", { name: "New item", exact: true }).click();
  await page.getByRole("menuitem", { name: "New login", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Test login");
  const password = page.getByLabel("Password", { exact: true });
  await password.fill("first-secret");
  await expect(page.getByLabel(/confirm/i)).toHaveCount(0);
  await expect(password).toHaveAttribute("type", "password");
  await page.getByRole("button", { name: "Show Password", exact: true }).press("Enter");
  await expect(password).toHaveAttribute("type", "text");
  await expect(password).toHaveValue("first-secret");
  await page.getByRole("button", { name: "Create item" }).click();

  const item = page.getByRole("button", { name: "Test login", exact: true });
  await item.click();
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await expect(password).toHaveValue("first-secret");
  await expect(password).toHaveAttribute("type", "password");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "Generate Password", exact: true }).press("Enter");
  await expect(password).toHaveAttribute("type", "text");
  await expect(password).not.toHaveValue("first-secret");
  await expect(password).not.toHaveValue("");
  await expect(page.getByLabel(/confirm/i)).toHaveCount(0);
  const generated = await password.inputValue();
  await page.getByRole("button", { name: "Save changes" }).click();

  const details = page.getByRole("region", { name: "Test login", exact: true });
  await details.getByRole("button", { name: "Show Password", exact: true }).click();
  await expect(details.getByText(generated, { exact: true })).toBeVisible();
  await expect(details.getByRole("heading", { name: "Password history (1)" })).toBeVisible();
  await details.getByRole("button", { name: /^Show .*history/i }).click();
  await expect(details.getByText("first-secret", { exact: true })).toBeVisible();
});

test("copies login values from the list and moves an item to Trash from its details", async ({
  page,
  context,
}) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.goto("/");
  await setUpMasterPassword(page, "synthetic-master-password");
  await createNamedVault(page, "List copy vault");
  const secret = "synthetic-secret";
  for (const { name, username, password } of [
    { name: "Full login", username: "synthetic-user", password: secret },
    { name: "Name only login", username: "", password: "" },
  ]) {
    await page.getByRole("button", { name: "New item", exact: true }).click();
    await page.getByRole("menuitem", { name: "New login", exact: true }).click();
    await page.getByLabel("Name", { exact: true }).fill(name);
    await page.getByLabel("Username", { exact: true }).fill(username);
    await page.getByLabel("Password", { exact: true }).fill(password);
    await page.getByRole("button", { name: "Create item" }).click();
  }

  await page.getByRole("button", { name: "Close details" }).click();

  const list = page.getByRole("list", { name: "Items", exact: true });
  const button = (name: string) => list.getByRole("button", { name, exact: true });
  const row = list
    .getByRole("listitem")
    .filter({ has: page.getByRole("button", { name: "Full login", exact: true }) });
  await expect(button("Name only login")).toBeVisible();
  await expect(list.getByRole("button", { name: /^Copy/ })).toHaveCount(2);
  await expect(list.getByRole("button", { name: /Trash/ })).toHaveCount(0);

  const copyUsername = button("Copy username: Full login");
  const copyPassword = button("Copy password: Full login");
  for (const width of [1280, 390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    const before = await row.boundingBox();
    await button("Full login").focus();
    for (const [copy, value] of [
      [copyUsername, "synthetic-user"],
      [copyPassword, secret],
    ] as const) {
      await page.keyboard.press("Tab");
      await expect(copy).toBeFocused();
      const target = await copy.boundingBox();
      expect(target?.width).toBeGreaterThanOrEqual(44);
      expect(target?.height).toBeGreaterThanOrEqual(44);
      await expect(copy).toBeInViewport({ ratio: 1 });
      await page.keyboard.press("Enter");
      await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe(value);
      await expect(copy).toBeFocused();
    }
    const messages = row.getByText(/^Copied\./);
    await expect(messages).toHaveText([kept, cleared]);
    for (const message of await messages.all()) {
      await expect(message).toBeInViewport({ ratio: 1 });
      const box = await message.boundingBox();
      for (const control of await row.getByRole("button").all()) {
        const other = await control.boundingBox();
        if (!box || !other) throw new Error("Expected a visible message and button");
        expect(box.y + box.height <= other.y || box.y >= other.y + other.height).toBe(true);
      }
    }
    expect(await row.boundingBox()).toEqual(before);
    await expect(page.getByText(secret)).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Close details" })).toHaveCount(0);
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)
    ).toBe(true);
  }

  const details = page.getByRole("region", { name: "Full login", exact: true });
  const trash = details.getByRole("button", { name: "Move to Trash", exact: true });
  const dialog = page.getByRole("dialog");
  await button("Full login").click();
  await trash.press("Enter");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(trash).toBeFocused();
  await trash.press("Enter");
  await dialog.getByRole("button", { name: "Move to Trash", exact: true }).press("Enter");
  await expect(page.getByText("Moved to Trash.", { exact: true })).toBeVisible();
  await expect(details).toHaveCount(0);
  await expect(button("Full login")).toHaveCount(0);
  await expect(page.getByRole("searchbox", { name: "Search items" })).toBeFocused();
});
