import { execFileSync } from "node:child_process";
import { cp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { env } from "node:process";
import { expect, type Page, test } from "@playwright/test";
import type { ExtensionResponse } from "../src/lib/extension/protocol.js";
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

async function setUpMasterPassword(popup: Page): Promise<void> {
  await popup.getByLabel("Master password", { exact: true }).fill(masterPassword);
  await popup.getByLabel("Confirm master password", { exact: true }).fill(masterPassword);
  await popup.getByRole("button", { name: "Create master password", exact: true }).click();
  await expect(popup.getByRole("button", { name: "Create new vault" })).toBeVisible();
}

async function createVaultInPopup(popup: Page, name: string): Promise<void> {
  await setUpMasterPassword(popup);
  await popup.getByRole("button", { name: "Create new vault" }).click();
  await popup.getByLabel("Vault name").fill(name);
  await expect(popup.getByLabel("Master password", { exact: true })).toHaveCount(0);
  await popup.getByRole("button", { name: "Create vault", exact: true }).click();
  await expect(popup).toHaveURL(/\/vault$/, { timeout: 60000 });
}

async function unlockVaultInPopup(popup: Page, name: string): Promise<void> {
  await popup.getByLabel("Master password", { exact: true }).fill(masterPassword);
  await popup.getByRole("button", { name: "Unlock", exact: true }).click();
  await popup.getByRole("button", { name, exact: true }).click();
  await expect(popup).toHaveURL(/\/vault$/, { timeout: 60000 });
}

test("the extension page requires master password setup without offline setup errors", async ({
  browserName: _browserName,
}, testInfo) => {
  const { context, popup, extensionId, errors } = await launchExtension(
    testInfo.outputPath("profile")
  );
  try {
    await expect(popup.getByRole("heading", { name: "Create master password" })).toBeVisible();
    await expect(popup.getByRole("button", { name: "Create new vault" })).toHaveCount(0);
    const password = popup.getByLabel("Master password", { exact: true });
    await password.fill("passwordpassword");
    await popup.getByLabel("Confirm master password", { exact: true }).fill("passwordpassword");
    await popup.getByRole("button", { name: "Create master password", exact: true }).click();
    await expect(password).toHaveAccessibleDescription(/Avoid repeated words/);
    expect(
      await popup.evaluate(() =>
        chrome.runtime.sendMessage({ type: "vault:setup", password: "passwordpassword" })
      )
    ).toMatchObject({ ok: false, error: expect.stringContaining("Avoid repeated words") });
    expect(
      await popup.evaluate(() =>
        chrome.runtime.sendMessage({
          type: "vault:create",
          name: "Before setup",
        })
      )
    ).toMatchObject({ ok: false });
    await expect(popup.getByText("Offline setup failed", { exact: false })).toHaveCount(0);
    expect(await popup.evaluate(() => location.protocol)).toBe("chrome-extension:");
    expect(popup.url()).toBe(extensionUrl(extensionId));
    const commands = await popup.evaluate(() => chrome.commands.getAll());
    expect(commands).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ name: "fill-menu", shortcut: "Alt+Shift+L" }),
        expect.objectContaining({ name: "generate-password", shortcut: "Alt+Shift+G" }),
      ])
    );
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("the built manifest declares only the intended extension access", async () => {
  const manifest = JSON.parse(await readFile(join(builtExtensionPath, "manifest.json"), "utf8"));
  expect(manifest).toMatchObject({
    manifest_version: 3,
    icons: { "256": "icon256x256.png" },
    action: {
      default_popup: "index.html?popup",
      default_title: "Password Manager",
      default_icon: "icon256x256.png",
    },
    background: { service_worker: "background.js", type: "module" },
    content_security_policy: {
      extension_pages: "script-src 'self' 'wasm-unsafe-eval'; object-src 'self';",
    },
  });
  expect([...manifest.permissions].sort()).toEqual([
    "alarms",
    "contextMenus",
    "storage",
    "tabs",
    "unlimitedStorage",
    "webNavigation",
  ]);
  for (const key of ["host_permissions", "optional_host_permissions", "optional_permissions"]) {
    expect(manifest).not.toHaveProperty(key);
  }
  expect(manifest.content_scripts).toEqual([
    {
      matches: ["http://*/*", "https://*/*"],
      js: ["content.js"],
      run_at: "document_idle",
      all_frames: false,
    },
  ]);
  expect(manifest.web_accessible_resources).toEqual([
    {
      resources: ["callback.html"],
      matches: ["http://localhost/*", "http://127.0.0.1/*", "https://*/*"],
    },
  ]);
  expect(manifest.commands).toEqual({
    "fill-menu": {
      suggested_key: { default: "Alt+Shift+L" },
      description: "Open the Password Manager fill menu",
    },
    "generate-password": {
      suggested_key: { default: "Alt+Shift+G" },
      description: "Generate a password in the focused field",
    },
  });
});

test("an unpacked extension update preserves vault items and the lock setting", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120_000);
  const extensionPath = testInfo.outputPath("unpacked");
  const profile = testInfo.outputPath("profile");
  const manifestPath = join(extensionPath, "manifest.json");
  const oldBuild = env["OF_EXTENSION_PREVIOUS_BUILD"];
  await cp(oldBuild ?? builtExtensionPath, extensionPath, { recursive: true });
  const manifest = JSON.parse(await readFile(join(builtExtensionPath, "manifest.json"), "utf8"));
  if (oldBuild) {
    // The original main build has no worker and must not be patched.
    expect(JSON.parse(await readFile(manifestPath, "utf8"))).not.toHaveProperty("background");
  } else {
    // CI models the previous version with the same bundle and storage format.
    await writeFile(manifestPath, JSON.stringify({ ...manifest, version: "0.0.0" }));
  }
  const previous = await launchExtension(profile, { extensionPath });
  try {
    expect(await previous.popup.evaluate(() => chrome.runtime.getManifest().version)).toBe("0.0.0");
    if (oldBuild) {
      await previous.popup.getByRole("button", { name: "Create new vault" }).click();
      await previous.popup.getByLabel("Vault name").fill("Update vault");
      await previous.popup.getByLabel("Master password", { exact: true }).fill(masterPassword);
      await previous.popup.getByLabel("Confirm password", { exact: true }).fill(masterPassword);
      await previous.popup.getByRole("button", { name: "Create vault", exact: true }).click();
      await expect(previous.popup).toHaveURL(/\/vault$/, { timeout: 60_000 });
    } else {
      await createVaultInPopup(previous.popup, "Update vault");
    }
    await previous.popup.getByRole("link", { name: "New login" }).click();
    await previous.popup.getByLabel("Name", { exact: true }).fill("Retained login");
    await previous.popup.getByLabel("Username", { exact: true }).fill("retained-user");
    await previous.popup.getByRole("button", { name: "Create item" }).click();
    await expect(previous.popup.getByText("Retained login", { exact: true }).first()).toBeVisible();
    await previous.popup.getByRole("link", { name: "Settings", exact: true }).click();
    await previous.popup.getByRole("link", { name: "Security", exact: true }).click();
    await previous.popup.getByLabel("Lock after inactivity").selectOption("0");
    await previous.popup.getByRole("button", { name: "Save lock settings" }).click();
    await expect(previous.popup.getByText("Lock settings saved.")).toBeVisible();
  } finally {
    await previous.context.close();
  }

  // Replace all files without changing the path-derived extension ID or profile.
  await rm(extensionPath, { recursive: true });
  await cp(builtExtensionPath, extensionPath, { recursive: true });
  const updated = await launchExtension(profile, { extensionPath });
  try {
    const installed = await updated.popup.evaluate(() => ({
      version: chrome.runtime.getManifest().version,
      id: chrome.runtime.id,
    }));
    expect(installed.version).not.toBe("0.0.0");
    expect(installed).toEqual({ version: manifest.version, id: previous.extensionId });
    await unlockVaultInPopup(updated.popup, "Update vault");
    await updated.popup.getByText("Retained login", { exact: true }).first().click();
    await expect(updated.popup.getByText("retained-user", { exact: true }).last()).toBeVisible();
    await updated.popup.getByRole("link", { name: "Settings", exact: true }).click();
    await updated.popup.getByRole("link", { name: "Security", exact: true }).click();
    await expect(updated.popup.getByLabel("Lock after inactivity")).toHaveValue("0");
  } finally {
    await updated.context.close();
  }
});

