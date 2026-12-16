import { Database, type HistoryRecord, type SqlValue } from "@ofsdk/sql";
import { deriveKey, fromBase64, PBKDF2_ITERATIONS, toBase64 } from "./vault/storage/crypto";
import { dbParams, parseText } from "./vault/storage/vault-format";

const ALGORITHM = "PBKDF2-SHA-512";
const RSA = { name: "RSA-OAEP", hash: "SHA-256" };
const INVALID_IDENTITY = "Invalid Password Manager User identity.";
const WRONG_PASSWORD = "Wrong password or damaged User identity private key.";

export const USER_IDENTITY_SCHEMA = `
CREATE TABLE IF NOT EXISTS user_identity (
  subject TEXT PRIMARY KEY,
  salt TEXT NOT NULL,
  algorithm TEXT NOT NULL,
  iterations INTEGER NOT NULL,
  public_key TEXT NOT NULL,
  ciphertext TEXT NOT NULL,
  nonce TEXT NOT NULL,
  created_at TEXT NOT NULL
)`;

export const userIdentityHistoryRecords: HistoryRecord[] = [
  {
    table: "user_identity",
    identity: "subject",
    stable: ["salt", "algorithm", "iterations", "public_key", "created_at"],
    envelope: ["ciphertext", "nonce"],
    resolveBy: ["ciphertext", "nonce"],
  },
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
  return `password-manager-user-identity-${suffix.join("")}`;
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
  password: string,
  pkcs8: Uint8Array<ArrayBuffer>
) {
  const key = await deriveKey(password, fromBase64(context.salt));
  const nonce = crypto.getRandomValues(new Uint8Array(12));
  const ciphertext = await crypto.subtle.encrypt(encryptionParams(context, nonce), key, pkcs8);
  return { ciphertext: toBase64(ciphertext), nonce: toBase64(nonce) };
}

async function decryptPrivateKey(record: UserIdentityRecord, password: string) {
  const key = await deriveKey(password, fromBase64(record.salt));
  try {
    return new Uint8Array(
      await crypto.subtle.decrypt(
        encryptionParams(record, fromBase64(record.nonce)),
        key,
        fromBase64(record.ciphertext)
      )
    );
  } catch (cause) {
    throw new Error(WRONG_PASSWORD, { cause });
  }
}

async function importPrivateKey(pkcs8: Uint8Array<ArrayBuffer>): Promise<CryptoKey> {
  try {
    return await crypto.subtle.importKey("pkcs8", pkcs8, RSA, false, ["decrypt"]);
  } catch (cause) {
    throw new Error(WRONG_PASSWORD, { cause });
  }
}

async function readRecord(database: Database, subject: string) {
  if (!(await database.isSchemaInitialized(USER_IDENTITY_SCHEMA))) return;
  const client = database.client();
  try {
    const [row, extra] = await client.execute("SELECT * FROM user_identity LIMIT 2", (row) => row);
    if (!row || extra) throw new Error(INVALID_IDENTITY);
    const record = parseRecord(row);
    return { record, publicKey: await validateRecord(record, subject) };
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
    const database = await Database.open(name);
    try {
      return await action(database);
    } finally {
      database.close();
    }
  });
}

/** Check one identity record for shape and public key form, without any decryption. */
export function checkUserIdentityRecord(record: UserIdentityRecord): Promise<CryptoKey> {
  return validateRecord(record, record.subject);
}

/** Check that a password decrypts an identity record, without writing anything. */
export async function checkIdentityPassword(record: UserIdentityRecord, password: string) {
  const pkcs8 = await decryptPrivateKey(record, password);
  try {
    await importPrivateKey(pkcs8);
  } finally {
    pkcs8.fill(0);
  }
}

/** Read the retained identity record with its public key, without any decryption. */
export function readUserIdentity(
  subject: string
): Promise<{ record: UserIdentityRecord; publicKey: CryptoKey } | undefined> {
  return withIdentityDatabase(subject, (database) => readRecord(database, subject));
}

/** Write one identity record, replacing any retained record for this User. */
export async function writeUserIdentity(record: UserIdentityRecord, replace = true): Promise<void> {
  await validateRecord(record, record.subject);
  await withIdentityDatabase(record.subject, async (database) => {
    if (!replace && (await readRecord(database, record.subject))) return;
    await database.withSchemaTransaction(USER_IDENTITY_SCHEMA, async (transaction) => {
      await transaction.executeRaw(
        "DELETE FROM user_identity WHERE subject = ?",
        dbParams(record.subject)
      );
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
    });
  });
}

export function openUserIdentity(
  subject: string,
  password: string,
  create = true
): Promise<UserIdentity> {
  return withIdentityDatabase(subject, async (database) => {
    const existing = await readRecord(database, subject);
    if (existing) {
      const pkcs8 = await decryptPrivateKey(existing.record, password);
      try {
        return { ...existing, privateKey: await importPrivateKey(pkcs8) };
      } finally {
        pkcs8.fill(0);
      }
    }

    if (!create) throw new Error("User identity not found on this device.");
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
      await database.withSchemaTransaction(USER_IDENTITY_SCHEMA, async (transaction) => {
        await transaction.executeRaw(
          `INSERT INTO user_identity
           (subject, salt, algorithm, iterations, public_key, ciphertext, nonce, created_at)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
          [
            ...dbParams(subject, record.salt, record.algorithm),
            { type: "integer", value: String(record.iterations) },
            ...dbParams(record.publicKey, record.ciphertext, record.nonce, record.createdAt),
          ]
        );
      });
      return { record, publicKey: pair.publicKey, privateKey };
    } finally {
      pkcs8.fill(0);
    }
  });
}

export function changeUserIdentityPassword(
  subject: string,
  oldPassword: string,
  newPassword: string
): Promise<void> {
  return withIdentityDatabase(subject, async (database) => {
    const existing = await readRecord(database, subject);
    if (!existing) throw new Error("User identity not found.");
    const { record } = existing;
    const pkcs8 = await decryptPrivateKey(record, oldPassword);
    try {
      await importPrivateKey(pkcs8);
      const { ciphertext, nonce } = await protectPrivateKey(record, newPassword, pkcs8);
      const client = database.client();
      try {
        const updated = await client.execute(
          `UPDATE user_identity SET ciphertext = ?, nonce = ?
           WHERE subject = ? AND ciphertext = ? AND nonce = ? RETURNING subject`,
          (row) => parseText(row, "subject"),
          dbParams(ciphertext, nonce, subject, record.ciphertext, record.nonce)
        );
        if (updated.length !== 1) throw new Error("User identity changed. Retry password change.");
      } finally {
        client.close();
      }
    } finally {
      pkcs8.fill(0);
    }
  });
}
