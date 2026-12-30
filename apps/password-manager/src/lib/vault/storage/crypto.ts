import { PBKDF2_ITERATIONS } from "./kdf.ts";

export { PBKDF2_ITERATIONS };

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

export async function importPassword(password: string): Promise<CryptoKey> {
  const bytes = new TextEncoder().encode(password);
  try {
    return await crypto.subtle.importKey("raw", bytes, "PBKDF2", false, ["deriveKey"]);
  } finally {
    bytes.fill(0);
  }
}

export async function deriveKey(
  password: string | CryptoKey,
  salt: ArrayBuffer,
  extractable = false
): Promise<CryptoKey> {
  const material = typeof password === "string" ? await importPassword(password) : password;
  return crypto.subtle.deriveKey(
    {
      name: "PBKDF2",
      salt,
      iterations: PBKDF2_ITERATIONS,
      hash: "SHA-512",
    },
    material,
    { name: "AES-GCM", length: 256 },
    extractable,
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

export function normalizeVaultName(name: string): string {
  const normalized = name.trim();
  if (!normalized) throw new Error("Vault name is required.");
  return normalized;
}
