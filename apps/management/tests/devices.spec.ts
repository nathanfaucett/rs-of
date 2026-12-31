import { expect, type Page, test } from "@playwright/test";

const everything = { applications: [], users: [] };
const own = {
  id: "0198c0de-0000-7000-8000-000000000001",
  publicKey: "a".repeat(64),
  name: "My Node",
  rule: everything,
  servicesNode: true,
};
const invitationId = "0198c0de-0000-7000-8000-000000000002";
const joiningKey = "b".repeat(64);
const application = { id: "0198c0de-0000-7000-8000-000000000003", name: "Notes", uri: "notes" };

/** Serves the Device API contract from memory and records each write. */
async function serveDevices(page: Page, issuer: string) {
  const state = {
    devices: [own] as (typeof own)[],
    invitations: [] as object[],
    writes: [] as [string, string, unknown][],
  };
  await page.addInitScript((authority) => {
    localStorage.setItem(
      `oidc.token:${authority}:response`,
      JSON.stringify({
        access_token: "session",
        token_type: "Bearer",
        access_token_expires_at: Date.now() + 3_600_000,
      })
    );
  }, issuer);
  await page.route("**/idp/**", (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname.endsWith("/.well-known/openid-configuration"))
      return route.fulfill({ json: { issuer, token_endpoint: `${issuer}/oauth2/token` } });
    if (pathname.endsWith("/oauth2/token"))
      return route.fulfill({
        json: {
          access_token: "device",
          token_type: "Bearer",
          expires_in: 3600,
          issued_token_type: "urn:ietf:params:oauth:token-type:access_token",
        },
      });
    if (pathname.endsWith("/userinfo")) return route.fulfill({ json: { sub: "administrator" } });
    if (pathname.endsWith("/applications")) return route.fulfill({ json: [application] });
    if (pathname.endsWith("/users")) return route.fulfill({ json: [] });
    return route.fulfill({ status: 404, json: { error: "not_found" } });
  });
  await page.route("**/device/devices**", (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname.replace("/device/devices", "");
    const method = request.method();
    if (method === "GET")
      return route.fulfill({ json: { devices: state.devices, invitations: state.invitations } });
    const body = request.postDataJSON();
    state.writes.push([method, path, body]);
    const expiresAt = Math.floor(Date.now() / 1000) + 600;
    if (method === "POST" && path === "") {
      state.invitations = [{ id: invitationId, expiresAt }];
      return route.fulfill({
        
        json: { id: invitationId, invitation: "invitation-code", expiresAt },
      });
    }
    if (path.endsWith("/confirm")) {
      state.invitations = [];
      state.devices = [
        own,
        {
          id: invitationId,
          publicKey: joiningKey,
          name: "Office",
          rule: body.rule,
          servicesNode: false,
        },
      ];
    } else if (method === "DELETE") state.devices = [own];
    return route.fulfill({ status: 204 });
  });
  return state;
}

test("an administrator invites, confirms and removes a Node", async ({ page, baseURL }) => {
  const state = await serveDevices(page, `${baseURL}/idp`);
  await page.goto("/devices");
  const ownRow = page.getByRole("row", { name: /My Node/ });
  await expect(ownRow.getByRole("button", { name: "Rename" })).toBeVisible();
  await expect(ownRow.getByRole("button", { name: "Remove device" })).toHaveCount(0);
  await expect(ownRow.getByRole("button", { name: "Set rule" })).toHaveCount(0);

  await page.getByRole("button", { name: "Add a device" }).click();
  await expect(page.getByText("data-node join DIRECTORY invitation-code NAME")).toBeVisible();
  state.invitations = [
    {
      ...state.invitations[0],
      request: { publicKey: joiningKey, name: "Office" },
    },
  ];
  await page.getByRole("button", { name: "Confirm device" }).click();
  const dialog = page.getByRole("dialog", { name: "Confirm device" });
  await expect(dialog.getByText(joiningKey)).toBeVisible();
  await dialog.getByLabel("What this device gets").selectOption("limited");
  await dialog.getByRole("button", { name: "Confirm device" }).click();
  await expect(dialog.getByText("Choose at least one Application or User.")).toBeVisible();
  await dialog.getByRole("checkbox", { name: "Notes" }).click();
  await dialog.getByRole("button", { name: "Confirm device" }).click();

  const officeRow = page.getByRole("row", { name: /Office/ });
  await expect(officeRow).toContainText("Limited (Applications: 1)");
  await officeRow.getByRole("button", { name: "Remove device" }).click();
  await page
    .getByRole("alertdialog")
    .or(page.getByRole("dialog"))
    .getByRole("button", { name: "Remove device" })
    .click();
  await expect(officeRow).toHaveCount(0);
  expect(state.writes).toEqual([
    ["POST", "", null],
    [
      "POST",
      `/${invitationId}/confirm`,
      { publicKey: joiningKey, rule: { applications: [application.id], users: [] } },
    ],
    ["DELETE", `/${invitationId}`, null],
  ]);
});
