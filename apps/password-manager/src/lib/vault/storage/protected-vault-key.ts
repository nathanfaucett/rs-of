import { fromBase64, toBase64 } from "./crypto";

interface VaultContext {
  id: string;
  createdAt: string;
}

const RSA = { name: "RSA-OAEP" };
const KEY_BYTES = 32;

function prefix({ id, createdAt }: VaultContext) {
  return new TextEncoder().encode(JSON.stringify(["password-manager/vault-key", id, createdAt]));
}

function importVaultKey(raw: Uint8Array<ArrayBuffer>) {
  return crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["encrypt", "decrypt"]);
}

export async function createProtectedVaultKey(context: VaultContext, publicKey: CryptoKey) {
  const header = prefix(context);
  const plaintext = new Uint8Array(header.length + KEY_BYTES);
  plaintext.set(header);
  const raw = crypto.getRandomValues(plaintext.subarray(header.length));
  try {
    const ciphertext = toBase64(await crypto.subtle.encrypt(RSA, publicKey, plaintext));
    return { key: await importVaultKey(raw), ciphertext };
  } finally {
    raw.fill(0);
  }
}

export async function unwrapProtectedVaultKey(
  context: VaultContext,
  privateKey: CryptoKey,
  ciphertext: string
): Promise<CryptoKey | undefined> {
  let plaintext: Uint8Array<ArrayBuffer>;
  try {
    plaintext = new Uint8Array(
      await crypto.subtle.decrypt(RSA, privateKey, fromBase64(ciphertext))
    );
  } catch (cause) {
    if (cause instanceof DOMException && cause.name === "OperationError") return;
    throw cause;
  }
  try {
    const header = prefix(context);
    if (
      plaintext.length !== header.length + KEY_BYTES ||
      !header.every((byte, index) => byte === plaintext[index])
    )
      return;
    return await importVaultKey(plaintext.subarray(header.length));
  } finally {
    plaintext.fill(0);
  }
}
