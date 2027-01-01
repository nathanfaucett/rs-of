import { expect, type Page } from "@playwright/test";

const server = "https://server.test";

/** Checks Settings without a server, then saves one, loses it, retries, signs in, and removes it. */
export async function checkSettingsWithoutServer(page: Page) {
  const requests: URL[] = [];
  page.on("request", (request) => requests.push(new URL(request.url())));
  let answers = false as boolean;
  await page.route(`${server}/**`, (route) => {
    const { pathname } = new URL(route.request().url());
    if (!answers) return route.abort();
    if (pathname === "/setup/node") {
      return route.fulfill({
        json: { state: "ready", idp: `${server}/idp`, storage: `${server}/storage` },
      });
    }
    return route.fulfill({ status: pathname.endsWith("/health") ? 200 : 404 });
  });

  const url = page.getByLabel("Sync Server URL", { exact: true });
  const save = page.getByRole("button", { name: "Save Sync Server URL" });
  const signIn = page.getByRole("button", { name: "Sign in to sync" });
  const disconnected = page.getByText("Not connected", { exact: true });
  const unreachable = page.getByText("Check the URL in Advanced server settings.", {
    exact: false,
  });
  const problem = page.getByText(
    /server at|(Node|Server) unreachable|sign-in or sync is not available/
  );

  await page.goto("/settings");
  await expect(disconnected).toBeVisible();
  await expect(url).toBeVisible();
  await expect(url).toHaveValue("");
  await expect(signIn).toBeDisabled();
  await page.waitForLoadState("networkidle");
  const app = new URL(page.url()).origin;
  expect(requests.length).toBeGreaterThan(0);
  expect(
    requests.filter(
      ({ protocol, origin, pathname }) =>
        protocol.startsWith("http") && (origin !== app || pathname.includes("/setup/"))
    )
  ).toEqual([]);
  await expect(unreachable).toHaveCount(0);
  await expect(problem).toHaveCount(0);
  await expect(page.getByRole("alert")).toHaveCount(0);
  expect(await page.locator("body").innerHTML()).not.toContain("localhost");

  await url.fill(server);
  await save.click();
  await expect(url).toBeFocused();
  await expect(url).toHaveAttribute("aria-invalid", "true");
  await expect(disconnected).toBeVisible();

  answers = true;
  await save.click();
  await expect(page.getByText("Sync Server URL saved.")).toBeVisible();
  await expect(disconnected).toHaveCount(0);
  await expect(signIn).toBeEnabled();

  answers = false;
  await page.reload();
  await expect(unreachable).toBeVisible();
  await expect(disconnected).toHaveCount(0);
  await expect(signIn).toBeDisabled();
  const retry = page.getByRole("button", { name: "Try again", exact: true });
  await retry.click();
  await expect(retry).toBeEnabled();
  await expect(unreachable).toBeVisible();
  answers = true;
  await retry.click();
  await expect(unreachable).toHaveCount(0);
  await expect(problem).toHaveCount(0);
  await expect(signIn).toBeEnabled();
  await expect(signIn).toBeFocused();

  const identity = page.waitForRequest(
    (request) =>
      request.url().startsWith(`${server}/idp/`) && !request.url().endsWith("/idp/health")
  );
  await signIn.click();
  await identity;
  await expect(signIn).toBeEnabled();

  await page.getByRole("button", { name: "Remove saved server" }).click();
  await expect(disconnected).toBeVisible();
  await expect(url).toHaveValue("");
  await expect(url).toBeFocused();
  await expect(problem).toHaveCount(0);
  await expect(unreachable).toHaveCount(0);
}
