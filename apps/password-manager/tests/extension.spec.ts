import { readFile } from "node:fs/promises";
import { expect, type Page, test } from "@playwright/test";
import {
  backgroundWorker,
  builtExtensionPath,
  extensionIdFor,
  extensionUrl,
  launchExtension,
  openExtensionPage,
  openFixturePage,
  prepareModifiedExtension,
} from "./extension-harness.js";
import { startFixtureServer, strictContentSecurityPolicy } from "./fixture-server.js";

const masterPassword = "extension-test-master";

/** Creates a vault in the popup and opens the unlocked vault page. */
async function createVaultInPopup(popup: Page, name: string): Promise<void> {
  await popup.getByRole("button", { name: "Create new vault" }).click();
  await popup.getByLabel("Vault name").fill(name);
  await popup.getByLabel("Master password", { exact: true }).fill(masterPassword);
  await popup.getByLabel("Confirm password", { exact: true }).fill(masterPassword);
  await popup.getByRole("button", { name: "Create vault", exact: true }).click();
  await expect(popup).toHaveURL(/\/vault$/, { timeout: 60000 });
}

/** Unlocks the named vault from the selector, the way a popup reopen does. */
async function unlockVaultInPopup(popup: Page, name: string): Promise<void> {
  await popup.getByRole("button", { name, exact: true }).click();
  await popup.getByLabel("Master password", { exact: true }).fill(masterPassword);
  await popup.getByRole("button", { name: "Unlock", exact: true }).click();
  await expect(popup).toHaveURL(/\/vault$/, { timeout: 60000 });
}

