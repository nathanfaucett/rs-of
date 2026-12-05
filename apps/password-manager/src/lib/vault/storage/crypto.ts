export interface VaultMeta {
  id: string;
  salt: string;
  iv: string;
  createdAt: string;
}

export const PBKDF2_ITERATIONS = 600_000;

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
  name: string
): Promise<string> {
  return JSON.stringify({
    version: AUTHENTICATION_VERSION,
    ...(await encrypt(
      key,
      authenticationPlaintext(meta, normalizeVaultName(name)),
      AUTHENTICATION_AAD
    )),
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
