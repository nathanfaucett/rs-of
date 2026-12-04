import { expect, test } from "@playwright/test";
import { appURL, backendURL } from "./backend.mjs";
import { json, passwordSession, signIn, storageClient } from "./session";

test("Storage inventory page enforces policy and lists Resources", async ({
  page,
  request,
}) => {
  const clientId = "01a22309-c40d-7a69-be00-aafa0eda997c";
  const frontend = await passwordSession(request);
  const admin = await json<{ sub: string }>(
    await request.get(`${backendURL}/idp/userinfo`, {
      headers: { Authorization: `Bearer ${frontend.access_token}` },
    }),
  );
  const storage = storageClient(clientId, frontend.access_token);
  const database = await storage.createDatabase("Inventory SQL");
  const kv = await storage.createKvStore("Inventory KV");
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
    }),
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
      }),
    );
    return { Authorization: `Bearer ${token.access_token}` };
  };
  const idp = await exchange(`${backendURL}/idp`);
  const management = await exchange("idp-management");

  const applications = await json<{ id: string; uri: string }[]>(
    await request.get(`${backendURL}/idp/applications?offset=0&limit=100`, {
      headers: idp,
    }),
  );
  const managementApplication = applications.find(
    (application) => application.uri === "of:management",
  );
  if (!managementApplication)
    throw new Error("Management Application is missing");
  const managementApplicationId = managementApplication.id;
  const roles = await json<{ id: string; name: string }[]>(
    await request.get(
      `${backendURL}/management/applications/${managementApplicationId}/roles?offset=0&limit=100`,
      { headers: management },
    ),
  );
  const adminRole = roles.find((role) => role.name === "admin");
  if (!adminRole) throw new Error("Management admin Role is missing");
  const permissions = await json<{ id: string; name: string }[]>(
    await request.get(
      `${backendURL}/management/applications/${managementApplicationId}/roles/${adminRole.id}/permissions`,
      { headers: management },
    ),
  );
  const inventoryPermission = permissions.find(
    (permission) => permission.name === "storage.catalog.read",
  );
  if (!inventoryPermission)
    throw new Error("Storage inventory permission is missing");
  const revoked = await request.delete(
    `${backendURL}/management/applications/${managementApplication.id}/roles/${adminRole.id}/permissions/${inventoryPermission.id}`,
    { headers: management },
  );
  expect(revoked.status()).toBe(200);
  const inventoryResponse = () =>
    page.waitForResponse(
      (response) =>
        response.url().includes("/storage/catalog/resources?") &&
        response.request().method() === "GET",
    );

  await page.goto(`${appURL}/applications`);
  await signIn(page);
  await expect(
    page.getByRole("heading", { name: "Applications" }),
  ).toBeVisible();
  const storageLink = page.getByRole("link", { name: "Storage", exact: true });
  await expect(storageLink).toBeVisible();
  await storageLink.click();
  await expect(
    page.getByRole("heading", { name: "Storage", exact: true }).first(),
  ).toBeVisible();
  await expect(
    page.getByText(
      "Select a User and Application to view registered Resources.",
    ),
  ).toBeVisible();
  const userSelector = page.getByRole("combobox", { name: "Storage User" });
  const adminOption = userSelector.locator(`option[value="${admin.sub}"]`);
  const adminLabel = await adminOption.textContent();
  expect(adminLabel).toContain(admin.sub);
  expect(adminLabel?.split(admin.sub)).toHaveLength(2);
  expect(adminLabel?.replace(admin.sub, "").trim()).not.toBe("");
  await userSelector.selectOption(admin.sub);
  const applicationSelector = page.getByRole("combobox", {
    name: "Storage Application",
  });
  const applicationInventory = inventoryResponse();
  await applicationSelector.selectOption(managementApplicationId);
  expect((await applicationInventory).status()).toBe(403);
  const upgradeResponse = page.waitForResponse(
    (response) =>
      response.url().endsWith("/management/upgrades/storage-catalog") &&
      response.request().method() === "POST",
  );
  const upgradedInventory = inventoryResponse();
  await page.getByRole("button", { name: "Upgrade Management policy" }).click();
  expect((await upgradeResponse).status()).toBe(204);
  expect((await upgradedInventory).status()).toBe(200);
  await expect(userSelector.locator("option")).toHaveCount(3);
  for (const [id, name, kind] of [
    [database.id, "Inventory SQL", "SQL database"],
    [kv.id, "Inventory KV", "KV store"],
    [filesystem.id, "Inventory filesystem", "Filesystem"],
  ] as const) {
    const row = page.getByRole("row").filter({
      has: page.getByRole("cell", { name: id, exact: true }),
    });
    await expect(row.getByRole("cell")).toHaveText([id, name, kind]);
  }
  const otherUserId = await userSelector
    .locator("option")
    .evaluateAll(
      (options, adminId) =>
        options
          .map((option) => (option as HTMLOptionElement).value)
          .find((value) => value !== "" && value !== adminId) ?? "",
      admin.sub,
    );
  expect(otherUserId).not.toBe("");
  const otherUserInventory = inventoryResponse();
  await userSelector.selectOption(otherUserId);
  expect((await otherUserInventory).status()).toBe(200);
  await expect(
    page.getByText(/No Resources are registered in Storage for this pair/),
  ).toBeVisible();
});
