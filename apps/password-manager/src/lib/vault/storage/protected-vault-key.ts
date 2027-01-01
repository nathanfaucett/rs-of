import { fromBase64, toBase64 } from "./crypto";

interface VaultContext {
  id: string;
  createdAt: string;
}

const RSA = { name: "RSA-OAEP" };
const RSA_KEY = { name: "RSA-OAEP", hash: "SHA-256" };
const KEY_BYTES = 32;
const CONTEXT_LABEL = "password-manager/vault-key";

function prefix({ id, createdAt }: VaultContext) {
  return new TextEncoder().encode(JSON.stringify([CONTEXT_LABEL, id, createdAt]));
}

/** One vault a wrapped key opens, read from the wrapped key itself. */
export interface WrappedVaultKey {
  id: string;
  createdAt: string;
  vaultKey: Uint8Array<ArrayBuffer>;
}

/**
 * The vault one wrapped key opens, read from its own context prefix. A wrapped key that another
 * identity owns fails closed. The caller erases the returned bytes.
 */
export async function openWrappedVaultKey(
  privateKey: CryptoKey,
  ciphertext: string
): Promise<WrappedVaultKey | undefined> {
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
    if (plaintext.length <= KEY_BYTES) return;
    const header: unknown = JSON.parse(new TextDecoder().decode(plaintext.subarray(0, -KEY_BYTES)));
    if (!Array.isArray(header) || header.length !== 3 || header[0] !== CONTEXT_LABEL) return;
    const [id, createdAt] = header.slice(1) as unknown[];
    if (typeof id !== "string" || typeof createdAt !== "string") return;
    return { id, createdAt, vaultKey: plaintext.slice(-KEY_BYTES) };
  } catch {
    return;
  } finally {
    plaintext.fill(0);
  }
}

/** The vault key for record encryption and decryption. The raw key stays non-extractable. */
export async function openVaultKey(vaultKey: Uint8Array<ArrayBuffer>): Promise<CryptoKey> {
  return crypto.subtle.importKey("raw", vaultKey, "AES-GCM", false, ["encrypt", "decrypt"]);
}

/** One random vault key. The caller keeps it only while the vault is unlocked. */
export function createVaultKey(): Uint8Array<ArrayBuffer> {
  return crypto.getRandomValues(new Uint8Array(KEY_BYTES));
}

/**
 * The protected vault key: the vault key, prefixed by its vault context, encrypted to one
 * User's public key. The context binds the protected key to this vault.
 */
export async function protectVaultKey(
  context: VaultContext,
  publicKey: CryptoKey,
  vaultKey: Uint8Array
): Promise<string> {
  const header = prefix(context);
  const plaintext = new Uint8Array(header.length + vaultKey.length);
  plaintext.set(header);
  plaintext.set(vaultKey, header.length);
  try {
    return toBase64(await crypto.subtle.encrypt(RSA, publicKey, plaintext));
  } finally {
    plaintext.fill(0);
  }
}

async function importMemberPublicKey(memberPublicKey: string): Promise<CryptoKey> {
  let key: CryptoKey;
  try {
    key = await crypto.subtle.importKey("spki", fromBase64(memberPublicKey), RSA_KEY, true, [
      "encrypt",
    ]);
  } catch (cause) {
    throw new Error("This invite is damaged. Revoke it, then invite the person again.", { cause });
  }
  if ((key.algorithm as RsaHashedKeyAlgorithm).modulusLength !== 2048) {
    throw new Error("This invite is damaged. Revoke it, then invite the person again.");
  }
  return key;
}

/** Wraps the vault key for one member, so only that member's password unwraps it. */
export async function wrapVaultKeyToMember(
  context: VaultContext,
  memberPublicKey: string,
  vaultKey: Uint8Array
): Promise<string> {
  const publicKey = await importMemberPublicKey(memberPublicKey);
  return protectVaultKey(context, publicKey, vaultKey);
}

/**
 * The vault key bytes from one protected key row, or nothing when another User or another
 * vault owns that row. The caller erases the returned bytes.
 */
export async function readProtectedVaultKey(
  context: VaultContext,
  privateKey: CryptoKey,
  ciphertext: string
): Promise<Uint8Array<ArrayBuffer> | undefined> {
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
    return plaintext.slice(header.length);
  } finally {
    plaintext.fill(0);
  }
}
