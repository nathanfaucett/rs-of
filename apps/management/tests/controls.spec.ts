import { expect, test } from "@playwright/test";

test.use({ hasTouch: true, colorScheme: "dark", viewport: { width: 375, height: 340 } });

test("sign-in errors and settings remain reachable on a short screen", async ({
  page,
  baseURL,
}) => {
  const issuer = `${baseURL}/idp`;
  await page.route("**/.well-known/openid-configuration", (route) =>
    route.fulfill({ json: { issuer, token_endpoint: `${issuer}/oauth2/token` } })
  );
  await page.goto("/signin");
  const skip = page.getByRole("link", { name: /Skip to/ });
  await expect(skip).toHaveCount(1);
  await skip.press("Enter");
  await expect(page.getByRole("main")).toBeFocused();
  await page.getByRole("button", { name: "Sign in" }).tap();
  const username = page.getByRole("textbox").first();
  await expect(username).toBeFocused();
  await expect(username).toHaveAccessibleDescription("Enter your username.");
  const settings = page.getByRole("button", { name: "Settings" });
  await settings.tap();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeInViewport({ ratio: 1 });
  const save = dialog.locator('button[type="submit"]');
  await save.scrollIntoViewIfNeeded();
  await expect(save).toBeInViewport();
  await dialog.getByRole("button", { name: "Close" }).tap();
  await expect(settings).toBeFocused();
});
