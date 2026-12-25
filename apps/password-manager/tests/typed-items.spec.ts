import { expect, test } from "@playwright/test";

test("creates, edits, reveals and filters typed vault items", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Create new vault" }).click();
  await page.getByLabel("Vault name").fill("Typed items vault");
  await page.getByLabel("Master password", { exact: true }).fill("synthetic-master-password");
  await page.getByLabel("Confirm password").fill("synthetic-master-password");
  await page.getByRole("button", { name: "Create vault", exact: true }).click();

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

  await page.setViewportSize({ width: 390, height: 844 });
  const filters = page.getByRole("button", { name: "Filters and sort" });
  for (const { kind, name } of cases) {
    await filters.click();
    await page.locator(`input[name="item-type"][value="${kind}"]`).check();
    await filters.click();
    await expect(list.getByRole("listitem")).toHaveCount(1);
    await expect(list.getByRole("listitem")).toContainText(name);
  }
});
