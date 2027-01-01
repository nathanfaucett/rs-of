import { afterEach, expect, it, vi } from "vitest";
import { createNodeOriginPreference } from "./node-origin.js";

afterEach(() => vi.unstubAllGlobals());

it("isolates persisted Node overrides and restores each app's default", () => {
  const values = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
    removeItem: (key: string) => values.delete(key),
  });
  const logger = createNodeOriginPreference("logger:node-origin");
  const vault = createNodeOriginPreference("password-manager:node-origin");
  logger.saveNodeOrigin("https://logs.example/");
  vault.saveNodeOrigin("http://localhost:3000");
  expect(createNodeOriginPreference("logger:node-origin").nodeOrigin()).toBe(
    "https://logs.example"
  );
  expect(() => logger.saveNodeOrigin("http://logs.example")).toThrow(/https/);
  logger.clearNodeOrigin();
  expect(logger.nodeOrigin("https://default.example/")).toBe("https://default.example");
  expect(logger.nodeOrigin("invalid")).toBeUndefined();
  expect(logger.nodeOrigin()).toBeUndefined();
  expect(vault.nodeOrigin()).toBe("http://localhost:3000");
});