test("transfers password-protected Bitwarden JSON between extension profiles", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(60_000);
  const filePassword = "synthetic-extension-export-password";
  const source = await launchExtension(testInfo.outputPath("source"));
  const exportPath = testInfo.outputPath("bitwarden.json");
  try {
    const { popup } = source;
    await createVaultInPopup(popup, "Transfer source");
    await popup.getByRole("link", { name: "New login" }).click();
    await popup.getByLabel("Name", { exact: true }).fill("Synthetic login");
    await popup.getByLabel("Username", { exact: true }).fill("synthetic-user");
    await popup.getByRole("button", { name: "Create item" }).click();
    await expect(popup.getByText("Synthetic login", { exact: true }).first()).toBeVisible();
    await popup
      .getByRole("navigation", { name: "Main navigation" })
      .getByText("Tools", { exact: true })
      .click();
    await popup.getByRole("link", { name: "Export vault" }).click();
    await expect(popup.getByLabel("File format")).toHaveValue("encrypted");
    await popup.getByLabel("Vault master password").fill(masterPassword);
    await popup.getByLabel("Export password", { exact: true }).fill(filePassword);
    await popup.getByLabel("Confirm export password").fill(filePassword);
    const [file] = await Promise.all([
      popup.waitForEvent("download"),
      popup.getByRole("button", { name: "Download encrypted export" }).click(),
    ]);
    await file.saveAs(exportPath);
  } finally {
    await source.context.close();
  }

  const destination = await launchExtension(testInfo.outputPath("destination"));
  try {
    const { popup } = destination;
    await createVaultInPopup(popup, "Transfer destination");
    await popup
      .getByRole("navigation", { name: "Main navigation" })
      .getByText("Tools", { exact: true })
      .click();
    await popup.getByRole("link", { name: "Import items" }).click();
    await popup.getByLabel("File format").selectOption("encrypted");
    await popup.getByLabel("Bitwarden file").setInputFiles(exportPath);
    await popup.getByLabel("Export password", { exact: true }).fill(filePassword);
    await popup.getByRole("button", { name: "Import items" }).click();
    await expect(popup.getByText("Import complete: 1 item, 0 folders.")).toBeVisible();
    await popup.getByRole("link", { name: "Back to vault" }).click();
    await popup.getByText("Synthetic login", { exact: true }).first().click();
    await expect(popup.getByText("synthetic-user", { exact: true }).last()).toBeVisible();
  } finally {
    await destination.context.close();
  }
});

