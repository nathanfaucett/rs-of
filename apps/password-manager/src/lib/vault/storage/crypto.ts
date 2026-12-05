export interface VaultMeta {
  id: string;
  salt: string;
  iv: string;
  createdAt: string;
}

export const PBKDF2_ITERATIONS = 600_000;
export const ACCOUNT_KEY_ENVELOPE_VERSION = 1;

export interface AccountKeyEnvelope {
  version: typeof ACCOUNT_KEY_ENVELOPE_VERSION;
  kdf: {
    algorithm: "PBKDF2-SHA-512";
    iterations: typeof PBKDF2_ITERATIONS;
    salt: string;
  };
  wrappedAccountKey: {
    ciphertext: string;
    nonce: string;
  };
}

export function toBase64(buffer: ArrayBuffer | Uint8Array): string {
  const bytes = buffer instanceof Uint8Array ? buffer : new Uint8Array(buffer);
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

export function fromBase64(base64: string): ArrayBuffer {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes.buffer;
}

export async function deriveKey(password: string, salt: ArrayBuffer): Promise<CryptoKey> {
  const material = await crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(password),
    "PBKDF2",
    false,
    ["deriveKey"]
  );
  return crypto.subtle.deriveKey(
    {
      name: "PBKDF2",
      salt,
      iterations: PBKDF2_ITERATIONS,
      hash: "SHA-512",
    },
    material,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"]
  );
}

export async function generateAccountKeyEnvelope(
  wrappingKey: CryptoKey,
  salt: string
): Promise<{ accountKey: CryptoKey; envelope: AccountKeyEnvelope }> {
  const rawAccountKey = crypto.getRandomValues(new Uint8Array(32));
  try {
    const accountKey = await crypto.subtle.importKey(
      "raw",
      rawAccountKey,
      { name: "AES-GCM" },
      false,
      ["encrypt", "decrypt"]
    );
    const nonce = crypto.getRandomValues(new Uint8Array(12));
    const ciphertext = await crypto.subtle.encrypt(
      { name: "AES-GCM", iv: nonce },
      wrappingKey,
      rawAccountKey
    );
    return {
      accountKey,
      envelope: {
        version: ACCOUNT_KEY_ENVELOPE_VERSION,
        kdf: {
          algorithm: "PBKDF2-SHA-512",
          iterations: PBKDF2_ITERATIONS,
          salt,
        },
        wrappedAccountKey: { ciphertext: toBase64(ciphertext), nonce: toBase64(nonce) },
      },
    };
  } finally {
    rawAccountKey.fill(0);
  }
}

export async function unwrapAccountKey(
  wrappingKey: CryptoKey,
  envelope: AccountKeyEnvelope
): Promise<CryptoKey> {
  const rawAccountKey = new Uint8Array(
    await crypto.subtle.decrypt(
      {
        name: "AES-GCM",
        iv: fromBase64(envelope.wrappedAccountKey.nonce),
      },
      wrappingKey,
      fromBase64(envelope.wrappedAccountKey.ciphertext)
    )
  );
  try {
    if (rawAccountKey.byteLength !== 32) {
      throw new Error("Invalid Password Manager account key.");
    }
    return await crypto.subtle.importKey("raw", rawAccountKey, { name: "AES-GCM" }, false, [
      "encrypt",
      "decrypt",
    ]);
  } finally {
    rawAccountKey.fill(0);
  }
}

function hasKeys(value: object, keys: string[]): boolean {
  return Object.keys(value).sort().join(",") === [...keys].sort().join(",");
}

function hasByteLength(value: string, expected: number): boolean {
  const decoded = fromBase64(value);
  return decoded.byteLength === expected && toBase64(decoded) === value;
}

