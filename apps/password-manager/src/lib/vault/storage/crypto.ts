export interface VaultMeta {
  id: string;
  salt: string;
  iv: string;
  createdAt: string;
}

export const PBKDF2_ITERATIONS = 600_000;
export const LEGACY_ACCOUNT_KEY_ENVELOPE_VERSION = 1;
export const ACCOUNT_KEY_ENVELOPE_VERSION = 2;

export interface AsymmetricKeyEnvelope {
  publicKey: string;
  encryptedPrivateKey: {
    ciphertext: string;
    nonce: string;
  };
}

export interface AccountKeyEnvelope {
  version: typeof LEGACY_ACCOUNT_KEY_ENVELOPE_VERSION | typeof ACCOUNT_KEY_ENVELOPE_VERSION;
  context?: VaultMeta;
  kdf: {
    algorithm: "PBKDF2-SHA-512";
    iterations: typeof PBKDF2_ITERATIONS;
    salt: string;
  };
  wrappedAccountKey: {
    ciphertext: string;
    nonce: string;
  };
  asymmetricKeys?: AsymmetricKeyEnvelope;
}

export function accountKeyAdditionalData(context: VaultMeta): Uint8Array<ArrayBuffer> {
  return new TextEncoder().encode(
    JSON.stringify([
      "password-manager/account-key",
      ACCOUNT_KEY_ENVELOPE_VERSION,
      context.id,
      context.salt,
      context.iv,
      context.createdAt,
    ])
  );
}

export function accountPrivateKeyAdditionalData(
  context: VaultMeta,
  publicKey: string
): Uint8Array<ArrayBuffer> {
  return new TextEncoder().encode(
    JSON.stringify([
      "password-manager/account-private-key",
      ACCOUNT_KEY_ENVELOPE_VERSION,
      context.id,
      context.salt,
      context.iv,
      context.createdAt,
      publicKey,
    ])
  );
}

function sameVaultMeta(left: VaultMeta, right: VaultMeta): boolean {
  return (
    left.id === right.id &&
    left.salt === right.salt &&
    left.iv === right.iv &&
    left.createdAt === right.createdAt
  );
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
  context: VaultMeta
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
      { name: "AES-GCM", iv: nonce, additionalData: accountKeyAdditionalData(context) },
      wrappingKey,
      rawAccountKey
    );
    return {
      accountKey,
      envelope: {
        version: ACCOUNT_KEY_ENVELOPE_VERSION,
        context: { ...context },
        kdf: {
          algorithm: "PBKDF2-SHA-512",
          iterations: PBKDF2_ITERATIONS,
          salt: context.salt,
        },
        wrappedAccountKey: { ciphertext: toBase64(ciphertext), nonce: toBase64(nonce) },
      },
    };
  } finally {
    rawAccountKey.fill(0);
  }
}

export async function generateAccountAsymmetricKeyPair(
  accountKey: CryptoKey,
  context: VaultMeta
): Promise<{ envelope: AsymmetricKeyEnvelope; privateKey: CryptoKey }> {
  const keyPair = (await crypto.subtle.generateKey(
    {
      name: "RSA-OAEP",
      modulusLength: 2048,
      publicExponent: new Uint8Array([1, 0, 1]),
      hash: "SHA-256",
    },
    true,
    ["encrypt", "decrypt"]
  )) as CryptoKeyPair;
  const publicKey = toBase64(await crypto.subtle.exportKey("spki", keyPair.publicKey));
  const pkcs8 = new Uint8Array(await crypto.subtle.exportKey("pkcs8", keyPair.privateKey));
  try {
    const nonce = crypto.getRandomValues(new Uint8Array(12));
    const ciphertext = await crypto.subtle.encrypt(
      {
        name: "AES-GCM",
        iv: nonce,
        additionalData: accountPrivateKeyAdditionalData(context, publicKey),
      },
      accountKey,
      pkcs8
    );
    const privateKey = await crypto.subtle.importKey(
      "pkcs8",
      pkcs8,
      { name: "RSA-OAEP", hash: "SHA-256" },
      false,
      ["decrypt"]
    );
    return {
      envelope: {
        publicKey,
        encryptedPrivateKey: { ciphertext: toBase64(ciphertext), nonce: toBase64(nonce) },
      },
      privateKey,
    };
  } finally {
    pkcs8.fill(0);
  }
}

