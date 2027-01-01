import type { Database, HistoryRecord, SqlValue } from "@ofsdk/sql";
import { app } from "./app";
import { deriveKey, fromBase64, PBKDF2_ITERATIONS, toBase64 } from "./vault/storage/crypto";
import { localIdentityDatabaseNames } from "./vault/storage/local-databases";
import {
  dbParams,
  migrateDatabase,
  migrationHistoryRecord,
  openMigratedDatabase,
  parseText,
} from "./vault/storage/vault-format";

const ALGORITHM = "PBKDF2-SHA-512";
const RSA = { name: "RSA-OAEP", hash: "SHA-256" };
const INVALID_IDENTITY =
  "The master password data on this device is damaged. Keep your browser data. Use your vault on another device or import an export.";
const MISSING_IDENTITY =
  "Could not find your master password data on this device. Reload the page, then try again.";

export const WRONG_MASTER_PASSWORD =
  "Wrong master password. Try again. If you are sure that it is correct, the data on this device can be damaged.";

export class IdentityPasswordError extends Error {
  constructor(cause: unknown) {
    super(WRONG_MASTER_PASSWORD, { cause });
  }
}

type IdentityPassword = string | CryptoKey;

export const userIdentityMigrations = import.meta.glob<string>("./user-identity-migrations/*.sql", {
  query: "?raw",
  import: "default",
  eager: true,
});

export const userIdentityHistoryRecords: HistoryRecord[] = [
  {
    table: "user_identity",
    identity: "subject",
    stable: ["salt", "algorithm", "iterations", "public_key", "created_at"],
    envelope: ["ciphertext", "nonce"],
    resolveBy: ["ciphertext", "nonce"],
  },
  migrationHistoryRecord,
];

export interface UserIdentityRecord {
  subject: string;
  salt: string;
  algorithm: typeof ALGORITHM;
  iterations: number;
  publicKey: string;
  ciphertext: string;
  nonce: string;
  createdAt: string;
}

type IdentityContext = Omit<UserIdentityRecord, "ciphertext" | "nonce">;

export interface UserIdentity {
  record: UserIdentityRecord;
  publicKey: CryptoKey;
  privateKey: CryptoKey;
}

export async function userIdentityDatabaseName(subject: string): Promise<string> {
  if (!subject) throw new Error("A User subject is required.");
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(subject));
  const suffix = Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, "0"));
  return app.name("identity", suffix.join(""));
}

function parseRecord(row: Record<string, SqlValue>): UserIdentityRecord {
  const iterations: SqlValue | undefined = row["iterations"];
  if (
    parseText(row, "algorithm") !== ALGORITHM ||
    iterations?.type !== "integer" ||
    iterations.value !== String(PBKDF2_ITERATIONS)
  ) {
    throw new Error(INVALID_IDENTITY);
  }
  return {
    subject: parseText(row, "subject"),
    salt: parseText(row, "salt"),
    algorithm: ALGORITHM,
    iterations: PBKDF2_ITERATIONS,
    publicKey: parseText(row, "public_key"),
    ciphertext: parseText(row, "ciphertext"),
    nonce: parseText(row, "nonce"),
    createdAt: parseText(row, "created_at"),
  };
}

async function validateRecord(record: UserIdentityRecord, subject: string): Promise<CryptoKey> {
  try {
    if (
      record.subject !== subject ||
      record.algorithm !== ALGORITHM ||
      record.iterations !== PBKDF2_ITERATIONS ||
      fromBase64(record.salt).byteLength !== 16 ||
      fromBase64(record.nonce).byteLength !== 12 ||
      fromBase64(record.ciphertext).byteLength <= 16 ||
      new Date(record.createdAt).toISOString() !== record.createdAt
    ) {
      throw new Error(INVALID_IDENTITY);
    }
    const key = await crypto.subtle.importKey("spki", fromBase64(record.publicKey), RSA, true, [
      "encrypt",
    ]);
    if ((key.algorithm as RsaHashedKeyAlgorithm).modulusLength !== 2048) {
      throw new Error(INVALID_IDENTITY);
    }
    return key;
  } catch (cause) {
    throw new Error(INVALID_IDENTITY, { cause });
  }
}

function encryptionParams(context: IdentityContext, iv: ArrayBuffer | Uint8Array<ArrayBuffer>) {
  return {
    name: "AES-GCM",
    iv,
    additionalData: new TextEncoder().encode(
      JSON.stringify([
        "password-manager/user-identity",
        context.subject,
        context.salt,
        context.algorithm,
        context.iterations,
        context.publicKey,
        context.createdAt,
      ])
    ),
  };
}