export function parseAccountKeyEnvelope(
  value: unknown,
  expectedSalt: string
): AccountKeyEnvelope | undefined {
  if (value === undefined) return undefined;
  try {
    if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error();
    const envelope = value as {
      version?: unknown;
      kdf?: unknown;
      wrappedAccountKey?: unknown;
    };
    if (
      !hasKeys(envelope, ["version", "kdf", "wrappedAccountKey"]) ||
      envelope.version !== ACCOUNT_KEY_ENVELOPE_VERSION ||
      !envelope.kdf ||
      typeof envelope.kdf !== "object" ||
      Array.isArray(envelope.kdf) ||
      !envelope.wrappedAccountKey ||
      typeof envelope.wrappedAccountKey !== "object" ||
      Array.isArray(envelope.wrappedAccountKey)
    ) {
      throw new Error();
    }
    const kdf = envelope.kdf as {
      algorithm?: unknown;
      iterations?: unknown;
      salt?: unknown;
    };
    const wrappedAccountKey = envelope.wrappedAccountKey as {
      ciphertext?: unknown;
      nonce?: unknown;
    };
    if (
      !hasKeys(kdf, ["algorithm", "iterations", "salt"]) ||
      kdf.algorithm !== "PBKDF2-SHA-512" ||
      kdf.iterations !== PBKDF2_ITERATIONS ||
      kdf.salt !== expectedSalt ||
      typeof kdf.salt !== "string" ||
      !hasByteLength(kdf.salt, 16) ||
      !hasKeys(wrappedAccountKey, ["ciphertext", "nonce"]) ||
      typeof wrappedAccountKey.ciphertext !== "string" ||
      !hasByteLength(wrappedAccountKey.ciphertext, 48) ||
      typeof wrappedAccountKey.nonce !== "string" ||
      !hasByteLength(wrappedAccountKey.nonce, 12)
    ) {
      throw new Error();
    }
    return value as AccountKeyEnvelope;
  } catch {
    throw new Error("Invalid Password Manager account key envelope.");
  }
}

export async function encrypt(
  key: CryptoKey,
  plaintext: string,
  additionalData?: Uint8Array<ArrayBuffer>
): Promise<{ ciphertext: string; nonce: string }> {
  const nonce = crypto.getRandomValues(new Uint8Array(12));
  const encrypted = await crypto.subtle.encrypt(
    {
      name: "AES-GCM",
      iv: nonce,
      ...(additionalData ? { additionalData } : {}),
    },
    key,
    new TextEncoder().encode(plaintext)
  );
  return { ciphertext: toBase64(encrypted), nonce: toBase64(nonce.buffer) };
}

export async function decrypt(
  key: CryptoKey,
  ciphertext: string,
  nonce: string,
  additionalData?: Uint8Array<ArrayBuffer>
): Promise<string> {
  const decrypted = await crypto.subtle.decrypt(
    {
      name: "AES-GCM",
      iv: fromBase64(nonce),
      ...(additionalData ? { additionalData } : {}),
    },
    key,
    fromBase64(ciphertext)
  );
  return new TextDecoder("utf-8", { fatal: true }).decode(decrypted);
}

const AUTHENTICATION_FORMAT = "password-manager/vault-authentication";
const AUTHENTICATION_VERSION = 2;
const AUTHENTICATION_AAD = new TextEncoder().encode(`${AUTHENTICATION_FORMAT}/v2`);

export function normalizeVaultName(name: string): string {
  const normalized = name.trim();
  if (!normalized) throw new Error("Vault name is required.");
  return normalized;
}

function authenticationPlaintext(meta: VaultMeta, name: string): string {
  return JSON.stringify({
    format: AUTHENTICATION_FORMAT,
    version: AUTHENTICATION_VERSION,
    ...meta,
    name,
  });
}

export async function createAuthentication(
  key: CryptoKey,
  meta: VaultMeta,
  name: string,
  accountKeyEnvelope?: AccountKeyEnvelope
): Promise<string> {
  return JSON.stringify({
    version: AUTHENTICATION_VERSION,
    ...(await encrypt(
      key,
      authenticationPlaintext(meta, normalizeVaultName(name)),
      AUTHENTICATION_AAD
    )),
    ...(accountKeyEnvelope ? { accountKeyEnvelope } : {}),
  });
}

export async function verifyAuthentication(
  key: CryptoKey,
  meta: VaultMeta,
  authentication: string
): Promise<string> {
  try {
    const proof = JSON.parse(authentication);
    if (
      proof?.version !== AUTHENTICATION_VERSION ||
      typeof proof.ciphertext !== "string" ||
      typeof proof.nonce !== "string" ||
      fromBase64(proof.nonce).byteLength !== 12
    ) {
      throw new Error("Invalid authentication proof");
    }
    const envelope = JSON.parse(
      await decrypt(key, proof.ciphertext, proof.nonce, AUTHENTICATION_AAD)
    );
    const name = normalizeVaultName(envelope?.name);
    if (
      envelope?.format !== AUTHENTICATION_FORMAT ||
      envelope.version !== AUTHENTICATION_VERSION ||
      envelope.id !== meta.id ||
      envelope.salt !== meta.salt ||
      envelope.iv !== meta.iv ||
      envelope.createdAt !== meta.createdAt ||
      envelope.name !== name
    ) {
      throw new Error("Invalid authentication proof");
    }
    return name;
  } catch {
    throw new Error(
      "Wrong password or damaged vault authentication. Retry with the correct password. If this continues, keep the vault and recover from a backup."
    );
  }
}