async function decryptPrivateKeyBytes(
  accountKey: CryptoKey,
  envelope: AsymmetricKeyEnvelope,
  context: VaultMeta | undefined,
  version: AccountKeyEnvelope["version"]
): Promise<Uint8Array<ArrayBuffer>> {
  const algorithm = {
    name: "AES-GCM",
    iv: fromBase64(envelope.encryptedPrivateKey.nonce),
  };
  if (version === ACCOUNT_KEY_ENVELOPE_VERSION) {
    if (!context) throw new Error("Missing Password Manager account key context.");
    return new Uint8Array(
      await crypto.subtle.decrypt(
        {
          ...algorithm,
          additionalData: accountPrivateKeyAdditionalData(context, envelope.publicKey),
        },
        accountKey,
        fromBase64(envelope.encryptedPrivateKey.ciphertext)
      )
    );
  }
  return new Uint8Array(
    await crypto.subtle.decrypt(
      algorithm,
      accountKey,
      fromBase64(envelope.encryptedPrivateKey.ciphertext)
    )
  );
}

async function encryptPrivateKeyBytes(
  accountKey: CryptoKey,
  pkcs8: Uint8Array<ArrayBuffer>,
  context: VaultMeta,
  publicKey: string
): Promise<AsymmetricKeyEnvelope["encryptedPrivateKey"]> {
  const nonce = crypto.getRandomValues(new Uint8Array(12));
  const ciphertext = await crypto.subtle.encrypt(
    {
      name: "AES-GCM",
      iv: nonce,
      additionalData: accountPrivateKeyAdditionalData(context, publicKey),
    },
    accountKey,
    pkcs8
  );
  return { ciphertext: toBase64(ciphertext), nonce: toBase64(nonce) };
}

export async function unwrapAccountPrivateKey(
  accountKey: CryptoKey,
  envelope: AsymmetricKeyEnvelope,
  context: VaultMeta | undefined,
  version: AccountKeyEnvelope["version"]
): Promise<CryptoKey> {
  const pkcs8 = await decryptPrivateKeyBytes(accountKey, envelope, context, version);
  try {
    return await crypto.subtle.importKey(
      "pkcs8",
      pkcs8,
      { name: "RSA-OAEP", hash: "SHA-256" },
      false,
      ["decrypt"]
    );
  } finally {
    pkcs8.fill(0);
  }
}

export async function validateAccountKeyEnvelope(envelope: AccountKeyEnvelope): Promise<void> {
  const parsed = parseAccountKeyEnvelope(envelope, envelope.kdf.salt);
  if (!parsed?.asymmetricKeys) return;
  try {
    const publicKey = await crypto.subtle.importKey(
      "spki",
      fromBase64(parsed.asymmetricKeys.publicKey),
      { name: "RSA-OAEP", hash: "SHA-256" },
      false,
      ["encrypt"]
    );
    const algorithm = publicKey.algorithm as RsaHashedKeyAlgorithm;
    if (algorithm.modulusLength < 2048 || algorithm.hash.name !== "SHA-256") throw new Error();
  } catch {
    throw new Error("Invalid Password Manager account key envelope.");
  }
}

async function unwrapAccountKeyBytes(
  wrappingKey: CryptoKey,
  envelope: AccountKeyEnvelope,
  expectedContext?: VaultMeta
): Promise<Uint8Array<ArrayBuffer>> {
  const context = envelope.version === ACCOUNT_KEY_ENVELOPE_VERSION ? envelope.context : undefined;
  if (
    envelope.version === ACCOUNT_KEY_ENVELOPE_VERSION &&
    (!context || (expectedContext && !sameVaultMeta(context, expectedContext)))
  ) {
    throw new Error("Invalid Password Manager account key context.");
  }
  return new Uint8Array(
    await crypto.subtle.decrypt(
      {
        name: "AES-GCM",
        iv: fromBase64(envelope.wrappedAccountKey.nonce),
        ...(context ? { additionalData: accountKeyAdditionalData(context) } : {}),
      },
      wrappingKey,
      fromBase64(envelope.wrappedAccountKey.ciphertext)
    )
  );
}