test("the extension page renders the vault selector without offline setup errors", async ({
  browserName: _browserName,
}, testInfo) => {
  const { context, popup, extensionId, errors } = await launchExtension(
    testInfo.outputPath("profile")
  );
  try {
    await expect(popup.getByRole("button", { name: "Create new vault" })).toBeVisible();
    await expect(popup.getByText("Offline setup failed", { exact: false })).toHaveCount(0);
    expect(await popup.evaluate(() => location.protocol)).toBe("chrome-extension:");
    expect(popup.url()).toBe(extensionUrl(extensionId));
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a vault can be created, used, and unlocked in the extension", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120000);
  const { context, popup, extensionId, errors } = await launchExtension(
    testInfo.outputPath("profile")
  );
  try {
    const password = "extension-test-master";
    await popup.getByRole("button", { name: "Create new vault" }).click();
    await popup.getByLabel("Vault name").fill("Extension vault");
    await popup.getByLabel("Master password", { exact: true }).fill(password);
    await popup.getByLabel("Confirm password", { exact: true }).fill(password);
    await popup.getByRole("button", { name: "Create vault", exact: true }).click();
    await expect(popup).toHaveURL(/\/vault$/, { timeout: 60000 });
    await expect(popup.getByRole("link", { name: "New login" })).toBeVisible({ timeout: 30000 });

    // Client-side routing works from the extension page.
    await popup.getByRole("link", { name: "Settings", exact: true }).click();
    await expect(popup).toHaveURL(/\/settings$/);

    // The vault persists in extension IndexedDB and can be unlocked again.
    await popup.getByRole("complementary").getByRole("button", { name: "Lock vault" }).click();
    // Extension pages have no SPA fallback server: reloading a client-side
    // route fails, so re-enter through index.html (as the popup always does).
    await popup.goto(extensionUrl(extensionId));
    await popup.getByRole("button", { name: "Extension vault", exact: true }).click();
    await popup.getByLabel("Master password", { exact: true }).fill(password);
    await popup.getByRole("button", { name: "Unlock", exact: true }).click();
    await expect(popup).toHaveURL(/\/vault$/, { timeout: 60000 });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a fixture login page and the extension popup share one browser context", async ({
  browserName: _browserName,
}, testInfo) => {
  const fixtures = await startFixtureServer();
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    const { page, errors } = await openFixturePage(context, fixtures.origin, "/login");
    const password = page.getByLabel("Password", { exact: true });
    await expect(page.getByLabel("Username", { exact: true })).toBeVisible();
    await expect(password).toBeVisible();
    await expect(password).toHaveAttribute("type", "password");
    await expect(page.getByRole("button", { name: "Sign in", exact: true })).toBeVisible();
    expect(errors).toEqual([]);
    expect(page.url()).toContain("127.0.0.1:");
    expect(popup.url()).toBe(extensionUrl(extensionId));
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("a fixture page renders its login fields after the first paint", async ({
  browserName: _browserName,
}, testInfo) => {
  const fixtures = await startFixtureServer();
  const { context } = await launchExtension(testInfo.outputPath("profile"));
  try {
    const { page, errors } = await openFixturePage(context, fixtures.origin, "/deferred-login");
    await expect(page.getByLabel("Username", { exact: true })).toBeVisible({ timeout: 15000 });
    await expect(page.getByLabel("Password", { exact: true })).toBeVisible({ timeout: 15000 });
    // The page replaces this placeholder with the login form.
    await expect(page.getByText("The login form loads now.")).toHaveCount(0);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("a fixture login page names its fields with autocomplete hints", async ({
  browserName: _browserName,
}, testInfo) => {
  const fixtures = await startFixtureServer();
  const { context } = await launchExtension(testInfo.outputPath("profile"));
  try {
    const { page, errors } = await openFixturePage(context, fixtures.origin, "/autocomplete-login");
    await expect(page.locator('input[autocomplete="username"]')).toBeVisible();
    await expect(page.locator('input[autocomplete="current-password"]')).toHaveCount(1);
    await expect(page.getByRole("button", { name: "Continue", exact: true })).toBeVisible();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("a login page served with a strict Content Security Policy still shows its form", async ({
  browserName: _browserName,
}, testInfo) => {
  const fixtures = await startFixtureServer();
  const { context } = await launchExtension(testInfo.outputPath("profile"));
  try {
    const { page, response, errors } = await openFixturePage(
      context,
      fixtures.origin,
      "/csp-login"
    );
    await expect(page.getByLabel("Username", { exact: true })).toBeVisible();
    await expect(page.getByLabel("Password", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Sign in", exact: true })).toBeVisible();
    expect(response?.headers()["content-security-policy"]).toBe(strictContentSecurityPolicy);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("the extension fails without its background service worker", async ({
  browserName: _browserName,
}, testInfo) => {
  // The worker owns every vault database. Without it the popup cannot reach a
  // vault, so this copy must not behave like the built extension.
  const { extensionPath, extensionId } = await prepareModifiedExtension(testInfo, {
    removeBackgroundWorker: true,
  });
  const { context, popup, errors } = await launchExtension(testInfo.outputPath("profile"), {
    extensionPath,
  });
  try {
    await expect(popup.getByRole("alert")).toBeVisible();
    await expect(popup.getByRole("button", { name: "Create new vault" })).toHaveCount(0);
    // The popup page itself still loads; only the vault operations fail.
    expect(context.serviceWorkers()).toEqual([]);
    expect(popup.url()).toBe(`chrome-extension://${extensionId}/index.html`);
    expect(extensionId).not.toBe(extensionIdFor(builtExtensionPath));
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a vault created in the popup survives a popup close and reopen", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120000);
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Survives close");
    // Lock the vault in the worker, so the reopen starts from the selector.
    await popup.getByRole("complementary").getByRole("button", { name: "Lock vault" }).click();
    await expect(popup.getByRole("button", { name: "Survives close", exact: true })).toBeVisible();
    await popup.close();
    const reopened = await openExtensionPage(context, extensionId);
    await expect(
      reopened.page.getByRole("button", { name: "Survives close", exact: true })
    ).toBeVisible({
      timeout: 30000,
    });
    await unlockVaultInPopup(reopened.page, "Survives close");
    await expect(reopened.page.getByRole("button", { name: "Lock vault" })).toBeVisible();
    expect(reopened.errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a vault unlocked in the popup is still unlocked in a new popup window", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120000);
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Shared session");
    await expect(popup.getByRole("button", { name: "Lock vault" })).toBeVisible();
    // Close the window that holds the unlocked session and open a new one.
    await popup.close();
    const reopened = await openExtensionPage(context, extensionId);
    // The worker kept the session, so the new window opens the unlocked vault.
    await expect(reopened.page).toHaveURL(/\/vault$/, { timeout: 60000 });
    await expect(reopened.page.getByRole("button", { name: "Lock vault" })).toBeVisible();
    await expect(reopened.page.getByRole("link", { name: "New login" })).toBeVisible();
    expect(reopened.errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a content-script-style request from a fixture page reaches the worker", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120000);
  const fixtures = await startFixtureServer();
  // A copy of the built extension with one content script, which asks the worker
  // for the session state and writes the answer into the page.
  const { extensionPath } = await prepareModifiedExtension(
    testInfo,
    {
      contentScripts: [
        { matches: ["http://127.0.0.1/*"], js: ["content-probe.js"], runAt: "document_start" },
      ],
    },
    {
      "content-probe.js": await readFile(
        new URL("fixtures/content-probe.js", import.meta.url),
        "utf8"
      ),
    }
  );
  const { context, popup } = await launchExtension(testInfo.outputPath("profile"), {
    extensionPath,
  });
  try {
    await createVaultInPopup(popup, "Probe vault");
    await expect(popup.getByRole("button", { name: "Lock vault" })).toBeVisible();

    const { page, errors } = await openFixturePage(context, fixtures.origin, "/login");
    await expect(page.getByLabel("Username", { exact: true })).toBeVisible();
    await expect
      .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-content-probe")))
      .not.toBeNull();
    const probe = await page.evaluate(() =>
      document.documentElement.getAttribute("data-content-probe")
    );
    const answer = JSON.parse(probe ?? "{}") as {
      response: {
        type: string;
        vaults: Array<{ label: string }>;
        unlocked: { label: string } | null;
        lockSettings: { timeoutMinutes: number } | null;
      } | null;
      failure: string | null;
    };
    expect(answer.failure).toBeNull();
    if (answer.response === null) throw new Error("The worker did not answer the page request");
    // The worker answered the page request, and it holds the unlocked session.
    expect(answer.response.type).toBe("session:status");
    expect(answer.response.vaults.map((vault) => vault.label)).toEqual(["Probe vault"]);
    expect(answer.response.unlocked?.label).toBe("Probe vault");
    expect(answer.response.lockSettings?.timeoutMinutes).toBe(5);
    // No page can read the master password or a decrypted item from the message.
    expect(JSON.stringify(answer.response)).not.toContain(masterPassword);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("the harness reaches a background service worker target", async ({
  browserName: _browserName,
}, testInfo) => {
  const { extensionPath, extensionId } = await prepareModifiedExtension(
    testInfo,
    { backgroundWorkerFile: "probe-worker.js" },
    { "probe-worker.js": "self.addEventListener('install', () => self.skipWaiting());\n" }
  );
  const { context } = await launchExtension(testInfo.outputPath("profile"), { extensionPath });
  try {
    const worker = await backgroundWorker(context, extensionId);
    expect(worker.url()).toBe(`chrome-extension://${extensionId}/probe-worker.js`);
    // The target runs in the extension origin, not in a page.
    expect(await worker.evaluate(() => self.location.origin)).toBe(
      `chrome-extension://${extensionId}`
    );
  } finally {
    await context.close();
  }
});

test("a second extension page opens in the same context", async ({
  browserName: _browserName,
}, testInfo) => {
  const { context, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    const { page, errors } = await openExtensionPage(context, extensionId);
    await expect(page.getByRole("button", { name: "Create new vault" })).toBeVisible();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});
