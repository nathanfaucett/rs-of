import { type BrowserContext, expect, type Page } from "@playwright/test";

export async function checkLoggerOfflineRoutes(page: Page, context: BrowserContext, base = "") {
  await page.goto(`${base}/`);
  await expect(page.getByText("Ready for offline use", { exact: true })).toBeVisible();

  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);

  // Clear only the HTTP cache. The service worker and its Cache Storage remain active.
  const session = await context.newCDPSession(page);
  await session.send("Network.clearBrowserCache");
  await session.detach();
  await context.setOffline(true);

  expect((await page.reload())?.fromServiceWorker()).toBe(true);
  await expect(page.getByRole("heading", { name: "Your Logs", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "New Log" }).click();
  await page.getByRole("button", { name: "Diary" }).click();
  await expect(page.getByRole("heading", { name: "Diary", exact: true })).toBeVisible();
  const log = new URL(page.url()).pathname.slice(base.length);

  const routes: [path: string, heading: string][] = [
    ["/", "Your Logs"],
    ["/settings", "Settings"],
    [log, "Diary"],
    [`${log}/settings`, "Log Settings"],
    ["/callback", "Sign in"],
  ];
  for (const [path, name] of routes) {
    const heading = page.getByRole("heading", { name, exact: true });
    const opened = await page.goto(`${base}${path}`);
    expect(opened?.fromServiceWorker()).toBe(true);
    await expect(heading).toBeVisible();
    const reloaded = await page.reload();
    expect(reloaded?.fromServiceWorker()).toBe(true);
    await expect(heading).toBeVisible();
  }
}