export async function unwrapAccountKey(
  wrappingKey: CryptoKey,
  envelope: AccountKeyEnvelope,
  expectedContext?: VaultMeta
): Promise<CryptoKey> {
  const rawAccountKey = await unwrapAccountKeyBytes(wrappingKey, envelope, expectedContext);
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

export async function validateAccountKeyPair(
  accountKey: CryptoKey,
  envelope: AccountKeyEnvelope,
  context: VaultMeta
): Promise<CryptoKey> {
  await validateAccountKeyEnvelope(envelope);
  const asymmetricKeys = envelope.asymmetricKeys;
  if (!asymmetricKeys) throw new Error("Missing Password Manager account key pair.");
  if (envelope.version === ACCOUNT_KEY_ENVELOPE_VERSION) {
    const envelopeContext = envelope.context;
    if (!envelopeContext || !sameVaultMeta(envelopeContext, context)) {
      throw new Error("Invalid Password Manager account key context.");
    }
  }
  const publicKey = await crypto.subtle.importKey(
    "spki",
    fromBase64(asymmetricKeys.publicKey),
    { name: "RSA-OAEP", hash: "SHA-256" },
    false,
    ["encrypt"]
  );
  const privateKey = await unwrapAccountPrivateKey(
    accountKey,
    asymmetricKeys,
    envelope.version === ACCOUNT_KEY_ENVELOPE_VERSION ? envelope.context : context,
    envelope.version
  );
  const challenge = crypto.getRandomValues(new Uint8Array(32));
  const ciphertext = await crypto.subtle.encrypt({ name: "RSA-OAEP" }, publicKey, challenge);
  const plaintext = new Uint8Array(
    await crypto.subtle.decrypt({ name: "RSA-OAEP" }, privateKey, ciphertext)
  );
  if (
    plaintext.length !== challenge.length ||
    !plaintext.every((byte, index) => byte === challenge[index])
  ) {
    throw new Error("Password Manager account public and private keys do not match.");
  }
  return privateKey;
}

export async function rewrapAccountKeyEnvelope(
  oldWrappingKey: CryptoKey,
  newWrappingKey: CryptoKey,
  accountKey: CryptoKey,
  envelope: AccountKeyEnvelope,
  context: VaultMeta,
  replacementAsymmetricKeys?: AsymmetricKeyEnvelope
): Promise<AccountKeyEnvelope> {
  const rawAccountKey = await unwrapAccountKeyBytes(oldWrappingKey, envelope, context);
  try {
    let asymmetricKeys = replacementAsymmetricKeys ?? envelope.asymmetricKeys;
    if (!asymmetricKeys) throw new Error("Missing Password Manager account key pair.");
    if (envelope.version === LEGACY_ACCOUNT_KEY_ENVELOPE_VERSION && !replacementAsymmetricKeys) {
      const pkcs8 = await decryptPrivateKeyBytes(
        accountKey,
        asymmetricKeys,
        undefined,
        envelope.version
      );
      try {
        asymmetricKeys = {
          publicKey: asymmetricKeys.publicKey,
          encryptedPrivateKey: await encryptPrivateKeyBytes(
            accountKey,
            pkcs8,
            context,
            asymmetricKeys.publicKey
          ),
        };
      } finally {
        pkcs8.fill(0);
      }
    }
    const nonce = crypto.getRandomValues(new Uint8Array(12));
    const ciphertext = await crypto.subtle.encrypt(
      { name: "AES-GCM", iv: nonce, additionalData: accountKeyAdditionalData(context) },
      newWrappingKey,
      rawAccountKey
    );
    return {
      version: ACCOUNT_KEY_ENVELOPE_VERSION,
      context: { ...context },
      kdf: {
        algorithm: "PBKDF2-SHA-512",
        iterations: PBKDF2_ITERATIONS,
        salt: context.salt,
      },
      wrappedAccountKey: { ciphertext: toBase64(ciphertext), nonce: toBase64(nonce) },
      asymmetricKeys,
    };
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

function hasMinimumByteLength(value: string, minimum: number): boolean {
  const decoded = fromBase64(value);
  return decoded.byteLength >= minimum && toBase64(decoded) === value;
}

export function parseAccountKeyEnvelope(
  value: unknown,
  expectedSalt: string,
  expectedContext?: VaultMeta
): AccountKeyEnvelope | undefined {
  if (value === undefined) return undefined;
  try {
    if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error();
    const envelope = value as {
      version?: unknown;
      context?: unknown;
      kdf?: unknown;
      wrappedAccountKey?: unknown;
      asymmetricKeys?: unknown;
    };
    const isCurrent = envelope.version === ACCOUNT_KEY_ENVELOPE_VERSION;
    const hasAsymmetricKeys = Object.hasOwn(envelope, "asymmetricKeys");
    const expectedKeys = isCurrent
      ? ["version", "context", "kdf", "wrappedAccountKey", "asymmetricKeys"]
      : hasAsymmetricKeys
        ? ["version", "kdf", "wrappedAccountKey", "asymmetricKeys"]
        : ["version", "kdf", "wrappedAccountKey"];
    if (
      !hasKeys(envelope, expectedKeys) ||
      (envelope.version !== LEGACY_ACCOUNT_KEY_ENVELOPE_VERSION && !isCurrent) ||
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
    if (isCurrent) {
      if (
        !envelope.context ||
        typeof envelope.context !== "object" ||
        Array.isArray(envelope.context)
      ) {
        throw new Error();
      }
      const context = envelope.context as {
        id?: unknown;
        salt?: unknown;
        iv?: unknown;
        createdAt?: unknown;
      };
      if (
        !hasKeys(context, ["id", "salt", "iv", "createdAt"]) ||
        typeof context.id !== "string" ||
        typeof context.salt !== "string" ||
        context.salt !== expectedSalt ||
        !hasByteLength(context.salt, 16) ||
        typeof context.iv !== "string" ||
        !hasByteLength(context.iv, 12) ||
        typeof context.createdAt !== "string" ||
        !context.createdAt ||
        Number.isNaN(Date.parse(context.createdAt))
      ) {
        throw new Error();
      }
      if (expectedContext && !sameVaultMeta(context as unknown as VaultMeta, expectedContext)) {
        throw new Error();
      }
    }
    if (hasAsymmetricKeys) {
      const asymmetricKeys = envelope.asymmetricKeys;
      if (
        !asymmetricKeys ||
        typeof asymmetricKeys !== "object" ||
        Array.isArray(asymmetricKeys) ||
        !hasKeys(asymmetricKeys, ["publicKey", "encryptedPrivateKey"])
      ) {
        throw new Error();
      }
      const keys = asymmetricKeys as {
        publicKey?: unknown;
        encryptedPrivateKey?: unknown;
      };
      if (
        typeof keys.publicKey !== "string" ||
        !hasMinimumByteLength(keys.publicKey, 294) ||
        !keys.encryptedPrivateKey ||
        typeof keys.encryptedPrivateKey !== "object" ||
        Array.isArray(keys.encryptedPrivateKey)
      ) {
        throw new Error();
      }
      const encryptedPrivateKey = keys.encryptedPrivateKey as {
        ciphertext?: unknown;
        nonce?: unknown;
      };
      if (
        !hasKeys(encryptedPrivateKey, ["ciphertext", "nonce"]) ||
        typeof encryptedPrivateKey.ciphertext !== "string" ||
        !hasMinimumByteLength(encryptedPrivateKey.ciphertext, 16) ||
        typeof encryptedPrivateKey.nonce !== "string" ||
        !hasByteLength(encryptedPrivateKey.nonce, 12)
      ) {
        throw new Error();
      }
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