async function protectPrivateKey(
  context: IdentityContext,
  password: IdentityPassword,
  pkcs8: Uint8Array<ArrayBuffer>
) {
  const key = await deriveKey(password, fromBase64(context.salt));
  const nonce = crypto.getRandomValues(new Uint8Array(12));
  const ciphertext = await crypto.subtle.encrypt(encryptionParams(context, nonce), key, pkcs8);
  return { ciphertext: toBase64(ciphertext), nonce: toBase64(nonce) };
}

async function decryptPrivateKey(record: UserIdentityRecord, key: CryptoKey) {
  try {
    return new Uint8Array(
      await crypto.subtle.decrypt(
        encryptionParams(record, fromBase64(record.nonce)),
        key,
        fromBase64(record.ciphertext)
      )
    );
  } catch (cause) {
    throw new IdentityPasswordError(cause);
  }
}

async function importPrivateKey(pkcs8: Uint8Array<ArrayBuffer>): Promise<CryptoKey> {
  try {
    return await crypto.subtle.importKey("pkcs8", pkcs8, RSA, false, ["decrypt"]);
  } catch (cause) {
    throw new Error(INVALID_IDENTITY, { cause });
  }
}

export function openIdentityDatabase(name: string): Promise<Database> {
  return openMigratedDatabase(name, userIdentityMigrations);
}

export async function validateIdentityStage(stage: Database): Promise<void> {
  if (await stage.initialRestoreIsEligible()) {
    throw new Error("This database is not a Password Manager User identity.");
  }
  // Rejects history that does not match the files.
  await migrateDatabase(stage, userIdentityMigrations);
}

