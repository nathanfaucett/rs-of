import { Database } from "@ofsdk/sql";
import { expect, it } from "vitest";
import {
  changeUserIdentityPassword,
  openUserIdentity,
  userIdentityDatabaseName,
} from "./user-identity";

const password = "identity test password";

it("creates one usable identity per User and reopens it without replacing the key", async () => {
  const subject = crypto.randomUUID();
  const [identity, reopened] = await Promise.all([
    openUserIdentity(subject, password),
    openUserIdentity(subject, password),
  ]);
  expect(reopened.record).toEqual(identity.record);

  const message = new Uint8Array([1, 2, 3]);
  const ciphertext = await crypto.subtle.encrypt("RSA-OAEP", identity.publicKey, message);
  const plaintext = await crypto.subtle.decrypt("RSA-OAEP", reopened.privateKey, ciphertext);
  expect(new Uint8Array(plaintext)).toEqual(message);
  expect(reopened.privateKey.extractable).toBe(false);

  const other = await openUserIdentity(crypto.randomUUID(), password);
  expect(other.record.publicKey).not.toBe(identity.record.publicKey);
});

it("rejects a wrong password without changing the identity", async () => {
  const subject = crypto.randomUUID();
  const { record } = await openUserIdentity(subject, password);
  await expect(openUserIdentity(subject, "wrong password")).rejects.toThrow("Wrong password");
  expect((await openUserIdentity(subject, password)).record).toEqual(record);
});

it.each([
  ["salt = 'AA=='", "Invalid Password Manager User identity"],
  ["algorithm = 'PBKDF2-SHA-256'", "Invalid Password Manager User identity"],
  ["iterations = 1", "Invalid Password Manager User identity"],
  ["public_key = 'AA=='", "Invalid Password Manager User identity"],
  ["nonce = 'AA=='", "Invalid Password Manager User identity"],
  ["ciphertext = 'AA=='", "Invalid Password Manager User identity"],
  ["created_at = '2000-01-01T00:00:00.000Z'", "Wrong password"],
])("refuses a retained identity with %s", async (tamper, message) => {
  const subject = crypto.randomUUID();
  await openUserIdentity(subject, password);
  const database = await Database.open(await userIdentityDatabaseName(subject));
  const client = database.client();
  try {
    await client.executeRaw(`UPDATE user_identity SET ${tamper}`);
    await expect(openUserIdentity(subject, password)).rejects.toThrow(message);
  } finally {
    client.close();
    database.close();
  }
});

it("changes only the encrypted private key and keeps the same RSA keypair", async () => {
  const subject = crypto.randomUUID();
  const { publicKey, record: before } = await openUserIdentity(subject, password);
  const newPassword = "new identity test password";
  await expect(changeUserIdentityPassword(subject, "wrong", newPassword)).rejects.toThrow(
    "Wrong password"
  );
  expect((await openUserIdentity(subject, password)).record).toEqual(before);

  await changeUserIdentityPassword(subject, password, newPassword);
  await expect(openUserIdentity(subject, password)).rejects.toThrow("Wrong password");
  const { privateKey, record: after } = await openUserIdentity(subject, newPassword);
  expect(after.ciphertext).not.toBe(before.ciphertext);
  expect(after.nonce).not.toBe(before.nonce);
  expect(after).toEqual({ ...before, ciphertext: after.ciphertext, nonce: after.nonce });

  const ciphertext = await crypto.subtle.encrypt("RSA-OAEP", publicKey, new Uint8Array([42]));
  const plaintext = await crypto.subtle.decrypt("RSA-OAEP", privateKey, ciphertext);
  expect(new Uint8Array(plaintext)).toEqual(new Uint8Array([42]));
});
