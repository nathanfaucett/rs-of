import { expect, test } from "vitest";
import { openTrustRevision, sealTrustRevision } from "./chain-trust-backup";

const origin = { issuer: "https://issuer.example", application: "vault", subject: "alice" };
const invitation = {
  chain: "01890f4e-7c00-4000-8000-000000000001",
  key: "ab".repeat(32),
};
const phrase = "this is a separate synthetic recovery phrase";

test("accepts only the selected revision in the same account and Chain", async () => {
  const first = await sealTrustRevision(origin, invitation, new Uint8Array(32).fill(1), phrase);
  const latest = await sealTrustRevision(origin, invitation, new Uint8Array(32).fill(2), phrase);
  await expect(openTrustRevision(origin, latest.receipt, latest.bytes, phrase)).resolves.toEqual(
    new Uint8Array(32).fill(2)
  );
  await expect(openTrustRevision(origin, latest.receipt, first.bytes, phrase)).rejects.toThrow();
  const tampered = latest.bytes.slice();
  tampered[30] = (tampered[30] ?? 0) ^ 1;
  await expect(openTrustRevision(origin, latest.receipt, tampered, phrase)).rejects.toThrow();
  await expect(
    openTrustRevision({ ...origin, subject: "bob" }, latest.receipt, latest.bytes, phrase)
  ).rejects.toThrow();
  await expect(
    openTrustRevision(origin, { ...latest.receipt, key: "cd".repeat(32) }, latest.bytes, phrase)
  ).rejects.toThrow();
});

// biome-ignore lint/complexity/useLiteralKeys: Vite exposes this flag via an index signature.
test.runIf(import.meta.env["VITE_DIRECT_VAULT_SYNC"] === "1")(
  "restores the browser ACL with a fresh key and refuses to overwrite any local trust",
  async () => {
    const { loadDirectReplica } = await import("@ofsdk/sql");
    const { WebRtcChainPeer: Peer } = await loadDirectReplica();
    const chain = crypto.randomUUID();
    const source = `test-source:${chain}`;
    const remote = `test-remote:${chain}`;
    const destination = `test-destination:${chain}`;
    const protocol = "test/vault";
    const [a, b] = await Promise.all([
      Peer.create_local(source, chain, protocol),
      Peer.create_local(remote, chain, protocol),
    ]);
    const oldKey = a.public_key();
    const approved = b.public_key();
    try {
      await a.approve(approved);
      const acl = await a.backup_approvals();
      expect(acl).toEqual(approved);
      const canceled = AbortSignal.abort();
      await expect(
        Peer.restore_local(destination, chain, protocol, oldKey, acl, canceled)
      ).rejects.toThrow();
      const signal = new AbortController().signal;
      const restored = await Peer.restore_local(destination, chain, protocol, oldKey, acl, signal);
      const freshKey = restored.public_key();
      expect(freshKey).not.toEqual(oldKey);
      restored.free();
      await expect(
        Peer.restore_local(destination, chain, protocol, oldKey, acl, signal)
      ).rejects.toThrow();
      const reopened = await Peer.open_local(destination, chain, protocol);
      try {
        expect(reopened.public_key()).toEqual(freshKey);
        expect(await reopened.backup_approvals()).toEqual(approved);
      } finally {
        reopened.free();
      }
    } finally {
      a.free();
      b.free();
    }
  }
);

// biome-ignore lint/complexity/useLiteralKeys: Vite exposes this flag via an index signature.
test.runIf(import.meta.env["VITE_DIRECT_VAULT_SYNC"] === "1")(
  "pairing opens committed identity without a localStorage marker",
  async () => {
    const { createPairing, pairingName } = await import("./direct-sync");
    const first = await createPairing();
    const { chain, key } = first;
    await expect(createPairing(chain)).rejects.toThrow("open in another handle");
    first.close();
    localStorage.removeItem(pairingName(chain));
    const reopened = await createPairing(chain);
    try {
      expect(reopened.key).toBe(key);
    } finally {
      reopened.close();
    }
    const name = pairingName(chain);
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open("of-chain-trust");
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    try {
      await new Promise<void>((resolve, reject) => {
        const write = db.transaction("local-trust", "readwrite");
        write.objectStore("local-trust").put(null, name);
        write.oncomplete = () => resolve();
        write.onabort = () => reject(write.error);
      });
      await expect(createPairing(chain)).rejects.toThrow();
      const stored = await new Promise<unknown>((resolve, reject) => {
        const read = db.transaction("local-trust").objectStore("local-trust").get(name);
        read.onsuccess = () => resolve(read.result);
        read.onerror = () => reject(read.error);
      });
      expect(stored).toBeNull();
    } finally {
      db.close();
    }
  }
);