test("the inline autofill icon opens the extension to unlock", async ({
  browserName: _browserName,
}, testInfo) => {
  const fixtures = await startFixtureServer();
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Locked test vault");
    await popup.getByRole("button", { name: "Lock vault" }).click();
    const { page } = await openFixturePage(context, fixtures.origin, "/login");
    await page.bringToFront();
    const icon = page.locator("of-password-manager-fill");
    await expect(icon).toBeVisible();
    const field = await page.getByLabel("Password", { exact: true }).boundingBox();
    const bounds = await icon.boundingBox();
    expect(bounds?.width).toBe(20);
    expect(bounds?.x).toBeGreaterThan(field?.x ?? Infinity);
    expect((bounds?.x ?? Infinity) + 20).toBeLessThan((field?.x ?? 0) + (field?.width ?? 0));
    await icon.click();
    const cdp = await context.newCDPSession(page);
    await expect
      .poll(async () =>
        (await cdp.send("Accessibility.getFullAXTree")).nodes.map((node) => node.name?.value)
      )
      .toContain("Unlock vault");
    await page.keyboard.press("Tab");
    const [unlock] = await Promise.all([
      context.waitForEvent("page"),
      page.keyboard.press("Enter"),
    ]);
    await expect(unlock).toHaveURL(new URL("index.html", extensionUrl(extensionId)).href);
    await expect(unlock.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
    await unlock.setViewportSize({ width: 800, height: 700 });
    await expect(unlock.locator("html")).toHaveCSS("width", "800px");
    await expect(unlock.locator("html")).toHaveCSS("height", "700px");
    await unlock.setViewportSize({ width: 300, height: 400 });
    await expect(unlock.locator("html")).toHaveCSS("width", "320px");
    await expect(unlock.locator("html")).toHaveCSS("height", "480px");
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("native Chromium shortcut opens the fill menu", async ({
  browserName: _browserName,
}, testInfo) => {
  const keyboard = env["OF_EXTENSION_XDOTOOL"];
  test.skip(!keyboard, "Requires an X11 display and xdotool");
  if (!keyboard) return;
  const fixtures = await startFixtureServer();
  const { context } = await launchExtension(testInfo.outputPath("profile"), { headless: false });
  try {
    const { page } = await openFixturePage(context, fixtures.origin, "/login");
    await page.bringToFront();
    await expect(page.locator("of-password-manager-fill")).toBeVisible();
    await page.getByLabel("Password", { exact: true }).click();
    const cdp = await context.newCDPSession(page);
    const names = async () =>
      (await cdp.send("Accessibility.getFullAXTree")).nodes.map((node) => node.name?.value);
    const prompt = "Unlock vault";
    expect(await names()).not.toContain(prompt);
    execFileSync(keyboard, ["key", "Alt+Shift+l"]);
    await expect.poll(names).toContain(prompt);
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("Sync Server sign-in is reachable before creating a vault", async ({
  browserName: _browserName,
}, testInfo) => {
  const { context, popup } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await popup.getByRole("link", { name: "Sync and device settings" }).click();
    await expect(popup.getByRole("button", { name: "Sign in to sync" })).toBeVisible();
    await expect(popup.getByLabel("Sync Server URL")).toBeVisible();
    await expect(popup.getByText("Not connected", { exact: true })).toBeVisible();
    await expect(popup.getByText("Check the URL", { exact: false })).toHaveCount(0);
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
    await createVaultInPopup(popup, "Extension vault");
    await expect(popup.getByRole("link", { name: "New login" })).toBeVisible({ timeout: 30000 });

    // Lock keeps the page of this window for the next unlock.
    await popup.getByRole("link", { name: "New login" }).click();
    await expect(popup).toHaveURL(/\/vault\/new\?kind=login$/);
    await popup.getByRole("complementary").getByRole("button", { name: "Lock vault" }).click();
    await popup.getByLabel("Master password", { exact: true }).fill(masterPassword);
    await popup.getByRole("button", { name: "Unlock", exact: true }).click();
    await popup.getByRole("button", { name: "Extension vault", exact: true }).click();
    await expect(popup).toHaveURL(/\/vault\/new\?kind=login$/);

    // Client-side routing works from the extension page.
    await popup.getByRole("link", { name: "Settings", exact: true }).click();
    await expect(popup).toHaveURL(/\/settings$/);
    // Shared vaults are managed in the web app only.
    const sections = popup.getByRole("navigation", { name: "Settings sections" });
    await expect(sections.getByRole("link")).toHaveText(["Sync and devices", "Security"]);

    // The vault persists in extension IndexedDB and can be unlocked again.
    await popup.getByRole("complementary").getByRole("button", { name: "Lock vault" }).click();
    // Extension pages have no SPA fallback server: reloading a client-side
    // route fails, so re-enter through index.html (as the popup always does).
    await popup.goto(extensionUrl(extensionId));
    const wrong = await popup.evaluate(() =>
      chrome.runtime.sendMessage({ type: "vault:unlock", password: "wrong-password" })
    );
    expect(wrong).toMatchObject({
      ok: false,
      error: expect.stringContaining("Wrong master password"),
    });
    await expect(popup.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
    await unlockVaultInPopup(popup, "Extension vault");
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
    // Lock the profile so the next popup asks for the master password.
    await popup.getByRole("complementary").getByRole("button", { name: "Lock vault" }).click();
    await expect(popup.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
    await popup.close();
    const reopened = await openExtensionPage(context, extensionId);
    await expect(
      reopened.page.getByRole("heading", { name: "Unlock Password Manager" })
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

async function sessionBinding(page: Page) {
  return page.evaluate(async () => {
    const { generation, unlocked } = (await chrome.runtime.sendMessage({
      type: "session:status",
    })) as { generation: string; unlocked: { id: string } | null };
    if (!unlocked) throw new Error("Expected an unlocked vault.");
    return { generation, vaultId: unlocked.id };
  });
}

test("master password confirmation is bound to the current worker session", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120_000);
  const { context, popup } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Confirmation vault");
    const binding = await sessionBinding(popup);
    const confirm = (password: string, owner = binding) =>
      popup.evaluate(
        ({ password, binding }) =>
          chrome.runtime.sendMessage({ type: "vault:confirmMasterPassword", password, binding }),
        { password, binding: owner }
      );
    expect(await confirm("wrong-password")).toMatchObject({
      ok: false,
      error: expect.stringContaining("Wrong master password"),
    });
    expect(await confirm(masterPassword)).toEqual({ type: "vault:confirmMasterPassword" });
    expect(await sessionBinding(popup)).toEqual(binding);

    const stale = { ok: false, error: "Vault session changed." };
    expect(await confirm(masterPassword, { ...binding, vaultId: crypto.randomUUID() })).toEqual(
      stale
    );
    await popup.evaluate(() => chrome.runtime.sendMessage({ type: "vault:lock" }));
    expect(await confirm(masterPassword)).toEqual(stale);
  } finally {
    await context.close();
  }
});

function createBoundFolder(page: Page, binding: Awaited<ReturnType<typeof sessionBinding>>) {
  return page.evaluate(
    (binding) =>
      chrome.runtime.sendMessage({
        type: "vault:createFolder",
        name: "Bound folder",
        binding,
      }),
    binding
  );
}

test("a second window cannot use a stale vault binding after a vault switch", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120_000);
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Shared vault");
    const [other] = await Promise.all([
      context.waitForEvent("page"),
      popup.evaluate(
        (url) => chrome.windows.create({ url, type: "popup" }),
        extensionUrl(extensionId)
      ),
    ]);
    await expect(other).toHaveURL(/\/vault$/);
    const stale = await sessionBinding(other);
    await popup.evaluate(async (vaultId) => {
      await chrome.runtime.sendMessage({ type: "vault:create", name: "Second vault" });
      return chrome.runtime.sendMessage({ type: "vault:select", vaultId });
    }, stale.vaultId);
    const current = await sessionBinding(popup);
    expect(current.generation).not.toBe(stale.generation);
    const failure = { ok: false, error: "Vault session changed." };
    expect(await createBoundFolder(other, stale)).toEqual(failure);
    expect(
      await createBoundFolder(other, {
        ...current,
        vaultId: "3f8b0d3c-7f4a-4d4e-9a1c-2b6f5c8d1e0a",
      })
    ).toEqual(failure);
    expect(await createBoundFolder(popup, current)).toMatchObject({
      type: "vault:createFolder",
      folder: { name: "Bound folder" },
    });
    const [interrupted, locked] = await other.evaluate(
      (vaultId) =>
        Promise.all([
          chrome.runtime.sendMessage({ type: "vault:select", vaultId }),
          chrome.runtime.sendMessage({ type: "vault:lock" }),
        ]),
      current.vaultId
    );
    expect(interrupted).toEqual(failure);
    expect(locked).toMatchObject({ type: "vault:lock", unlocked: null });
  } finally {
    await context.close();
  }
});

test("the worker limits top-frame content scripts to matching requests for their own URL", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120000);
  const fixtures = await startFixtureServer();
  // A copy of the built extension with one content script, which asks the worker
  // for allowed and refused operations and reports whether each passed.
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
    const probe = await page.locator("html").getAttribute("data-content-probe");
    expect(JSON.parse(probe ?? "{}")).toEqual({
      sessionStorageRefused: true,
      statusRefused: true,
      syncRefused: true,
      wrongUrlRefused: true,
      wrongOriginRefused: true,
      unknownItemRefused: true,
      valid: true,
    });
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

test("the popup opens the full extension app in a tab", async ({
  browserName: _browserName,
}, testInfo) => {
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    const manifest = JSON.parse(await readFile(join(builtExtensionPath, "manifest.json"), "utf8"));
    const popupUrl = new URL(manifest.action.default_popup, extensionUrl(extensionId)).href;
    await popup.goto(popupUrl);
    await expect(popup.locator("html")).toHaveCSS("width", "380px");
    await expect(popup.locator("html")).toHaveCSS("height", "600px");
    await popup.setViewportSize({ width: 380, height: 600 });
    await createVaultInPopup(popup, "Full tab vault");
    await expect(popup.getByRole("searchbox", { name: "Search items" })).toBeVisible();
    await popup.goto(popupUrl);
    await expect(popup).toHaveURL(/\/vault$/);
    await expect(popup.getByRole("button", { name: "Lock vault" })).toBeVisible();
    const syncStatus = popup.getByRole("link", { name: "Sync status: Only on this device" });
    await expect(syncStatus.getByText("Only on this device")).toBeInViewport({ ratio: 1 });
    const tabOpened = context.waitForEvent("page");
    await popup.getByRole("link", { name: "Open full app in a tab" }).click();
    const tab = await tabOpened;
    await expect(tab).toHaveURL(/\/vault$/);
    await expect(
      tab.getByRole("navigation", { name: "Main navigation" }).getByText("Tools", { exact: true })
    ).toBeVisible();
    await expect(tab.getByRole("link", { name: "Open full app in a tab" })).toHaveCount(0);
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
    await expect(page.getByRole("heading", { name: "Create master password" })).toBeVisible();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("the in-page menu matches and fills only after a choice, including under strict CSP", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120000);
  const fixtures = await startFixtureServer();
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Fill vault");
    await popup.getByRole("link", { name: "New login" }).click();
    await popup.getByLabel("Name", { exact: true }).fill("Fixture account");
    await popup.getByLabel("Username", { exact: true }).fill("fixture-user");
    await popup.getByLabel("Password", { exact: true }).fill("fixture-password");
    await popup.getByRole("button", { name: "Add website" }).click();
    await popup.getByLabel("Website 1", { exact: true }).fill(`${fixtures.origin}/csp-login`);
    await popup.getByLabel("Match rule 1").selectOption("exact");
    await popup.getByRole("button", { name: "Create item" }).click();
    await expect(popup.getByText("Fixture account", { exact: true }).first()).toBeVisible();

    const { page } = await openFixturePage(context, fixtures.origin, "/csp-login");
    const menu = page.locator("of-password-manager-fill");
    const password = page.getByLabel("Password", { exact: true });
    await expect(password).toHaveValue("");
    await menu.press("Enter", { timeout: 5000 });
    const cdp = await context.newCDPSession(page);
    const accessibleNames = async () =>
      (await cdp.send("Accessibility.getFullAXTree")).nodes.map((node) => node.name?.value);
    await expect.poll(accessibleNames).toContain("Fixture account — fixture-user");
    const worker = await backgroundWorker(context, extensionId);
    const badge = () =>
      worker.evaluate(async (url) => {
        const tab = (await chrome.tabs.query({})).find((entry) => entry.url === url);
        if (tab?.id === undefined) throw new Error("Fixture tab not found.");
        return chrome.action.getBadgeText({ tabId: tab?.id });
      }, page.url());
    await expect.poll(badge).toBe("1");
    // DevTools can inspect the closed shadow root; a page script cannot.
    const { root } = await cdp.send("DOM.getDocument");
    const { nodeId: hostId } = await cdp.send("DOM.querySelector", {
      nodeId: root.nodeId,
      selector: "of-password-manager-fill",
    });
    const { node: host } = await cdp.send("DOM.describeNode", {
      nodeId: hostId,
      depth: 1,
      pierce: true,
    });
    const shadow = host.shadowRoots?.[0];
    expect(shadow?.shadowRootType).toBe("closed");
    if (!shadow) throw new Error("Missing fill menu shadow root.");
    const { nodeIds } = await cdp.send("DOM.querySelectorAll", {
      nodeId: shadow.nodeId,
      selector: "button",
    });
    const choiceId = nodeIds[1];
    if (!choiceId) throw new Error("Missing credential choice.");
    const { object } = await cdp.send("DOM.resolveNode", { nodeId: choiceId });
    await cdp.send("Runtime.callFunctionOn", {
      objectId: object.objectId,
      functionDeclaration: "function () { this.click(); }",
    });
    await expect.poll(accessibleNames).toContain("Fixture account — fixture-user");
    await expect(password).toHaveValue("");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    await expect(page.getByLabel("Username", { exact: true })).toHaveValue("fixture-user");
    await expect(password).toHaveValue("fixture-password");
    await expect(page).toHaveURL(`${fixtures.origin}/csp-login`);
    await expect(page).not.toHaveTitle(/fixture-password/);
    await expect.poll(accessibleNames).toContain("Submit login");
    await page.locator("form").evaluate((form) => {
      form.setAttribute("action", "http://localhost:1/");
      form.addEventListener("submit", () => {
        form.setAttribute("data-submitted", "true");
      });
    });
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(`${fixtures.origin}/csp-login`);
    expect(await page.locator("form").getAttribute("data-submitted")).toBeNull();
    await page.locator("form").evaluate((form) => form.setAttribute("action", "/login"));
    const submission = page.waitForRequest(
      (request) => request.url() === `${fixtures.origin}/login` && request.method() === "POST"
    );
    await page.keyboard.press("Enter");
    await submission;
    await page.waitForURL(`${fixtures.origin}/login`);

    await page.evaluate(() => {
      const frame = document.createElement("iframe");
      frame.src = "/login?frame";
      document.body.append(frame);
    });
    const frame = page.frameLocator("iframe");
    await expect(frame.getByLabel("Password", { exact: true })).toBeVisible();
    await expect(frame.locator("of-password-manager-fill")).toHaveCount(0);

    await page.goto(`${fixtures.origin}/deferred-login`);
    await menu.press("Enter", { timeout: 5000 });
    await expect.poll(accessibleNames).toContain("No matching logins.");
    await expect.poll(badge).toBe("");
    await expect(page.getByLabel("Password", { exact: true })).toHaveValue("");

    await page.goto(`${fixtures.origin}/csp-login`);
    await menu.press("Enter", { timeout: 5000 });
    await expect.poll(accessibleNames).toContain("Fixture account — fixture-user");
    await expect.poll(badge).toBe("1");
    await popup.getByRole("button", { name: "Lock vault" }).click();
    await expect.poll(badge).toBe("");
    await expect.poll(accessibleNames).not.toContain("Fixture account — fixture-user");
    await menu.press("Enter", { timeout: 5000 });
    await expect.poll(accessibleNames).toContain("Unlock vault");
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("a trusted same-document submit saves only on confirmation and keeps update history", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120000);
  const fixtures = await startFixtureServer();
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  const username = "save-fixture-user";
  const original = "save-fixture-password";
  const changed = "changed-fixture-password";
  try {
    await createVaultInPopup(popup, "Save vault");
    await popup.getByRole("button", { name: "New folder" }).click();
    await popup.getByLabel("Folder name").fill("Fixture folder");
    await popup.getByRole("button", { name: "Save folder" }).click();
    await popup.getByRole("link", { name: "New login" }).click();
    await popup.getByLabel("Name", { exact: true }).fill("Unrelated vault item");
    await popup.getByLabel("Password", { exact: true }).fill("unrelated-fixture-password");
    await popup.getByRole("button", { name: "Create item" }).click();
    await expect(popup.getByText("Unrelated vault item", { exact: true }).first()).toBeVisible();

    const { page } = await openFixturePage(context, fixtures.origin, "/login");
    const cdp = await context.newCDPSession(page);
    const accessibleNames = async () =>
      (await cdp.send("Accessibility.getFullAXTree")).nodes.map((node) => node.name?.value);
    const form = page.locator("#login");
    const bar = page.locator("of-password-manager-save");
    const signIn = page.getByRole("button", { name: "Sign in", exact: true });
    await form.evaluate((element) => {
      element.addEventListener("submit", (event) => event.preventDefault());
      const other = document.createElement("form");
      other.method = "post";
      other.innerHTML =
        '<input name="password" type="password" value="unrelated-form-password"><button>Other submit</button>';
      other.addEventListener("submit", (event) => event.preventDefault());
      const trigger = document.createElement("button");
      trigger.textContent = "Scripted submit";
      trigger.addEventListener("click", () => (element as HTMLFormElement).requestSubmit());
      element.after(other, trigger);
    });
    await page.getByLabel("Username", { exact: true }).fill(username);
    await page.getByLabel("Password", { exact: true }).fill(original);
    await form.evaluate((element) =>
      element.dispatchEvent(new SubmitEvent("submit", { bubbles: true, cancelable: true }))
    );
    await page.getByRole("button", { name: "Other submit" }).click();
    await page.getByRole("button", { name: "Scripted submit" }).click();
    await signIn.evaluate((button) => button.setAttribute("formaction", "http://localhost:1/"));
    await signIn.click();
    await expect(bar).not.toBeAttached();
    await signIn.evaluate((button) => button.removeAttribute("formaction"));

    await signIn.click();
    await expect(bar).toBeVisible();
    expect(await bar.evaluate((host) => host.shadowRoot)).toBeNull();
    expect(await accessibleNames()).not.toContain("Unrelated vault item");
    await bar.press("Tab");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    await expect(bar).not.toBeAttached();

    await signIn.click();
    await expect(bar).toBeVisible();
    await page.evaluate(() => history.pushState(null, "", "?next"));
    await expect(bar).not.toBeAttached();
    await page.evaluate(() => history.back());
    await expect(page).toHaveURL(`${fixtures.origin}/login`);
    await expect(bar).not.toBeAttached();
    const empty = await openExtensionPage(context, extensionId);
    await expect(empty.page.getByText(username, { exact: true })).toHaveCount(0);
    await empty.page.close();

    await signIn.click();
    await expect(bar).toBeVisible();
    await bar.focus();
    await page.keyboard.press("ControlOrMeta+A");
    await page.keyboard.type("Saved fixture login");
    await page.keyboard.press("Tab");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    await expect.poll(accessibleNames).toContain("Login saved.");

    const unlocked = await openExtensionPage(context, extensionId);
    const vault = unlocked.page;
    await expect(vault.getByText("Saved fixture login", { exact: true }).first()).toBeVisible();
    await vault.getByRole("button", { name: "Lock vault" }).click();
    await unlockVaultInPopup(vault, "Save vault");
    await vault.getByText("Saved fixture login", { exact: true }).first().click();
    await expect(vault.getByText(username, { exact: true }).last()).toBeVisible();
    await expect(vault.locator("#move-destination option:checked")).toHaveText("Fixture folder");
    await vault.getByRole("button", { name: "Show Password", exact: true }).click();
    await expect(vault.getByText(original, { exact: true })).toBeVisible();

    await page.getByLabel("Password", { exact: true }).fill(changed);
    await signIn.click();
    await expect.poll(accessibleNames).toContain("Update login");
    await bar.press("Enter");
    await expect.poll(accessibleNames).toContain("Login updated.");
    const latest = await openExtensionPage(context, extensionId);
    await latest.page.getByText("Saved fixture login", { exact: true }).first().click();
    await latest.page.getByRole("button", { name: "Show Password", exact: true }).click();
    await expect(latest.page.getByText(changed, { exact: true })).toBeVisible();
    await latest.page.getByRole("button", { name: "Show History password 1" }).click();
    await expect(latest.page.getByText(original, { exact: true })).toBeVisible();

    await page.goto(`${fixtures.origin}/login`);
    await page.getByLabel("Username", { exact: true }).fill("navigation-fixture-user");
    await page.getByLabel("Password", { exact: true }).fill(original);
    await Promise.all([page.waitForNavigation(), signIn.click()]);
    await expect(bar).not.toBeAttached();
    expect(await page.content()).not.toContain("Unrelated vault item");
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("a save offer follows only a prompt same-origin form redirect", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120000);
  const login = await readFile(new URL("fixtures/login.html", import.meta.url), "utf8");
  const otherSite = await startFixtureServer();
  const server = createServer((request, response) => {
    const url = new URL(request.url ?? "/", "http://fixture.invalid");
    const mode = url.searchParams.get("mode");
    if (request.method === "POST") {
      request.resume();
      const destination =
        mode === "wrong-site"
          ? `${otherSite.origin}/login`
          : mode === "cross-and-back"
            ? `${origin.replace("127.0.0.1", "localhost")}/bounce`
            : "/signed-in";
      const redirect = () => response.writeHead(303, { location: destination }).end();
      if (mode === "stale") setTimeout(redirect, 5_500);
      else redirect();
    } else if (url.pathname === "/bounce") {
      response.writeHead(303, { location: `${origin}/signed-in` }).end();
    } else {
      response.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      response.end(login);
    }
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("Missing fixture port");
  const origin = `http://127.0.0.1:${address.port}`;
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Redirect vault");
    const { page } = await openFixturePage(context, origin, "/login");
    const bar = page.locator("of-password-manager-save");
    async function submit(mode: string, destination: string) {
      await page.goto(`${origin}/login?mode=${mode}`);
      await page.locator("#login").evaluate((form, mode) => {
        form.setAttribute("action", `/session?mode=${mode}`);
      }, mode);
      await page.getByLabel("Username", { exact: true }).fill(`${mode}-account`);
      await page.getByLabel("Password", { exact: true }).fill("redirect-fixture-password");
      await Promise.all([
        page.waitForURL(destination),
        page.getByRole("button", { name: "Sign in", exact: true }).click(),
      ]);
    }

    await submit("accepted", `${origin}/signed-in`);
    await expect(bar).toBeVisible();
    const vault = (await openExtensionPage(context, extensionId)).page;
    await expect(vault.getByText("accepted-account", { exact: true })).toHaveCount(0);
    await bar.focus();
    await page.keyboard.press("ControlOrMeta+A");
    await page.keyboard.type("Redirected login");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    await expect(vault.getByText("Redirected login", { exact: true }).first()).toBeVisible();

    await submit("wrong-site", `${otherSite.origin}/login`);
    await expect(bar).not.toBeAttached();
    await page.goto(`${origin}/signed-in`);
    await expect(bar).not.toBeAttached();
    await submit("cross-and-back", `${origin}/signed-in`);
    await expect(bar).not.toBeAttached();
    await submit("stale", `${origin}/signed-in`);
    await expect(bar).not.toBeAttached();
    await submit("navigate-away", `${origin}/signed-in`);
    await expect(bar).toBeVisible();
    await page.reload();
    await expect(bar).not.toBeAttached();
    await expect(vault.getByText("Redirected login", { exact: true }).first()).toBeVisible();
  } finally {
    await context.close();
    server.closeAllConnections();
    await Promise.all([
      new Promise<void>((resolve) => server.close(() => resolve())),
      otherSite.stop(),
    ]);
  }
});

test("popup suggests logins for the active site and only fills a matching URL", async ({
  browserName: _browserName,
}, testInfo) => {
  const fixtures = await startFixtureServer();
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Quick fill vault");
    await popup.getByRole("link", { name: "New login" }).click();
    await popup.getByLabel("Name", { exact: true }).fill("Quick fixture account");
    await popup.getByLabel("Username", { exact: true }).fill("quick-user");
    await popup.getByLabel("Password", { exact: true }).fill("quick-password");
    await popup.getByRole("button", { name: "Add website" }).click();
    await popup.getByLabel("Website 1", { exact: true }).fill(`${fixtures.origin}/login`);
    await popup.getByLabel("Match rule 1").selectOption("exact");
    await popup.getByRole("button", { name: "Create item" }).click();
    const manifest = JSON.parse(await readFile(join(builtExtensionPath, "manifest.json"), "utf8"));
    await popup.setViewportSize({ width: 380, height: 600 });
    await popup.goto(new URL(manifest.action.default_popup, extensionUrl(extensionId)).href);
    await popup.getByRole("searchbox", { name: "Search items" }).fill("QUICK-USER");
    const items = popup.getByRole("list", { name: "Items", exact: true });
    const fill = items.getByRole("button", { name: "Fill: Quick fixture account" });
    const suggestions = popup.getByRole("region", { name: "Autofill" });
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    for (const [name, value] of [
      ["username", "quick-user"],
      ["password", "quick-password"],
    ]) {
      const copy = items.getByRole("button", { name: `Copy ${name}: Quick fixture account` });
      await expect(copy).toBeInViewport({ ratio: 1 });
      await copy.press("Enter");
      await expect.poll(() => popup.evaluate(() => navigator.clipboard.readText())).toBe(value);
    }
    await expect(fill).toBeInViewport({ ratio: 1 });
    await expect(popup.getByText("quick-password")).toHaveCount(0);
    await expect(popup.getByRole("button", { name: "Close details" })).toHaveCount(0);
    const { page } = await openFixturePage(context, fixtures.origin, "/csp-login");
    await page.bringToFront();
    // Playwright's extension page stands in for the popup; the fixture tab stays active.
    await fill.click();
    await expect(popup.getByText("Login not filled.", { exact: true })).toBeVisible();
    await expect(suggestions).toHaveCount(0);
    await expect(page.getByLabel("Password", { exact: true })).toHaveValue("");
    await page.goto(`${fixtures.origin}/login`);
    await expect(page.locator("of-password-manager-fill")).toBeVisible();
    await expect(suggestions.getByText("quick-user", { exact: true })).toBeVisible();
    await expect(suggestions.getByText("quick-password", { exact: true })).toHaveCount(0);
    await expect(page.getByLabel("Password", { exact: true })).toHaveValue("");
    expect(
      await suggestions.evaluate((section) => {
        const list = document.querySelector('[aria-label="Items"]');
        return (
          !!list &&
          Boolean(section.compareDocumentPosition(list) & Node.DOCUMENT_POSITION_FOLLOWING)
        );
      })
    ).toBe(true);
    await suggestions.getByRole("button", { name: "Fill: Quick fixture account" }).click();
    await expect(page.getByLabel("Username", { exact: true })).toHaveValue("quick-user");
    await expect(page.getByLabel("Password", { exact: true })).toHaveValue("quick-password");

    // Site code can navigate while the extension dispatches the username input event.
    await page.getByLabel("Password", { exact: true }).clear();
    await page.getByLabel("Username", { exact: true }).evaluate((field) => {
      field.addEventListener(
        "input",
        () => {
          history.pushState(null, "", "/different");
          history.replaceState(null, "", "/login");
        },
        { once: true }
      );
    });
    await fill.click();
    await expect(popup.getByText("Login not filled.", { exact: true })).toBeVisible();
    await expect(page.getByLabel("Password", { exact: true })).toHaveValue("");
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("the worker locks at the inactivity deadline and the fill menu asks to unlock", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(100_000);
  const fixtures = await startFixtureServer();
  const { context, popup } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Timed vault");
    const { page } = await openFixturePage(context, fixtures.origin, "/login");
    await expect(page.locator("of-password-manager-fill")).toBeVisible();
    const cdp = await context.newCDPSession(page);
    const version = await cdp.send("Browser.getVersion");
    console.log(`Extension lock acceptance: ${version.product}`);
    await popup.getByRole("link", { name: "Settings", exact: true }).click();
    await popup.getByRole("link", { name: "Security", exact: true }).click();
    await popup.getByLabel("Lock after inactivity").selectOption("1");
    await popup.getByRole("button", { name: "Save lock settings" }).click();
    await expect(popup.getByText("Lock settings saved.")).toBeVisible();
    // Passive status requests prevent idle eviction in this test only; they must not extend the deadline.
    const status = () =>
      popup.evaluate(async () => {
        const result = await chrome.runtime.sendMessage({ type: "session:status" });
        return (result as { unlocked: object | null }).unlocked !== null;
      });
    expect(await status()).toBe(true);
    const started = Date.now();
    await expect.poll(status, { intervals: [10_000], timeout: 72_000 }).toBe(false);
    console.log(`Timed lock observed after ${Date.now() - started} ms (10 s polling)`);
    await expect(popup.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
    await page.bringToFront();
    await page.locator("of-password-manager-fill").press("Enter");
    await expect
      .poll(async () =>
        (await cdp.send("Accessibility.getFullAXTree")).nodes.map((node) => node.name?.value)
      )
      .toContain("Unlock vault");
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

async function stopWorker(workers: Page, extensionId: string) {
  await workers.goto("chrome://serviceworker-internals/");
  await expect(
    workers.getByText(`chrome-extension://${extensionId}/background.js`, { exact: true })
  ).toBeVisible();
  await workers.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(workers.getByRole("button", { name: "Start", exact: true })).toBeVisible();
}

test("a profile resumes before a vault is selected and switches vaults without a password", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(120_000);
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await setUpMasterPassword(popup);
    await popup.close();
    const workers = await context.newPage();
    await stopWorker(workers, extensionId);
    const { page: reopened } = await openExtensionPage(context, extensionId);
    await expect(reopened.getByRole("button", { name: "Create new vault" })).toBeVisible();
    await expect(reopened.getByLabel("Master password", { exact: true })).toHaveCount(0);

    const result = await reopened.evaluate(async () => {
      type Status = Extract<ExtensionResponse, { type: "session:status" }>;
      type Activation = Status & { unlocked: NonNullable<Status["unlocked"]> };
      const status = async () =>
        (await chrome.runtime.sendMessage({ type: "session:status" })) as Status;
      const getDeadline = async () =>
        (await chrome.alarms.getAll()).find(({ name }) => name === "vault-inactivity")
          ?.scheduledTime;
      const initial = await status();
      const initialDeadline = await getDeadline();
      const first = (await chrome.runtime.sendMessage({
        type: "vault:create",
        name: "First",
      })) as Activation;
      const second = (await chrome.runtime.sendMessage({
        type: "vault:create",
        name: "Second",
      })) as Activation;
      const selected = (await chrome.runtime.sendMessage({
        type: "vault:select",
        vaultId: first.unlocked.id,
      })) as Activation;
      const current = await status();
      return {
        initial,
        first,
        second,
        selected,
        current,
        initialDeadline,
        finalDeadline: await getDeadline(),
      };
    });
    expect(result.initial).toMatchObject({ profileUnlocked: true, unlocked: null });
    expect(result.second.unlocked.label).toBe("Second");
    expect(result.selected.unlocked.label).toBe("First");
    expect(result.initial.unlockId).toEqual(expect.any(String));
    expect(result.current.unlockId).toBe(result.initial.unlockId);
    expect(result.initialDeadline).toEqual(expect.any(Number));
    expect(result.finalDeadline).toBe(result.initialDeadline);
    expect(result.current.generation).not.toBe(result.first.generation);
    expect(
      await readBoundSnapshot(reopened, {
        generation: result.first.generation,
        vaultId: result.first.unlocked.id,
      })
    ).toEqual({ ok: false, error: "Vault session changed." });
    const worker = await backgroundWorker(context, extensionId);
    await worker.evaluate(() =>
      chrome.runtime.sendMessage({ type: "session:changed" }).catch(() => {})
    );
    expect(await sessionBinding(reopened)).toEqual({
      generation: result.selected.generation,
      vaultId: result.selected.unlocked.id,
    });
    expect(
      await readBoundSnapshot(reopened, {
        generation: result.second.generation,
        vaultId: result.second.unlocked.id,
      })
    ).toEqual({ ok: false, error: "Vault session changed." });
  } finally {
    await context.close();
  }
});

function readBoundSnapshot(popup: Page, binding: { generation: string; vaultId: string }) {
  return popup.evaluate(
    (binding) => chrome.runtime.sendMessage({ type: "vault:snapshot", binding }),
    binding
  );
}

test("browser-session unlock survives popup closure and real worker stop", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(75_000);
  const profile = testInfo.outputPath("profile");
  const { context, popup, extensionId } = await launchExtension(profile);
  try {
    await createVaultInPopup(popup, "Eviction vault");
    await popup.getByRole("link", { name: "New login" }).click();
    await popup.getByLabel("Name", { exact: true }).fill("Resume account");
    await popup.getByLabel("Password", { exact: true }).fill("resume-test-secret");
    await popup.getByRole("button", { name: "Create item" }).click();
    await expect(popup.getByText("Resume account", { exact: true }).first()).toBeVisible();
    const stale = await sessionBinding(popup);
    await popup.getByRole("link", { name: "Settings", exact: true }).click();
    await popup.getByRole("link", { name: "Security", exact: true }).click();
    await popup.getByLabel("Lock after inactivity").selectOption("0");
    await popup.getByRole("button", { name: "Save lock settings" }).click();
    await expect(popup.getByText("Lock settings saved.")).toBeVisible();
    const worker = await backgroundWorker(context, extensionId);
    expect(await worker.evaluate(() => chrome.alarms.getAll())).toEqual([]);
    const { page: openTab } = await openExtensionPage(context, extensionId);
    await expect(openTab).toHaveURL(/\/vault$/);
    await popup.close();
    const workers = await context.newPage();
    await stopWorker(workers, extensionId);
    const { page: reopened } = await openExtensionPage(context, extensionId);
    await expect(reopened).toHaveURL(/\/vault$/);
    const resumed = await sessionBinding(reopened);
    expect(resumed.generation).not.toBe(stale.generation);
    await expect(openTab).toHaveURL(/\/vault$/);
    await expect(openTab.getByText("Resume account", { exact: true }).first()).toBeVisible();
    expect(await readBoundSnapshot(reopened, resumed)).toMatchObject({
      items: [{ name: "Resume account", secret: "resume-test-secret" }],
    });
    expect(await readBoundSnapshot(reopened, stale)).toEqual({
      ok: false,
      error: "Vault session changed.",
    });
    await openTab.getByRole("button", { name: "New item", exact: true }).click();
    await openTab.getByRole("menuitem", { name: "New secure note" }).click();
    await openTab.getByLabel("Name", { exact: true }).fill("Saved after worker restart");
    await openTab.getByRole("button", { name: "Create item" }).click();
    await expect(
      openTab.getByText("Saved after worker restart", { exact: true }).first()
    ).toBeVisible();
    await expect(
      reopened.getByText("Saved after worker restart", { exact: true }).first()
    ).toBeVisible();
    await reopened.getByRole("button", { name: "Lock vault" }).click();
    await expect(reopened.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
    await reopened.close();
    await stopWorker(workers, extensionId);
    const { page: locked } = await openExtensionPage(context, extensionId);
    await expect(locked.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
    const restartedWorker = await backgroundWorker(context, extensionId);
    await restartedWorker.evaluate(() =>
      chrome.runtime.sendMessage({ type: "session:changed" }).catch(() => {})
    );
    await locked.evaluate(() => window.dispatchEvent(new Event("pageshow")));
    await expect(locked.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
    await expect(locked.getByText("Saved after worker restart", { exact: true })).toHaveCount(0);
    expect(await readBoundSnapshot(locked, resumed)).toMatchObject({ ok: false });
    // Close the whole browser with a live unlock, not after a manual lock.
    await unlockVaultInPopup(locked, "Eviction vault");
  } finally {
    await context.close();
  }
  const restarted = await launchExtension(profile);
  try {
    await expect(
      restarted.popup.getByRole("heading", { name: "Unlock Password Manager" })
    ).toBeVisible();
    await unlockVaultInPopup(restarted.popup, "Eviction vault");
  } finally {
    await restarted.context.close();
  }
});

test("timed unlock resumes before the deadline but expires with the worker stopped", async ({
  browserName: _browserName,
}, testInfo) => {
  test.setTimeout(100_000);
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Timed restart vault");
    await popup.getByRole("link", { name: "Settings", exact: true }).click();
    await popup.getByRole("link", { name: "Security", exact: true }).click();
    await popup.getByLabel("Lock after inactivity").selectOption("1");
    await popup.getByRole("button", { name: "Save lock settings" }).click();
    await expect(popup.getByText("Lock settings saved.")).toBeVisible();
    const workers = await context.newPage();
    await stopWorker(workers, extensionId);
    const resumed = await sessionBinding(popup);
    expect(await readBoundSnapshot(popup, resumed)).toMatchObject({ type: "vault:snapshot" });
    const worker = await backgroundWorker(context, extensionId);
    // Suppress the wakeup so the first request must enforce the saved deadline itself.
    await worker.evaluate(async () => {
      for (const { name } of await chrome.alarms.getAll()) await chrome.alarms.clear(name);
    });
    await stopWorker(workers, extensionId);
    await new Promise((resolve) => setTimeout(resolve, 61_000));
    await expect(workers.getByRole("button", { name: "Start", exact: true })).toBeVisible();
    expect(await readBoundSnapshot(popup, resumed)).toMatchObject({ ok: false });
    await popup.goto(extensionUrl(extensionId));
    await expect(popup.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
  } finally {
    await context.close();
  }
});

test("the new-password offer generates only on choice and saves only on confirmation", async ({
  browserName: _browserName,
}, testInfo) => {
  const fixtures = await startFixtureServer();
  const { context, popup, extensionId } = await launchExtension(testInfo.outputPath("profile"));
  try {
    await createVaultInPopup(popup, "Signup vault");
    const { page } = await openFixturePage(context, fixtures.origin, "/csp-login");
    const password = page.getByLabel("Password", { exact: true });
    const offer = page.locator("of-password-manager-generator");
    await expect(page.locator("of-password-manager-fill")).toBeVisible();
    await expect(offer).toHaveCount(0);
    await password.evaluate((field) => {
      field.setAttribute("autocomplete", "new-password");
      const { form } = field as HTMLInputElement;
      form?.addEventListener("submit", (event) => event.preventDefault());
    });
    await expect(offer).toBeVisible();
    await expect(page.locator("of-password-manager-fill")).toHaveCount(0);
    await expect(password).toHaveValue("");
    await page.getByLabel("Username", { exact: true }).evaluate((field) => {
      field.setAttribute("autocomplete", "username");
    });
    await offer.press("Enter");
    await expect(password).toHaveValue(/^.{20}$/);
    const generated = await password.inputValue();
    await expect(page.getByLabel("Username", { exact: true })).toHaveValue("");
    await page.getByLabel("Username", { exact: true }).fill("signup-fixture-user");
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    const bar = page.locator("of-password-manager-save");
    await expect(bar).toBeVisible();
    const { page: vault } = await openExtensionPage(context, extensionId);
    await expect(vault.getByRole("link", { name: "New login" })).toBeVisible();
    await expect(vault.getByText("127.0.0.1", { exact: true })).toHaveCount(0);
    await page.bringToFront();
    await bar.focus();
    await page.keyboard.press("Tab");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    const cdp = await context.newCDPSession(page);
    await expect
      .poll(async () =>
        (await cdp.send("Accessibility.getFullAXTree")).nodes.map((node) => node.name?.value)
      )
      .toContain("Login saved.");
    const { page: saved } = await openExtensionPage(context, extensionId);
    await saved.getByText("127.0.0.1", { exact: true }).first().click();
    await saved.getByRole("button", { name: "Show Password", exact: true }).click();
    await expect(saved.getByText(generated, { exact: true })).toBeVisible();
  } finally {
    await context.close();
    await fixtures.stop();
  }
});

test("generator actions fill the selected field at the chosen length", async ({
  browserName: _browserName,
}, testInfo) => {
  // Headless Chromium does not expose the native menu. Capture only the browser
  // event delivery; the installed worker, tab messaging and page writes are real.
  const { extensionPath, extensionId } = await prepareModifiedExtension(
    testInfo,
    {
      backgroundWorkerFile: "event-worker.js",
      backgroundWorkerModule: true,
    },
    {
      "event-worker.js": `import './capture-events.js'; import './background.js';`,
      "capture-events.js": `
      for (const [name, event] of Object.entries({ menu: chrome.contextMenus.onClicked, command: chrome.commands.onCommand })) {
        const add = event.addListener.bind(event);
        event.addListener = listener => { add(listener); globalThis[name] = listener; };
      }
      chrome.contextMenus.create = new Proxy(chrome.contextMenus.create, {
        apply(fn, receiver, args) { globalThis.menuEntry = args[0]; return Reflect.apply(fn, receiver, args); }
      });`,
    }
  );
  const fixtures = await startFixtureServer();
  const { context, popup } = await launchExtension(testInfo.outputPath("profile"), {
    extensionPath,
  });
  try {
    await createVaultInPopup(popup, "Generator vault");
    await popup
      .getByRole("navigation", { name: "Main navigation" })
      .getByText("Tools", { exact: true })
      .click();
    await popup.getByRole("link", { name: "Password generator", exact: true }).click();
    await popup.getByLabel("Length", { exact: true }).fill("27");
    await popup.getByRole("button", { name: "Use this length for browser fill" }).click();
    await expect(popup.getByText("Browser fill length saved.")).toBeVisible();
    await popup.getByRole("complementary").getByRole("button", { name: "Lock vault" }).click();
    await expect(popup.getByRole("heading", { name: "Unlock Password Manager" })).toBeVisible();
    const { page } = await openFixturePage(context, fixtures.origin, "/login");
    await expect(page.locator("of-password-manager-fill")).toBeVisible();
    const password = page.getByLabel("Password", { exact: true });
    const username = page.getByLabel("Username", { exact: true });
    await password.click();
    await password.click({ button: "right" });
    await page.keyboard.press("Escape");
    // The context action must use the right-click target, not the focused input.
    await username.focus();
    const worker = await backgroundWorker(context, extensionId);
    await worker.evaluate(async (url) => {
      const tab = (await chrome.tabs.query({})).find((entry) => entry.url === url);
      const probe = globalThis as unknown as {
        menuEntry: { id: string; title: string };
        menu: (info: object, tab: object) => void;
        command: (command: string, tab: object) => void;
      };
      if (!tab || probe.menuEntry.title !== "Generate password")
        throw new Error("Menu not registered.");
      probe.menu({ menuItemId: probe.menuEntry.id, pageUrl: url, frameId: 0, editable: true }, tab);
    }, page.url());
    await expect(password).toHaveValue(/^.{27}$/);
    await expect(username).toHaveValue("");
    await password.focus();
    await password.fill("");
    const command = (id: string) =>
      worker.evaluate(
        async ({ url, id }) => {
          const tab = (await chrome.tabs.query({})).find((entry) => entry.url === url);
          const { command } = globalThis as unknown as {
            command: (id: string, tab: object) => void;
          };
          if (!tab) throw new Error("Fixture tab not found.");
          command(id, tab);
        },
        { url: page.url(), id }
      );
    await command("generate-password");
    await expect(password).toHaveValue(/^.{27}$/);
    await command("fill-menu");
    const cdp = await context.newCDPSession(page);
    await expect
      .poll(async () =>
        (await cdp.send("Accessibility.getFullAXTree")).nodes.map((node) => node.name?.value)
      )
      .toContain("Unlock vault");
  } finally {
    await context.close();
    await fixtures.stop();
  }
});
