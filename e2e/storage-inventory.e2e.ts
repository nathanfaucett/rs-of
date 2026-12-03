import { expect, test } from "@playwright/test";
import { appURL, backendURL } from "./backend.mjs";
import { json, passwordSession, signIn, storageClient } from "./session";

test("Storage inventory works from Application and User details", async ({ page, request }) => {
  const clientId = "01a22309-c40d-7a69-be00-aafa0eda997c";
  const frontend = await passwordSession(request);
  const admin = await json<{ sub: string }>(
    await request.get(`${backendURL}/idp/userinfo`, {
      headers: { Authorization: `Bearer ${frontend.access_token}` },
    })
  );
  const storage = storageClient(clientId, frontend.access_token);
  const database = await storage.createDatabase("Inventory SQL");
  const filesystem = await storage.createFileSystem("Inventory filesystem");

  const policyScope = "management.policy.administer";
  const login = await json<{ access_token: string }>(
    await request.post(`${backendURL}/idp/oauth2/token`, {
      form: {
        grant_type: "password",
        client_id: "01a22309-c40d-7a69-be00-aafa0eda997c",
        username: "admin@local.test",
        password: "password",
        scope: `openid ${policyScope}`,
        resource: "idp-management",
      },
    })
  );
  const exchange = async (resource: string) => {
    const token = await json<{ access_token: string }>(
      await request.post(`${backendURL}/idp/oauth2/token`, {
        form: {
          grant_type: "urn:ietf:params:oauth:grant-type:token-exchange",
          subject_token: login.access_token,
          subject_token_type: "urn:ietf:params:oauth:token-type:access_token",
          resource,
        },
      })
    );
    return { Authorization: `Bearer ${token.access_token}` };
  };
  const idp = await exchange(`${backendURL}/idp`);
  const management = await exchange("idp-management");
  const applications = await json<{ id: string; uri: string }[]>(
    await request.get(`${backendURL}/idp/applications?offset=0&limit=100`, {
      headers: idp,
    })
  );
  const managementApplication = applications.find(
    (application) => application.uri === "of:management"
  );
  if (!managementApplication) throw new Error("Management Application is missing");
  const managementApplicationId = managementApplication.id;
  const roles = await json<{ id: string; name: string }[]>(
    await request.get(
      `${backendURL}/management/applications/${managementApplicationId}/roles?offset=0&limit=100`,
      { headers: management }
    )
  );
  const adminRole = roles.find((role) => role.name === "admin");
  if (!adminRole) throw new Error("Management admin Role is missing");
  const permissions = await json<{ id: string; name: string }[]>(
    await request.get(
      `${backendURL}/management/applications/${managementApplicationId}/roles/${adminRole.id}/permissions`,
      { headers: management }
    )
  );
  const inventoryPermission = permissions.find(
    (permission) => permission.name === "storage.catalog.read"
  );
  if (!inventoryPermission) throw new Error("Storage inventory permission is missing");
  const revoked = await request.delete(
    `${backendURL}/management/applications/${managementApplication.id}/roles/${adminRole.id}/permissions/${inventoryPermission.id}`,
    { headers: management }
  );
  expect(revoked.status()).toBe(200);
  const inventoryResponse = () =>
    page.waitForResponse(
      (response) =>
        response.url().includes("/storage/catalog/resources?") &&
        response.request().method() === "GET"
    );

  await page.goto(`${appURL}/applications`);
  await signIn(page);
  await expect(page.getByRole("heading", { name: "Applications" })).toBeVisible();
  const applicationLink = page.getByRole("link", {
    name: "Management",
    exact: true,
  });
  await expect(applicationLink).toBeVisible();
  const applicationInventory = inventoryResponse();
  await applicationLink.click();
  await expect(page.getByRole("combobox", { name: "Storage Application" })).toBeVisible();
  expect((await applicationInventory).status()).toBe(403);
  const upgradeResponse = page.waitForResponse(
    (response) =>
      response.url().endsWith("/management/upgrades/storage-catalog") &&
      response.request().method() === "POST"
  );
  const upgradedInventory = inventoryResponse();
  await page.getByRole("button", { name: "Upgrade Management policy" }).click();
  expect((await upgradeResponse).status()).toBe(204);
  await expect(page.getByText("No Resources are registered for this pair.")).toBeVisible();
  expect((await upgradedInventory).status()).toBe(200);
  const userSelector = page.getByRole("combobox", { name: "Storage User" });
  await expect(userSelector.locator("option")).toHaveCount(3);
  if ((await userSelector.inputValue()) !== admin.sub) {
    const adminInventory = inventoryResponse();
    await userSelector.selectOption(admin.sub);
    expect((await adminInventory).status()).toBe(200);
  }
  await expect(page.getByRole("cell", { name: database.id })).toBeVisible();
  await expect(page.getByRole("cell", { name: filesystem.id })).toBeVisible();
  const inventoryTable = page.locator("table").first();
  await expect(inventoryTable).toContainText("SQL");
  await expect(inventoryTable).toContainText("Filesystem");
  const otherUserId = await userSelector
    .locator("option")
    .evaluateAll(
      (options, adminId) =>
        options
          .map((option) => (option as HTMLOptionElement).value)
          .find((value) => value !== "" && value !== adminId) ?? "",
      admin.sub
    );
  expect(otherUserId).not.toBe("");
  const otherUserInventory = inventoryResponse();
  await userSelector.selectOption(otherUserId);
  expect((await otherUserInventory).status()).toBe(200);
  await expect(page.getByText("No Resources are registered for this pair.")).toBeVisible();

  await page.goto(`${appURL}/users`);
  const userRow = page.locator("tbody tr").filter({ hasText: "admin@local.test" });
  const userLink = userRow.getByRole("link").first();
  await expect(userLink).toBeVisible();
  const userInventory = inventoryResponse();
  await userLink.click();
  await expect(page.getByRole("combobox", { name: "Storage User" })).toBeVisible();
  expect((await userInventory).status()).toBe(200);
  const applicationSelector = page.getByRole("combobox", {
    name: "Storage Application",
  });
  if ((await applicationSelector.inputValue()) !== managementApplicationId) {
    const managementInventory = inventoryResponse();
    await applicationSelector.selectOption(managementApplicationId);
    expect((await managementInventory).status()).toBe(200);
  }
  await expect(page.getByRole("cell", { name: database.id })).toBeVisible();
  await expect(page.getByRole("cell", { name: filesystem.id })).toBeVisible();
});
