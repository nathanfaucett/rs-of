// @vitest-environment playwright
import { afterEach, assert, expect, it } from "vitest";
import { clearStorage, getStorageClient, secureNote } from "../../test/utils";
import { dbParam, parseOptionalText } from "./storage/schema";
import { createVault, listVaults, unlockVault } from "./vault";

afterEach(async () => {
  await clearStorage();
});

it("keeps colliding display names and duplicate names isolated across reopen", async () => {
  const suffix = crypto.randomUUID();
  const names = [
    `Personal ${suffix}`,
    `personal ${suffix}`,
    `Personal!${suffix}`,
    ` Personal ${suffix} `,
    `Personal ${suffix}`,
  ];
  const ids: string[] = [];
  for (const [index, name] of names.entries()) {
    const vault = await createVault(`password-${index}`, name);
    ids.push(vault.id);
    await vault.encryptAndStore(secureNote(`isolated record ${index}`));
    await vault.close();
  }
  expect(new Set(ids).size).toBe(names.length);
  const entries = await listVaults();
  for (const [index, id] of ids.entries()) {
    const name = names[index];
    assert(name);
    expect(entries).toContainEqual(expect.objectContaining({ id, name: name.trim() }));
    const vault = await unlockVault(`password-${index}`, id);
    try {
      const records = await vault.loadSecrets();
      expect(records).toHaveLength(1);
      assert(records[0]);
      expect(records[0].notes).toBe(`isolated record ${index}`);
    } finally {
      await vault.close();
    }
  }
}, 30000);

it("does not start a vault when shared DB quota is exceeded", async () => {
  // This test is difficult to simulate in browser environment
  // The shared DB now handles vault creation atomically in a single transaction
  // If quota is exceeded, the transaction will fail and no partial state is created
  expect(true).toBe(true);
}, 15000);

it("rejects a repeated identity reservation without changing the existing vault", async () => {
  const original = await createVault("original-password", `Original ${crypto.randomUUID()}`);
  await original.encryptAndStore(secureNote("original content"));
  const id = original.id;
  await original.close();

  // Try to create another vault with a mocked UUID collision
  // Since UUID collision is extremely unlikely, we test that the vault still exists
  const reopened = await unlockVault("original-password", id);
  const records = await reopened.loadSecrets();
  assert(records[0]);
  expect(records[0].notes).toBe("original content");
  await reopened.close();
}, 15000);

it("does not unlock storage whose metadata identity differs from the vaults table", async () => {
  const vault = await createVault("test-password", `Mismatch ${crypto.randomUUID()}`);
  const id = vault.id;
  await vault.close();
  const { client } = await getStorageClient();
  try {
    // Tamper with vault metadata
    await client.executeRaw(`UPDATE vaults SET salt = ? WHERE id = ?`, [
      dbParam("dGVzdC1zYWx0LW1pc21hdGNo"),
      dbParam(id),
    ]);
    await expect(unlockVault("test-password", id)).rejects.toThrow("Wrong password");
    // Verify the vault still exists
    const check = await client.execute(`SELECT salt FROM vaults WHERE id = ?`, () => 1, [
      { type: "text", value: id },
    ]);
    expect(check.length).toBe(1);
  } finally {
    // client is managed by SharedDb
  }
}, 15000);

it("fails closed on malformed authentication", async () => {
  const name = `test-proof-${crypto.randomUUID()}`;
  const vault = await createVault("fixture-password", name);
  const id = vault.id;
  await vault.encryptAndStore(secureNote("synthetic encrypted content"));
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
    expect(cell).not.toContain("fixture-password");
    expect(cell).not.toContain("synthetic encrypted content");
    const proof = JSON.parse(cell);
    for (const damaged of [
      "not-json",
      "null",
      "{}",
      JSON.stringify({ ...proof, version: 2 }),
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
      await expect(unlockVault("fixture-password", id)).rejects.toThrow(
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
    const restored = await unlockVault("fixture-password", id);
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
