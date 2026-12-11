export type PeerIdentity = Readonly<{
  /** Lowercase hex of the raw 32-byte Ed25519 public key. */
  publicKey: string;
  sign(bytes: Uint8Array<ArrayBuffer>): Promise<Uint8Array<ArrayBuffer>>;
}>;

export function hex(bytes: Uint8Array): string {
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

function fromHex(value: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(value.match(/../g) ?? [], (byte) => Number.parseInt(byte, 16));
}

export function isPeerKey(value: unknown): value is string {
  return typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
}

export async function verifyPeerSignature(
  key: string,
  bytes: Uint8Array<ArrayBuffer>,
  signature: unknown
): Promise<boolean> {
  if (!isPeerKey(key) || typeof signature !== "string" || !/^[0-9a-f]{128}$/.test(signature)) {
    return false;
  }
  try {
    const publicKey = await crypto.subtle.importKey("raw", fromHex(key), "Ed25519", false, [
      "verify",
    ]);
    return await crypto.subtle.verify("Ed25519", publicKey, fromHex(signature), bytes);
  } catch {
    return false;
  }
}
