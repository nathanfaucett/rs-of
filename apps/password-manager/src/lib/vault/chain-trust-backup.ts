import { type ApplicationSdk, type Identity, openChainTrustBackup } from "@ofsdk/sdk";
import { loadDirectReplica } from "@ofsdk/sql";
import { type Invitation, pairingName, readInvitation, vaultChainProtocol } from "./direct-sync";
import { deriveKey } from "./storage/crypto";

type Scope = Pick<Identity, "issuer" | "subject" | "application">;
type Revision = Invitation & { revision: string };
const format = "of-vault-chain-trust-1";
const uuid = /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/;
const saltSize = 16;
const nonceSize = 12;
const maxAcl = 256 * 32;

function parameters(scope: Scope, receipt: Revision, iv: Uint8Array<ArrayBuffer>) {
  const additionalData = new TextEncoder().encode(
    JSON.stringify([
      format,
      scope.issuer,
      scope.subject,
      scope.application,
      vaultChainProtocol,
      receipt.chain,
      receipt.key,
      receipt.revision,
    ])
  );
  return { name: "AES-GCM", iv, additionalData };
}

export async function sealTrustRevision(
  scope: Scope,
  invitation: Invitation,
  acl: Uint8Array<ArrayBuffer>,
  phrase: string
) {
  const receipt = { ...invitation, revision: crypto.randomUUID() };
  const salt = crypto.getRandomValues(new Uint8Array(saltSize));
  const nonce = crypto.getRandomValues(new Uint8Array(nonceSize));
  const key = await deriveKey(phrase, salt.buffer);
  const encrypted = new Uint8Array(
    await crypto.subtle.encrypt(parameters(scope, receipt, nonce), key, acl)
  );
  const bytes = new Uint8Array(saltSize + nonceSize + encrypted.length);
  bytes.set(salt);
  bytes.set(nonce, saltSize);
  bytes.set(encrypted, saltSize + nonceSize);
  return { receipt, bytes };
}

export async function openTrustRevision(
  scope: Scope,
  receipt: Revision,
  bytes: Uint8Array,
  phrase: string
) {
  if (bytes.length < saltSize + nonceSize + 16 || bytes.length > saltSize + nonceSize + 16 + maxAcl)
    throw new Error("Invalid backup size.");
  const salt = Uint8Array.from(bytes.subarray(0, saltSize));
  const nonce = Uint8Array.from(bytes.subarray(saltSize, saltSize + nonceSize));
  const ciphertext = Uint8Array.from(bytes.subarray(saltSize + nonceSize));
  const key = await deriveKey(phrase, salt.buffer);
  return new Uint8Array(
    await crypto.subtle.decrypt(parameters(scope, receipt, nonce), key, ciphertext)
  );
}

function parseReceipt(text: string) {
  if (text.length > 1024) throw new Error("Invalid recovery receipt.");
  const value: unknown = JSON.parse(text);
  if (
    !value ||
    typeof value !== "object" ||
    !("format" in value) ||
    value.format !== format ||
    !("invitation" in value) ||
    typeof value.invitation !== "string" ||
    !("revision" in value) ||
    typeof value.revision !== "string" ||
    !uuid.test(value.revision) ||
    !("databaseId" in value) ||
    typeof value.databaseId !== "string" ||
    !uuid.test(value.databaseId)
  )
    throw new Error("Invalid recovery receipt.");
  return {
    ...readInvitation(value.invitation),
    revision: value.revision,
    databaseId: value.databaseId,
  };
}

/** Wraps one explicit action. Login retirement fences both Storage and local restore. */
export async function runChainTrustBackup(
  sdk: ApplicationSdk,
  action: "backup" | "restore",
  input: string,
  phrase: string,
  consent: boolean,
  signal: AbortSignal
) {
  const session = sdk.session;
  const identity = session.identity;
  if (session.status !== "authenticated" || !identity) throw new Error("Sign in first.");
  if (phrase.length < 24 || phrase.length > 256)
    throw new Error("Use a separate long, random recovery phrase.");
  const storage = openChainTrustBackup(sdk, consent);
  const login = new AbortController();
  const unsubscribe = sdk.subscribe((next) => {
    if (next !== session) login.abort();
  });
  const active = AbortSignal.any([signal, login.signal]);
  try {
    const { WebRtcChainPeer } = await loadDirectReplica();
    active.throwIfAborted();
    if (action === "backup") {
      const invitation = readInvitation(input);
      const peer = await WebRtcChainPeer.open_local(
        pairingName(invitation.chain),
        invitation.chain,
        vaultChainProtocol
      );
      let acl: Uint8Array<ArrayBuffer>;
      try {
        if (toHex(peer.public_key()) !== invitation.key)
          throw new Error("Use your own invitation.");
        acl = Uint8Array.from(await peer.backup_approvals());
      } finally {
        peer.free();
      }
      const { bytes, receipt } = await sealTrustRevision(identity, invitation, acl, phrase);
      active.throwIfAborted();
      const databaseId = await storage.upload(receipt.revision, bytes, active);
      return JSON.stringify({
        format,
        invitation: input.trim(),
        revision: receipt.revision,
        databaseId,
      });
    }
    const receipt = parseReceipt(input);
    const bytes = await storage.download(receipt.databaseId, receipt.revision, active);
    const acl = await openTrustRevision(identity, receipt, bytes, phrase);
    active.throwIfAborted();
    const name = pairingName(receipt.chain);
    // Preserve the existing fail-closed marker semantics if a local record is already present.
    const hadMarker = localStorage.getItem(name) === "created";
    if (hadMarker)
      throw new Error("Restore requires a browser profile without trust for this Chain.");
    const previousKey = Uint8Array.from(receipt.key.match(/../g) ?? [], (b) =>
      Number.parseInt(b, 16)
    );
    const peer = await WebRtcChainPeer.restore_local(
      name,
      receipt.chain,
      vaultChainProtocol,
      previousKey,
      acl,
      active
    );
    try {
      localStorage.setItem(name, "created");
      return `of-vault-sync-1:${receipt.chain}:${toHex(peer.public_key())}`;
    } finally {
      peer.free();
    }
  } finally {
    unsubscribe();
  }
}

function toHex(bytes: Uint8Array) {
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}
