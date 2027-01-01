import { expect, type Page, test } from "@playwright/test";
import { checkLoggerOfflineRoutes } from "../../logger/tests/offline-routes.js";
import {
  checkDamagedShell,
  checkOfflineRoutes,
} from "../../password-manager/tests/offline-routes.js";
import { createNamedVault, setUpMasterPassword } from "../../password-manager/tests/vault-flow.js";

const passwordManager = "/password-manager";
const logger = "/logger";

async function openOptions(page: Page, name: string) {
  const summary = page.locator("summary").filter({ hasText: name });
  await expect(summary).toBeVisible();
  if (!(await summary.evaluate((element) => (element.parentElement as HTMLDetailsElement).open)))
    await summary.click();
}

async function startSync(page: Page, app: string) {
  await page.goto(`${app}/settings`);
  await openOptions(page, "Use a sync code instead");
  await page.getByRole("button", { name: "Create a new room" }).click();
  await expect(page.getByText("Device sync is on.")).toBeVisible();
}

async function approve(page: Page) {
  const publicKey = await page.evaluate(async () => {
    const pair = await crypto.subtle.generateKey("Ed25519", true, ["sign", "verify"]);
    const raw = await crypto.subtle.exportKey("raw", (pair as CryptoKeyPair).publicKey);
    return Array.from(new Uint8Array(raw), (byte) => byte.toString(16).padStart(2, "0")).join("");
  });
  await openOptions(page, "Advanced connection settings");
  await openOptions(page, "Manual device approval");
  await page.getByLabel("Paste public key").fill(publicKey);
  await page.getByRole("button", { name: "Review key" }).click();
  await page.getByRole("button", { name: "Confirm device" }).click();
  await expect(page.getByText("Device options", { exact: true })).toHaveCount(1);
}

/** The Room code and device key that an app shows after a fresh load, once it lists its devices. */
async function deviceState(page: Page, app: string, devices: number) {
  await page.goto(`${app}/settings`);
  await expect(page.getByRole("button", { name: "Add a device", exact: true })).toBeEnabled();
  // The app reads its device group after it shows the Room.
  await expect(page.getByText("Device options", { exact: true })).toHaveCount(devices);
  if (!(await page.getByText("Device sync is on.").count())) return {};
  return {
    code: await page.getByLabel("Sync code", { exact: true }).inputValue(),
    key: await page.getByLabel("This device’s public key").inputValue(),
  };
}

test("Logger routes start offline under the base path", async ({ page, context }) => {
  await checkLoggerOfflineRoutes(page, context, logger);
});

test("every Password Manager route opens offline under its base path", async ({
  page,
  context,
}) => {
  await checkOfflineRoutes(page, context, passwordManager);
});

test("a damaged Logger shell explains recovery under its base path", async ({ page }) => {
  await checkDamagedShell(page, logger);
});

test("a damaged Password Manager shell explains recovery under its base path", async ({ page }) => {
  await checkDamagedShell(page, passwordManager);
});

test("apps on one origin keep separate Rooms, identities, approvals, and names", async ({
  page,
}) => {
  await page.goto(`${passwordManager}/`);
  await setUpMasterPassword(page, "synthetic master password");
  await createNamedVault(page, "Shared origin vault");
  await expect(page.getByRole("button", { name: "New item" })).toBeVisible();
  await page.goto(`${logger}/`);
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: /^Diary/ }).click();
  await expect(page.getByRole("heading", { name: "Diary", exact: true })).toBeVisible();

  await startSync(page, passwordManager);
  await approve(page);
  const vault = await deviceState(page, passwordManager, 1);
  expect(vault.code?.split(" ")).toHaveLength(12);
  expect(await deviceState(page, logger, 0)).toEqual({});

  // Join, approve, replace, and leave in Logger. Password Manager stays as it was.
  await startSync(page, logger);
  await approve(page);
  const first = await deviceState(page, logger, 1);
  expect(first.code).not.toBe(vault.code);
  expect(first.key).not.toBe(vault.key);
  expect(await deviceState(page, passwordManager, 1)).toEqual(vault);

  await page.goto(`${logger}/settings`);
  await openOptions(page, "Sync code and reset options");
  await page.getByRole("button", { name: "Start a new sync chain" }).click();
  await page.getByRole("button", { name: "Start the new sync chain" }).click();
  await expect(page.getByLabel("Sync code")).not.toHaveValue(first.code ?? "");
  // Approvals do not move to the new Room.
  await expect(page.getByText("No devices added yet")).toBeVisible();
  await approve(page);
  await openOptions(page, "Device options");
  await page.getByRole("button", { name: "Remove device", exact: true }).click();
  await page
    .getByRole("dialog", { name: "Remove device" })
    .getByRole("button", { name: "Remove device", exact: true })
    .click();
  await expect(page.getByText("No devices added yet")).toBeVisible();
  expect(await deviceState(page, passwordManager, 1)).toEqual(vault);

  const names = await page.evaluate(async () => {
    const { held = [], pending = [] } = await navigator.locks.query();
    return {
      databases: (await indexedDB.databases()).map(({ name }) => name ?? ""),
      locks: [...held, ...pending].map(({ name }) => name ?? ""),
      keys: Object.keys(localStorage),
      sessionKeys: Object.keys(sessionStorage),
    };
  });
  expect(names.databases.length).toBeGreaterThan(4);
  expect(names.locks.length).toBeGreaterThan(0);
  const owned = /(^|[:"/])(password-manager|logger)[./"]/;
  // SvelteKit's own scroll and snapshot state is per tab.
  const framework = /^sveltekit:/;
  const unnamed = Object.values(names)
    .flat()
    .filter((name) => !owned.test(name) && !framework.test(name));
  expect(unnamed).toEqual([]);
});
