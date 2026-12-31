import { Database, type SyncTransport } from "@ofsdk/sql";
import { expect, it } from "vitest";
import { changedMigrations } from "../test/utils";
import {
  changeUserIdentityPassword,
  openUserIdentity,
  readUserIdentity,
  userIdentityDatabaseName,
  userIdentityHistoryRecords,
  userIdentityMigrations,
  validateIdentityStage,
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

it("keeps the database empty until the migration history commits with the first identity", async () => {
  const subject = crypto.randomUUID();
  expect(await readUserIdentity(subject)).toBeUndefined();
  let checks = 0;
  await expect(
    openUserIdentity(subject, password, true, () => {
      checks += 1;
      if (checks > 1) throw new Error("Cancelled");
    })
  ).rejects.toThrow("Cancelled");
  const database = await Database.open(await userIdentityDatabaseName(subject));
  const client = database.client();
  try {
    expect(await database.initialRestoreIsEligible()).toBe(true);
    await openUserIdentity(subject, password);
    expect(await client.migrate(userIdentityMigrations)).toEqual({
      currentVersion: 1,
      appliedVersions: [],
    });
  } finally {
    client.close();
    database.close();
  }
});

it("refuses an identity created from different SQL without modifying it", async () => {
  const subject = crypto.randomUUID();
  const database = await Database.open(await userIdentityDatabaseName(subject));
  const client = database.client();
  try {
    await client.migrate(changedMigrations(userIdentityMigrations));
    const before = await database.historyRevision();
    await expect(openUserIdentity(subject, password)).rejects.toThrow(
      "Unsupported Password Manager data format. Keep your data."
    );
    expect(await database.historyRevision()).toEqual(before);
  } finally {
    client.close();
    database.close();
  }
});

function transportPair(): [SyncTransport, SyncTransport] {
  const streams = [new TransformStream<Uint8Array>(), new TransformStream<Uint8Array>()] as const;
  const endpoint = (
    input: ReadableStream<Uint8Array>,
    output: WritableStream<Uint8Array>
  ): SyncTransport => {
    const reader = input.getReader();
    const writer = output.getWriter();
    return {
      canApply: () => true,
      async send(bytes) {
        void writer.write(bytes.slice());
      },
      async receive() {
        const { value } = await reader.read();
        if (!value) throw new Error("The test transport closed.");
        return value;
      },
    };
  };
  return [
    endpoint(streams[0].readable, streams[1].writable),
    endpoint(streams[1].readable, streams[0].writable),
  ];
}

it("accepts a replica that keeps both sides of a concurrent password change", async () => {
  const subject = crypto.randomUUID();
  await openUserIdentity(subject, password);
  const local = await Database.open(await userIdentityDatabaseName(subject));
  const remote = await local.stageHistory(local, userIdentityHistoryRecords);
  try {
    await changeUserIdentityPassword(subject, password, "local password");
    const client = remote.client();
    try {
      await client.executeRaw("UPDATE user_identity SET ciphertext = 'remote', nonce = 'remote'");
    } finally {
      client.close();
    }
    const [first, second] = transportPair();
    await Promise.all([
      local.synchronizeHistory(first, "initiator"),
      remote.synchronizeHistory(second, "responder"),
    ]);
    await expect(local.stageHistory(local, userIdentityHistoryRecords)).rejects.toThrow(
      "column conflict"
    );
    await expect(validateIdentityStage(remote)).resolves.toBeUndefined();
  } finally {
    remote.close();
    local.close();
  }
});
