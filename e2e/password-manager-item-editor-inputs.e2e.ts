import { expect, type Page, test } from "@playwright/test";
import { passwordManagerURL } from "./backend.mjs";

const masterPassword = "synthetic-master-password";

async function createVault(page: Page) {
  await page.goto(passwordManagerURL);
  await page.getByRole("button", { name: "Create new vault", exact: true }).click();
  await page.getByLabel("Vault name", { exact: true }).fill("Item editor vault");
  await page.getByLabel("Master password", { exact: true }).fill(masterPassword);
  await page.getByLabel("Confirm password", { exact: true }).fill(masterPassword);
  await page.getByRole("button", { name: "Create vault", exact: true }).click();
  await expect(page).toHaveURL(`${passwordManagerURL}/vault`);
}

async function startItem(page: Page, kind: string, name: string) {
  await page.getByRole("button", { name: "New item", exact: true }).click();
  await page.getByRole("menuitem", { name: `New ${kind}`, exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill(name);
}

async function openDetails(page: Page, name: string) {
  await page.getByRole("button", { name, exact: true }).click();
  return page.getByRole("region", { name: "Item details" });
}

test("Secure Note text is immediately editable but masked in saved details", async ({ page }) => {
  const name = "Example secure note";
  const original = "Synthetic private note\nSecond line";
  const updated = "Updated synthetic private note\nSecond line";
  const editor = page.getByRole("textbox", { name: "Notes", exact: true });

  await createVault(page);
  await startItem(page, "secure note", name);
  await expect(editor).toBeVisible();
  await editor.fill(original);
  await page.getByRole("button", { name: "Create item", exact: true }).click();

  const details = await openDetails(page, name);
  await expect(details.getByText(original)).toHaveCount(0);
  await expect(details.getByRole("button", { name: "Show Notes", exact: true })).toBeVisible();
  await details.getByRole("button", { name: "Edit", exact: true }).click();
  await expect(editor).toBeVisible();
  await expect(editor).toHaveValue(original);
  await editor.fill(updated);
  await page.getByRole("button", { name: "Save changes", exact: true }).click();

  await openDetails(page, name);
  await expect(details.getByText(updated)).toHaveCount(0);
  await details.getByRole("button", { name: "Show Notes", exact: true }).click();
  await expect(details.getByText(updated, { exact: true })).toBeVisible();
});

test("login fields persist edits without browser ownership warnings", async ({ page, context }) => {
  const diagnostics: string[] = [];
  page.on("pageerror", (error) => diagnostics.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error" || message.text().includes("ownership_invalid_")) {
      diagnostics.push(message.text());
    }
  });
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const name = "Example login fields";
  const username = page.getByRole("textbox", { name: "Username", exact: true });
  const notes = page.getByRole("textbox", { name: "Notes", exact: true });
  const password = page.getByLabel("Password", { exact: true });
  const original = {
    username: "Synthetic original username",
    notes: "Synthetic original Notes",
    password: "Synthetic original Password",
  };
  const updated = {
    username: "Synthetic updated username",
    notes: "Synthetic updated Notes",
    password: "Synthetic updated Password",
  };

  await createVault(page);
  await startItem(page, "login", name);
  await username.fill(original.username);
  await notes.fill(original.notes);
  await password.fill(original.password);
  await page.getByLabel("Confirm password", { exact: true }).fill(original.password);
  await page.getByRole("button", { name: "Create item", exact: true }).click();

  const details = await openDetails(page, name);
  await details.getByRole("button", { name: "Edit", exact: true }).click();
  await username.fill(updated.username);
  await notes.fill(updated.notes);
  await password.fill(updated.password);
  await page.getByLabel("Confirm password", { exact: true }).fill(updated.password);
  await page.getByRole("button", { name: "Save changes", exact: true }).click();

  const reopened = await openDetails(page, name);
  await reopened.getByRole("button", { name: "Edit", exact: true }).click();
  await expect(username).toHaveValue(updated.username);
  await expect(notes).toHaveValue(updated.notes);
  await expect(password).toHaveValue(updated.password);
  expect(diagnostics).toEqual([]);
});
