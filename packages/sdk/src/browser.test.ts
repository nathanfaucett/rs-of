import { afterEach, expect, it, vi } from "vitest";
import { createBrowserApplicationSdk, NodeSetupRequiredError } from "./index.js";

const settings = {
  nodeOrigin: "https://node.test",
  redirectUri: "https://app.test/callback",
  name: "Example",
};

afterEach(() => vi.unstubAllGlobals());

it("distinguishes incomplete setup from an unavailable or invalid Node", async () => {
  const transport = vi.fn<typeof fetch>();
  vi.stubGlobal("fetch", transport);
  transport.mockResolvedValueOnce(Response.json({ state: "joining" }));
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
