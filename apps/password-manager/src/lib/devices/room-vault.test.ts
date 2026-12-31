import { expect, it } from "vitest";
import { recordPristineVault, requirePristineVault, roomDatabase, roomVault } from "./room-vault";

const primary = "password-manager.vault";
const room = { id: "a", phrase: "words", signalingUrl: "wss://signaling.test", revision: "1" };

it("reads only a vault of this app from a saved Room", () => {
  expect(roomVault(undefined)).toBeUndefined();
  expect(roomVault({ ...room, details: { databaseName: primary } })).toEqual({
    databaseName: primary,
  });
  expect(() => roomVault({ ...room, details: { databaseName: "logger.records" } })).toThrow();
  expect(() => roomVault(room)).toThrow();
});

it("refuses a retained database without local provenance", async () => {
  await expect(requirePristineVault(primary)).rejects.toThrow(/unknown sync history/);
  await recordPristineVault(primary);
  await expect(requirePristineVault(primary)).resolves.toBeUndefined();
});

it("keeps the bound vault ahead of the open vault and distinguishes an empty profile from an ambiguous one", () => {
  const vaults = [{ databaseName: "work" }, { databaseName: "home" }];
  expect(roomDatabase("work", "home", vaults, false)).toBe("work");
  expect(roomDatabase(undefined, "home", vaults, false)).toBe("home");
  expect(roomDatabase(undefined, undefined, vaults, false)).toBeUndefined();
  expect(roomDatabase(undefined, undefined, vaults.slice(1), false)).toBe("home");
  expect(roomDatabase(undefined, undefined, vaults.slice(1), true)).toBe(primary);
  expect(roomDatabase(undefined, undefined, [], false)).toBe(primary);
});