/** The first record commits together with the schema. */
async function insertRecord(database: Database, record: UserIdentityRecord, guard?: () => void) {
  const client = database.client();
  try {
    const transaction = await client.transaction();
    try {
      await transaction.migrate(userIdentityMigrations);
      await transaction.executeRaw(
        `INSERT INTO user_identity
         (subject, salt, algorithm, iterations, public_key, ciphertext, nonce, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
        [
          ...dbParams(record.subject, record.salt, record.algorithm),
          { type: "integer", value: String(record.iterations) },
          ...dbParams(record.publicKey, record.ciphertext, record.nonce, record.createdAt),
        ]
      );
      guard?.();
      await transaction.commit();
    } finally {
      transaction.close();
    }
  } finally {
    client.close();
  }
}

async function readRecord(database: Database, subject?: string) {
  if (await database.initialRestoreIsEligible()) return;
  const client = database.client();
  try {
    const [row, extra] = await client.execute("SELECT * FROM user_identity LIMIT 2", (row) => row);
    if (!row || extra) throw new Error(INVALID_IDENTITY);
    const record = parseRecord(row);
    return { record, publicKey: await validateRecord(record, subject ?? record.subject) };
  } finally {
    client.close();
  }
}

async function withIdentityDatabase<T>(
  subject: string,
  action: (database: Database) => Promise<T>
) {
  const name = await userIdentityDatabaseName(subject);
  return navigator.locks.request(name, async () => {
    const database = await openIdentityDatabase(name);
    try {
      return await action(database);
    } finally {
      database.close();
    }
  });
}

/** Read the retained identity record with its public key, without any decryption. */
export function readUserIdentity(
  subject: string
): Promise<{ record: UserIdentityRecord; publicKey: CryptoKey } | undefined> {
  return withIdentityDatabase(subject, (database) => readRecord(database, subject));
}

/** List retained identity records, including identities that have no vaults yet. */
export async function listUserIdentitySubjects(): Promise<string[]> {
  const subjects: string[] = [];
  for (const name of await localIdentityDatabaseNames()) {
    await navigator.locks.request(name, async () => {
      const database = await openIdentityDatabase(name);
      try {
        const identity = await readRecord(database);
        if (!identity) return;
        const { subject } = identity.record;
        if ((await userIdentityDatabaseName(subject)) !== name) throw new Error(INVALID_IDENTITY);
        subjects.push(subject);
      } finally {
        database.close();
      }
    });
  }
  return subjects.sort();
}

async function unlockIdentity(
  existing: Pick<UserIdentity, "record" | "publicKey">,
  key: CryptoKey
): Promise<UserIdentity> {
  const pkcs8 = await decryptPrivateKey(existing.record, key);
  try {
    return { ...existing, privateKey: await importPrivateKey(pkcs8) };
  } finally {
    pkcs8.fill(0);
  }
}

export async function exportIdentityResumeKey(record: UserIdentityRecord, password: CryptoKey) {
  const key = await deriveKey(password, fromBase64(record.salt), true);
  const raw = new Uint8Array(await crypto.subtle.exportKey("raw", key));
  try {
    return toBase64(raw);
  } finally {
    raw.fill(0);
  }
}

export async function resumeUserIdentity(subject: string, encodedKey: string) {
  const existing = await readUserIdentity(subject);
  if (!existing) throw new Error(MISSING_IDENTITY);
  const raw = new Uint8Array(fromBase64(encodedKey));
  try {
    if (raw.byteLength !== 32) throw new Error(INVALID_IDENTITY);
    const key = await crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["decrypt"]);
    return await unlockIdentity(existing, key);
  } finally {
    raw.fill(0);
  }
}

/** Write an identity record only when no record exists for this User. */
export async function writeUserIdentity(record: UserIdentityRecord): Promise<void> {
  await validateRecord(record, record.subject);
  await withIdentityDatabase(record.subject, async (database) => {
    if (await readRecord(database, record.subject)) return;
    await insertRecord(database, record);
  });
}

export function openUserIdentity(
  subject: string,
  password: IdentityPassword,
  create = true,
  guard?: () => void
): Promise<UserIdentity> {
  return withIdentityDatabase(subject, async (database) => {
    const existing = await readRecord(database, subject);
    if (existing) {
      return unlockIdentity(existing, await deriveKey(password, fromBase64(existing.record.salt)));
    }

    if (!create) throw new Error(MISSING_IDENTITY);
    guard?.();
    const pair = await crypto.subtle.generateKey(
      { ...RSA, modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]) },
      true,
      ["encrypt", "decrypt"]
    );
    const context: IdentityContext = {
      subject,
      salt: toBase64(crypto.getRandomValues(new Uint8Array(16))),
      algorithm: ALGORITHM,
      iterations: PBKDF2_ITERATIONS,
      publicKey: toBase64(await crypto.subtle.exportKey("spki", pair.publicKey)),
      createdAt: new Date().toISOString(),
    };
    const pkcs8 = new Uint8Array(await crypto.subtle.exportKey("pkcs8", pair.privateKey));
    try {
      const record = { ...context, ...(await protectPrivateKey(context, password, pkcs8)) };
      const privateKey = await importPrivateKey(pkcs8);
      await insertRecord(database, record, guard);
      return { record, publicKey: pair.publicKey, privateKey };
    } finally {
      pkcs8.fill(0);
    }
  });
}

export async function prepareIdentityPasswordChange(
  subject: string,
  oldPassword: IdentityPassword,
  newPassword: IdentityPassword,
  acceptAlreadyChanged = false
) {
  const existing = await readUserIdentity(subject);
  if (!existing) throw new Error(MISSING_IDENTITY);
  const { record } = existing;
  const salt = fromBase64(record.salt);
  let pkcs8: Uint8Array<ArrayBuffer>;
  try {
    pkcs8 = await decryptPrivateKey(record, await deriveKey(oldPassword, salt));
  } catch (cause) {
    if (!acceptAlreadyChanged || !(cause instanceof IdentityPasswordError)) throw cause;
    await unlockIdentity(existing, await deriveKey(newPassword, salt));
    return;
  }
  try {
    await importPrivateKey(pkcs8);
    const { ciphertext, nonce } = await protectPrivateKey(record, newPassword, pkcs8);
    return (guard?: () => void) =>
      withIdentityDatabase(subject, async (database) => {
        const client = database.client();
        try {
          const tx = await client.transaction();
          try {
            const updated = await tx.execute(
              `UPDATE user_identity SET ciphertext = ?, nonce = ?
           WHERE subject = ? AND ciphertext = ? AND nonce = ? RETURNING subject`,
              (row) => parseText(row, "subject"),
              dbParams(ciphertext, nonce, subject, record.ciphertext, record.nonce)
            );
            if (updated.length !== 1)
              throw new Error(
                "Your master password changed in another tab. Lock and unlock Password Manager, then try again."
              );
            guard?.();
            await tx.commit();
          } catch (cause) {
            await tx.rollback();
            throw cause;
          }
        } finally {
          client.close();
        }
      });
  } finally {
    pkcs8.fill(0);
  }
}

export async function changeUserIdentityPassword(
  subject: string,
  oldPassword: string,
  newPassword: string,
  guard?: () => void
): Promise<void> {
  const change = await prepareIdentityPasswordChange(subject, oldPassword, newPassword);
  await change?.(guard);
}
