import { OidcClient } from "@ofsdk/oidc-client";
import { afterEach, expect, it, vi } from "vitest";
import { createBrowserApplicationSdk, NodeSetupRequiredError } from "./index.js";

const settings = {
  nodeOrigin: "https://node.test",
  redirectUri: "https://app.test/callback",
  name: "Example",
};

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("distinguishes incomplete setup from an unavailable or invalid Node", async () => {
  const transport = vi.fn<typeof fetch>();
  vi.stubGlobal("fetch", transport);
  transport.mockResolvedValueOnce(Response.json({ state: "creating" }));
  await expect(createBrowserApplicationSdk(settings)).rejects.toBeInstanceOf(
    NodeSetupRequiredError
  );
  expect(transport).toHaveBeenCalledWith(
    "https://node.test/setup/node",
    expect.objectContaining({ credentials: "omit", redirect: "error" })
  );
  transport.mockResolvedValueOnce(Response.json({ state: "unexpected" }));
  await expect(createBrowserApplicationSdk(settings)).rejects.not.toBeInstanceOf(
    NodeSetupRequiredError
  );
  transport.mockRejectedValueOnce(new Error("offline"));
  await expect(createBrowserApplicationSdk(settings)).rejects.not.toBeInstanceOf(
    NodeSetupRequiredError
  );
});

it("uses the configured fixed Client without waiting for Node discovery", async () => {
  const transport = vi.fn<typeof fetch>();
  vi.stubGlobal("fetch", transport);
  await createBrowserApplicationSdk({
    ...settings,
    clientId: "fixed",
    applicationUri: "app.test",
    idpBaseUrl: "https://identity.test/idp",
    storageBaseUrl: "https://data.test/storage",
  });
  expect(transport).not.toHaveBeenCalled();
});

it("separates the Applications of two apps on one origin", async () => {
  vi.stubGlobal("fetch", vi.fn<typeof fetch>());
  const uri = async (options: { redirectUri: string; applicationUri?: string }) => {
    const create = vi.spyOn(OidcClient.prototype, "registeredClientId", "get");
    create.mockReturnValue("fixed");
    const sdk = await createBrowserApplicationSdk({
      ...settings,
      ...options,
      clientId: "fixed",
      idpBaseUrl: "https://identity.test/idp",
      storageBaseUrl: "https://data.test/storage",
    });
    vi.spyOn(OidcClient.prototype, "getVerifiedIdentity").mockResolvedValue({
      issuer: "https://identity.test/idp",
      subject: "user",
      accessToken: "token",
      loginState: "state",
      userInfo: { sub: "user" },
    });
    vi.spyOn(OidcClient.prototype, "getStoredTokenResponse").mockReturnValue({
      state: "state",
    } as never);
    await sdk.restore();
    return sdk.session.identity?.application;
  };
  expect(await uri({ redirectUri: "https://app.test/callback" })).toBe("https://app.test");
  expect(await uri({ redirectUri: "https://app.test/logger/callback" })).toBe(
    "https://app.test/logger"
  );
  expect(await uri({ redirectUri: "https://app.test/password-manager/callback/" })).toBe(
    "https://app.test/password-manager"
  );
  expect(
    await uri({ redirectUri: "https://app.test/logger/callback", applicationUri: "logger" })
  ).toBe("logger");
});

const packaged = {
  ...settings,
  applicationUri: "https://app.test",
  idpBaseUrl: "https://identity.test/idp",
  storageBaseUrl: "https://data.test/storage",
};

it.each(["tauri://localhost/callback", "http://tauri.localhost/callback"])(
  "accepts the packaged callback %s with a web Application URI",
  async (redirectUri) => {
    await createBrowserApplicationSdk({ ...packaged, redirectUri });
    await expect(
      createBrowserApplicationSdk({ ...packaged, redirectUri, idpBaseUrl: redirectUri })
    ).rejects.toThrow("Invalid service URL");
  }
);

it.each([
  "tauri://localhost/callback?next=elsewhere",
  "tauri://localhost/other",
  "tauri://other/callback",
  "http://tauri.localhost:8080/callback",
  "http://tauri.localhost/callback#fragment",
  "http://user@tauri.localhost/callback",
])("rejects other packaged redirects such as %s", async (redirectUri) => {
  await expect(createBrowserApplicationSdk({ ...packaged, redirectUri })).rejects.toThrow();
});

it("requires a web Application URI for packaged callbacks", async () => {
  await expect(
    createBrowserApplicationSdk({ ...settings, redirectUri: "tauri://localhost/callback" })
  ).rejects.toThrow("Missing service URL");
});
