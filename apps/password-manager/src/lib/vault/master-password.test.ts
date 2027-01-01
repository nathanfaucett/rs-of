import { wordlist } from "@scure/bip39/wordlists/english.js";
import { afterEach, describe, expect, it } from "vitest";
import { clearStorage } from "../../test/utils";
import { openUserIdentity } from "../user-identity";
import { generatePassphrase, masterPasswordIssue } from "./master-password";
import { VaultSession } from "./session";
import { importPassword } from "./storage/crypto";
import { LOCAL_IDENTITY_SUBJECT } from "./storage/local-shared-vaults";

const strongPassword = "synthetic-replacement-master";

afterEach(clearStorage);

describe("masterPasswordIssue", () => {
  it("refuses fewer than 12 characters and explains how to improve", async () => {
    expect(await masterPasswordIssue("x7#Qp!9vLm2")).toMatch(/words.*at least 12 characters/i);
    expect(await masterPasswordIssue("x7#Qp!9vLm2k")).toBeUndefined();
  });

  it.each([
    "passwordpassword",
    "Password123!",
    "qwertyuiop123",
    "aaaaaaaaaaaaaaaa",
    "master password",
  ])("refuses the weak password %s with a suggestion", async (password) => {
    expect(await masterPasswordIssue(password)).toMatch(/(add|avoid)/i);
  });
});

describe("generatePassphrase", () => {
  it("gives six words from the SDK word list that pass the strength rule", async () => {
    const phrase = generatePassphrase();
    const words = phrase.split(" ");
    expect(words).toHaveLength(6);
    for (const word of words) expect(wordlist).toContain(word);
    expect(generatePassphrase()).not.toBe(phrase);
    expect(await masterPasswordIssue(phrase)).toBeUndefined();
  });
});

describe("master password rule in the vault session", () => {
  it("refuses a weak password for setup and for a change", async () => {
    const session = new VaultSession();
    try {
      await expect(session.setupMasterPassword("short")).rejects.toThrow("at least 12 characters");
      await expect(session.setupMasterPassword("passwordpassword")).rejects.toThrow(/Avoid|Add/);
      expect((await session.status()).hasMasterPassword).toBe(false);

      await session.setupMasterPassword(strongPassword);
      await expect(
        session.changeMasterPassword(strongPassword, "passwordpassword")
      ).rejects.toThrow(/Avoid|Add/);
      await session.lockVault();
      expect((await session.unlockProfile(strongPassword)).profileUnlocked).toBe(true);
    } finally {
      session.dispose();
    }
  }, 15000);

  it("unlocks an existing short password and replaces it", async () => {
    await openUserIdentity(LOCAL_IDENTITY_SUBJECT, await importPassword("password"), true);
    const session = new VaultSession();
    try {
      expect((await session.unlockProfile("password")).profileUnlocked).toBe(true);
      await session.changeMasterPassword("password", strongPassword);
      await session.lockVault();
      await expect(session.unlockProfile("password")).rejects.toThrow("Wrong master password");
      expect((await session.unlockProfile(strongPassword)).profileUnlocked).toBe(true);
    } finally {
      session.dispose();
    }
  }, 15000);
});
