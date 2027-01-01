import { Database } from "@ofsdk/sql";
import { afterEach, expect, it } from "vitest";
import { changedMigrations, clearStorage } from "../test/utils";
import { openSyncDatabase } from "./auth/sync-databases";
import {
  changeUserIdentityPassword,
  openUserIdentity,
  readUserIdentity,
  userIdentityDatabaseName,
  userIdentityMigrations,
} from "./user-identity";

const password = "identity test password";

// Test files share browser storage, and some of these tests leave a damaged identity behind.
afterEach(clearStorage);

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
  await expect(openUserIdentity(subject, "wrong password")).rejects.toThrow(
    "Wrong master password"
  );
  expect((await openUserIdentity(subject, password)).record).toEqual(record);
});

it.each([
  ["salt = 'AA=='", "master password data on this device is damaged"],
  ["algorithm = 'PBKDF2-SHA-256'", "master password data on this device is damaged"],
  ["iterations = 1", "master password data on this device is damaged"],
  ["public_key = 'AA=='", "master password data on this device is damaged"],
  ["nonce = 'AA=='", "master password data on this device is damaged"],
  ["ciphertext = 'AA=='", "master password data on this device is damaged"],
  ["created_at = '2000-01-01T00:00:00.000Z'", "Wrong master password"],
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
    "Wrong master password"
  );
  expect((await openUserIdentity(subject, password)).record).toEqual(before);

  await changeUserIdentityPassword(subject, password, newPassword);
  await expect(openUserIdentity(subject, password)).rejects.toThrow("Wrong master password");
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

type SyncOptions = Awaited<ReturnType<typeof openSyncDatabase>>;

async function exchange(first: SyncOptions, second: SyncOptions, scope: string): Promise<void> {
  const abort = new AbortController();
  const pipes = [new TransformStream<Uint8Array>(), new TransformStream<Uint8Array>()] as const;
  await Promise.all(
    [first, second].map(async ({ database, ...options }, index) => {
      const writer = (index ? pipes[1] : pipes[0]).writable.getWriter();
      const reader = (index ? pipes[0] : pipes[1]).readable.getReader();
      abort.signal.addEventListener("abort", () => void reader.cancel().catch(() => {}));
      await database.syncDirectReplica(
        {
          role: index ? "responder" : "initiator",
          closed: abort.signal,
          close: () => abort.abort(),
          canApply: () => !abort.signal.aborted,
          async send(frame) {
            void writer.write(frame.slice()).catch(() => abort.abort());
          },
          async receive() {
            const { value } = await reader.read();
            if (!value) throw new Error("Sync closed.");
            return value;
          },
        },
        { scope, peerKey: index ? "first" : "second", ...options }
      );
    })
  );
}

it("restores a new device after two devices change the password at the same time", async () => {
  const subjects = [crypto.randomUUID(), crypto.randomUUID(), crypto.randomUUID()];
  const [first, second, third] = await Promise.all(
    subjects.map(async (subject) => openSyncDatabase(await userIdentityDatabaseName(subject)))
  );
  if (!first || !second || !third) throw new Error("The test needs three databases.");
  const setCiphertext = async ({ database }: SyncOptions, value: string) => {
    const client = database.client();
    try {
      await client.executeRaw(
        `UPDATE user_identity SET ciphertext = '${value}', nonce = '${value}'`
      );
    } finally {
      client.close();
    }
  };
  const readCiphertext = async ({ database }: SyncOptions) => {
    const client = database.client();
    try {
      return await client.execute("SELECT ciphertext, nonce FROM user_identity", (row) => row);
    } finally {
      client.close();
    }
  };
  try {
    await openUserIdentity(subjects[0] ?? "", password);
    await exchange(second, first, "first-second");
    await setCiphertext(first, "first");
    await setCiphertext(second, "second");
    await exchange(second, first, "first-second");
    await exchange(third, first, "first-third");
    const merged = await readCiphertext(first);
    expect(merged).toHaveLength(1);
    expect(await readCiphertext(second)).toEqual(merged);
    expect(await readCiphertext(third)).toEqual(merged);
  } finally {
    for (const { database } of [first, second, third]) database.close();
  }
}, 60000);
