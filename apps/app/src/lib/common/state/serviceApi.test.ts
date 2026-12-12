import { expect, test, vi } from "vitest";
import {
  configuredServiceUrl,
  discoverServices,
  normalizeOrigin,
  serviceUrlFromOrigin,
  validateServiceApiUrl,
} from "./serviceApi";

function version(name: string): Response {
  return new Response(JSON.stringify({ name }), {
    status: 200,
    headers: { "Content-Type": "application/json" },
  });
}

test("validates the selected owner through its public version endpoint", async () => {
  const fetchApi = vi.fn<typeof fetch>().mockResolvedValue(version("idp-server"));
  await expect(validateServiceApiUrl("https://node.test/idp/", "idp", fetchApi)).resolves.toBe(
    true
  );
  expect(fetchApi).toHaveBeenCalledWith(
    "https://node.test/idp/version",
    expect.objectContaining({ credentials: "omit", redirect: "error" })
  );
  await expect(validateServiceApiUrl("https://node.test/idp", "device", fetchApi)).resolves.toBe(
    false
  );
});

test("discovers all unified prefixes from a base URL", async () => {
  const fetchApi = vi.fn<typeof fetch>().mockImplementation(async (input) => {
    const path = new URL(String(input)).pathname;
    const owner = path.split("/")[1];
    return version(`${owner}-server`);
  });
  await expect(discoverServices("https://node.test/idp/", fetchApi)).resolves.toEqual({
    kind: "unified",
    urls: {
      idp: "https://node.test/idp",
      management: "https://node.test/management",
      device: "https://node.test/device",
      storage: "https://node.test/storage",
    },
  });
});

test("identifies a separate service without inferring other hosts", async () => {
  const fetchApi = vi.fn<typeof fetch>().mockImplementation(async (input) => {
    const url = new URL(String(input));
    return url.pathname === "/version"
      ? version("device-server")
      : new Response(null, { status: 404 });
  });
  await expect(discoverServices("https://device.test/", fetchApi)).resolves.toEqual({
    kind: "separate",
    owner: "device",
    url: "https://device.test",
  });
});

test("rejects invalid URLs and unrelated version endpoints", async () => {
  const fetchApi = vi.fn<typeof fetch>().mockResolvedValue(version("other-server"));
  await expect(discoverServices("not-a-url", fetchApi)).resolves.toBeNull();
  await expect(discoverServices("http://remote.test", fetchApi)).resolves.toBeNull();
  await expect(discoverServices("https://node.test", fetchApi)).resolves.toBeNull();
});

test("normalizes a user input to an origin with a default HTTPS protocol", () => {
  expect(normalizeOrigin(" example.com ")).toBe("https://example.com");
  expect(normalizeOrigin("https://node.example:3444")).toBe("https://node.example:3444");
  expect(normalizeOrigin("http://localhost:5173/")).toBe("http://localhost:5173");
  expect(() => normalizeOrigin("example.com/idp")).toThrow();
  expect(() => normalizeOrigin("https://user:pass@example.com")).toThrow();
  expect(() => normalizeOrigin("http://example.com")).toThrow();
});

test("builds service addresses from a Node origin", () => {
  expect(serviceUrlFromOrigin("example.com", "storage")).toBe("https://example.com/storage");
  expect(serviceUrlFromOrigin("https://node.example:3444", "idp")).toBe(
    "https://node.example:3444/idp"
  );
});

test("accepts a Node origin or an explicit service base for configuration", () => {
  expect(configuredServiceUrl("https://node.example", "storage")).toBe(
    "https://node.example/storage"
  );
  expect(configuredServiceUrl("localhost:5173", "idp")).toBe("https://localhost:5173/idp");
  expect(configuredServiceUrl("https://node.example/idp", "idp")).toBe("https://node.example/idp");
  expect(configuredServiceUrl(undefined, "device")).toBeUndefined();
});
