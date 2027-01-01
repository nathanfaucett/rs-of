import { expect, type Page } from "@playwright/test";

export async function retryFailedCallback(page: Page, app: "logger" | "password-manager") {
  await page.addInitScript(
    (key) => localStorage.setItem(key, "https://server.test"),
    `${app}.node-origin`
  );
  let requests = 0;
  const initial = Promise.withResolvers<void>();
  const pending = Promise.withResolvers<void>();
  await page.route("**/setup/node", async (route) => {
    if (++requests === 1) {
      await initial.promise;
      return route.abort();
    }
    await pending.promise;
    return route.fulfill({ json: { state: "awaiting_choice" } });
  });
  await page.goto("/callback?error=access_denied");
  const status = page.getByRole("status");
  await expect(status.filter({ hasText: "Completing sign-in" })).toBeVisible();
  const skip = page.getByRole("link", { name: /Skip to/ });
  await expect(skip).toHaveCount(1);
  await skip.press("Enter");
  await expect(page.getByRole("main")).toBeFocused();
  initial.resolve();
  const alert = page.getByRole("alert").filter({ hasText: "Could not complete sign-in" });
  await expect(alert).toBeVisible({ timeout: 15000 });
  const retry = page.getByRole("button", { name: "Try again" });
  await retry.click();
  await expect(status.filter({ hasText: "Opening sign-in" })).toBeVisible();
  await expect(retry).toBeDisabled();
  pending.resolve();
  await expect(alert).toContainText(/Finish (Node|server) setup/);
  await expect(retry).toBeEnabled();
  expect(requests).toBe(2);
}
