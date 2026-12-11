import { hex, type PeerIdentity } from "@ofsdk/sdk";

const IDENTITY_STORAGE_KEY = "logger:peer-identity:v1";

type StoredIdentity = Readonly<{ privateJwk: JsonWebKey; publicKey: string }>;

/**
 * Origin-local File System identity. It is not a peer approval.
 */
export async function loadPeerIdentity(): Promise<PeerIdentity> {
  let stored = readStored();
  if (!stored) {
    const pair = await crypto.subtle.generateKey("Ed25519", true, ["sign", "verify"]);
    const privateJwk = await crypto.subtle.exportKey("jwk", pair.privateKey);
    const publicKey = hex(new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey)));
    stored = { privateJwk, publicKey };
    localStorage.setItem(IDENTITY_STORAGE_KEY, JSON.stringify(stored));
  }
  const privateKey = await crypto.subtle.importKey(
    "jwk",
    stored.privateJwk,
    { name: "Ed25519" },
    false,
    ["sign"]
  );
  return {
    publicKey: stored.publicKey,
    sign: async (bytes) => new Uint8Array(await crypto.subtle.sign("Ed25519", privateKey, bytes)),
  };
}

function readStored(): StoredIdentity | undefined {
  const saved = localStorage.getItem(IDENTITY_STORAGE_KEY);
  if (!saved) return undefined;
  try {
    const parsed = JSON.parse(saved) as StoredIdentity;
    if (typeof parsed.publicKey !== "string" || !parsed.privateJwk) return undefined;
    return parsed;
  } catch {
    return undefined;
  }
}
