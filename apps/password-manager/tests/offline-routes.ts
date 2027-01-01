import { type BrowserContext, expect, type Page } from "@playwright/test";

const locked = "Create master password";
/** Every app route and the heading that a new profile shows there. Vault pages return to setup. */
const routes: [path: string, heading: string][] = [
  ["/", locked],
  ["/index.html", locked],
  ["/vault", locked],
  ["/vault/new", locked],
  ["/trash", locked],
  ["/tools/import", locked],
  ["/tools/export", locked],
  ["/tools/generate", "Password generator"],
  ["/settings", "Settings"],
  ["/settings/security", "Automatic lock"],
  ["/settings/sharing", "Share a vault"],
];

async function expectShell(open: () => ReturnType<Page["goto"]>) {
  const response = await open();
  expect(response?.fromServiceWorker()).toBe(true);
  expect(response?.status()).toBe(200);
}

/** A locked vault page returns to setup, so put its address back before the reload. */
async function reloadAt(page: Page, url: string) {
  await page.evaluate((address) => history.replaceState(history.state, "", address), url);
  return page.reload();
}

export async function checkOfflineRoutes(page: Page, context: BrowserContext, base = "") {
  await page.goto(`${base}/`);
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await context.setOffline(true);
  for (const [path, name] of routes) {
    const heading = page.getByRole("heading", { name, exact: true });
    await expectShell(() => page.goto(`${base}${path}`));
    await expect(heading).toBeVisible();
    await expectShell(() => reloadAt(page, `${base}${path}`));
    await expect(heading).toBeVisible();
  }
  // These pages need an item or a sign-in response, so only the app itself must open.
  for (const path of ["/vault/edit/missing", "/callback"]) {
    await expectShell(() => page.goto(`${base}${path}`));
    await expect(page.getByRole("heading").first()).toBeVisible();
    await expectShell(() => page.reload());
    await expect(page.getByRole("heading").first()).toBeVisible();
  }
}

/** The network stays on: the worker must not repair its cache from the current deployment. */
export async function checkDamagedShell(page: Page, base = "") {
  await page.goto(`${base}/`);
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
  await page.evaluate(async (shell) => {
    for (const name of await caches.keys()) await (await caches.open(name)).delete(shell);
  }, `${base}/`);
  for (const path of ["/", "/settings"]) {
    const response = await page.goto(`${base}${path}`);
    expect(response?.status()).toBe(503);
    await expect(page.getByText(/^Offline assets are missing\. Connect and retry/)).toBeVisible();
  }
}
