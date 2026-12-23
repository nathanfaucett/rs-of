import { expect, it } from "vitest";
import vectors from "../../../../tests/fixtures/bitwarden-encrypted-vectors.json";
import { parseBitwardenEncryptedJson } from "./bitwarden-encrypted";

// Synthetic vectors generated with Node 26 crypto from the Bitwarden Desktop 2026.11.2 wire format.
// Fixed IVs and salt are for fixtures only. The Unicode password has a trailing space.
const password = "synthetic-éxport password ";
const pbkdf2 = vectors[0];
const argon2id = vectors[1];

it.each(vectors)("imports independently generated KDF $kdfType data", async (fixture) => {
  const { items, folders } = await parseBitwardenEncryptedJson(JSON.stringify(fixture), password);
  expect(folders).toEqual([]);
  expect(items).toMatchObject([
    { kind: "secureNote", name: "Synthetic note", notes: "Known data 東京" },
  ]);
});

it("rejects the wrong password and refuses to decrypt modified data", async () => {
  if (!pbkdf2) throw new Error("Missing PBKDF2 fixture");
  const corrupted = { ...pbkdf2, data: pbkdf2.data.replace(/\|./, "|/") };
  expect(corrupted.data).not.toBe(pbkdf2.data);
  await expect(
    parseBitwardenEncryptedJson(JSON.stringify(pbkdf2), password.trim())
  ).rejects.toThrow("Wrong export password or damaged Bitwarden file");
  await expect(parseBitwardenEncryptedJson(JSON.stringify(corrupted), password)).rejects.toThrow(
    "Wrong export password or damaged Bitwarden file"
  );
});

it("rejects nonportable exports and unbounded derivation settings", async () => {
  await expect(
    parseBitwardenEncryptedJson('{"encrypted":true,"items":[]}', password)
  ).rejects.toThrow("Account-restricted");
  for (const invalid of [
    { ...pbkdf2, kdfIterations: 2_000_001 },
    { ...argon2id, kdfMemory: 257 },
    { ...pbkdf2, kdfType: 99 },
  ]) {
    await expect(parseBitwardenEncryptedJson(JSON.stringify(invalid), password)).rejects.toThrow(
      "unsupported key settings"
    );
  }
});
