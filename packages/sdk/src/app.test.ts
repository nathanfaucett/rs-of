import { expect, it } from "vitest";
import { createOfflineApp, defaultStunServers, parseStunServers } from "./index.js";

it("builds every name from one valid app ID", () => {
  const app = createOfflineApp({ id: "password-manager" });
  expect(app.name("vault")).toBe("password-manager.vault");
  expect(app.name("vault", "3f_A-9")).toBe("password-manager.vault.3f_A-9");
  for (const id of ["", "a.b", "a:b", "Logger", "a b", "a/b"]) {
    expect(() => createOfflineApp({ id })).toThrow("app ID");
  }
  for (const part of ["", "a.b", "a:b", "-a", "a/b"]) {
    expect(() => app.name(part)).toThrow("Invalid app data name");
    expect(() => app.name("vault", part)).toThrow("Invalid app data name");
  }
});

it("accepts STUN servers only", () => {
  expect(parseStunServers(undefined)).toBe(defaultStunServers);
  expect(parseStunServers(" ")).toBe(defaultStunServers);
  expect(parseStunServers("none")).toEqual([]);
  expect(parseStunServers("stun:a.example:3478, stuns:b.example")).toEqual([
    "stun:a.example:3478",
    "stuns:b.example",
  ]);
  for (const url of ["turn:relay.example", "https://a.example", "stun:"]) {
    expect(() => parseStunServers(url)).toThrow("Invalid STUN server URL");
  }
});
