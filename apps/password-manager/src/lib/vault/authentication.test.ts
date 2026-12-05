// @vitest-environment playwright
import { Database } from "@ofsdk/sql";
import { afterEach, assert, expect, it, vi } from "vitest";
import { clearStorage, getStorageClient } from "../../test/utils";
import { fixturePassword, fixturePlaintext } from "./authentication-fixtures";
import { dbParam, parseOptionalText } from "./storage/vault-format";
import { createVault, unlockVault } from "./vault";

afterEach(async () => {
  await clearStorage();
  vi.restoreAllMocks();
});

it("rejects wrong passwords without changing populated or last-item-removed vaults", async () => {
  const name = `test-auth-${crypto.randomUUID()}`;
  const vault = await createVault(fixturePassword, name);
  const id = vault.id;
  const record = await vault.encryptAndStore(fixturePlaintext);
  await vault.close();
  for (const populated of [true, false]) {
    const { client } = await getStorageClient();
    const beforeSecrets = await client.execute(
      `SELECT id FROM secrets WHERE vault_id = ?`,
      () => 1,
      [{ type: "text", value: id }]
    );
    await expect(unlockVault("wrong-password", id)).rejects.toThrow("Wrong password");
    const afterSecrets = await client.execute(
      `SELECT id FROM secrets WHERE vault_id = ?`,
      () => 1,
      [{ type: "text", value: id }]
    );
    expect(afterSecrets.length).toBe(beforeSecrets.length);
    const reopened = await unlockVault(fixturePassword, id);
    try {
      const records = await reopened.loadSecrets();
      if (populated) {
        expect(records).toEqual([record]);
        assert(records[0]);
        expect(await reopened.decryptSecret(records[0])).toBe(fixturePlaintext);
        await reopened.deleteSecret(record.id);
      } else {
        expect(records).toEqual([]);
      }
    } finally {
      await reopened.close();
    }
  }
}, 15000);

it("fails closed on malformed, unsupported, truncated, tampered, and mismatched authentication", async () => {
  const name = `test-proof-${crypto.randomUUID()}`;
  const vault = await createVault(fixturePassword, name);
  const id = vault.id;
  await vault.encryptAndStore(fixturePlaintext);
  await vault.close();
  const { client } = await getStorageClient();
  try {
    const records = await client.execute(`SELECT id FROM secrets WHERE vault_id = ?`, () => 1, [
      { type: "text", value: id },
    ]);
    const original = await client.execute(
      `SELECT authentication FROM vaults WHERE id = ?`,
      (row) => ({ authentication: parseOptionalText(row, "authentication") }),
      [{ type: "text", value: id }]
    );
    const cell = original[0]?.authentication;
    if (typeof cell !== "string") throw new Error("Missing fixture proof");
    expect(cell).not.toContain(fixturePassword);
    expect(cell).not.toContain(fixturePlaintext);
    const proof = JSON.parse(cell);
    for (const damaged of [
      "not-json",
      "null",
      "{}",
      JSON.stringify({ ...proof, version: 1 }),
      JSON.stringify({ ...proof, nonce: "!" }),
      JSON.stringify({ ...proof, ciphertext: "AA==" }),
      JSON.stringify({
        ...proof,
        ciphertext: `AAAA${proof.ciphertext.slice(4)}`,
      }),
    ]) {
      await client.executeRaw(`UPDATE vaults SET authentication = ? WHERE id = ?`, [
        dbParam(damaged),
        dbParam(id),
      ]);
      await expect(unlockVault(fixturePassword, id)).rejects.toThrow(
        "Wrong password or damaged vault authentication"
      );
      const check = await client.execute(
        `SELECT authentication FROM vaults WHERE id = ?`,
        (row) => ({ authentication: parseOptionalText(row, "authentication") }),
        [{ type: "text", value: id }]
      );
      expect(check[0]?.authentication).toBe(damaged);
    }
    await client.executeRaw(`UPDATE vaults SET authentication = ? WHERE id = ?`, [
      dbParam(cell),
      dbParam(id),
    ]);
    // Restoring valid auth should allow unlock to succeed
    const restored = await unlockVault(fixturePassword, id);
    await restored.close();
    expect(
      await client.execute(`SELECT id FROM secrets WHERE vault_id = ?`, () => 1, [
        { type: "text", value: id },
      ])
    ).toEqual(records);
  } finally {
    // client is managed by SharedDb
  }
}, 15000);

it("does not return an unlocked handle when creation cannot persist authentication", async () => {
  const transaction = vi
    .spyOn(Database.prototype, "withSchemaTransaction")
    .mockImplementation(async () => {
      throw new Error("IndexedDB commit failed");
    });

  await expect(createVault(fixturePassword, "Failed creation")).rejects.toThrow(
    "IndexedDB commit failed"
  );
  expect(transaction).toHaveBeenCalledTimes(1);
}, 15000);
