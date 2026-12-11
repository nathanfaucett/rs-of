import { type Database, type DirectPeer, type HistoryRecord, loadDirectReplica } from "@ofsdk/sql";
import { localVaultCommits } from "./storage/shared-database";

export const vaultChainProtocol = "of/password-manager/encrypted-vault-sql/1";
const invitationPattern =
  /^of-vault-sync-1:([0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}):([0-9a-f]{64})$/;
const attemptTtl = 32_000;
const pollInterval = 1000;
type Transport = Awaited<ReturnType<typeof loadDirectReplica>>;
export type DirectStatus = "waiting" | "connecting" | "syncing" | "synced" | "stopped";
export type Invitation = { chain: string; key: string };

export function readInvitation(value: string): Invitation {
  const match = invitationPattern.exec(value.trim());
  if (!match?.[1] || !match[2]) throw new Error("Invalid vault sync invitation.");
  return { chain: match[1], key: match[2] };
}

export function pairingName(chain: string) {
  return `password-manager:${chain}`;
}

export async function createPairing(chain: string = crypto.randomUUID()): Promise<Pairing> {
  const transport = await loadDirectReplica();
  const peer = await transport.WebRtcChainPeer.open_or_create_local(
    pairingName(chain),
    chain,
    vaultChainProtocol
  );
  return new Pairing(chain, peer, transport);
}

function peerKey(key: string) {
  return Uint8Array.from(key.match(/../g) ?? [], (byte) => Number.parseInt(byte, 16));
}

function keyHex(key: Uint8Array) {
  return Array.from(key, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export async function retryRevoke(local: Invitation, remote: Invitation) {
  const { WebRtcChainPeer } = await loadDirectReplica();
  const peer = await WebRtcChainPeer.open_local(
    pairingName(local.chain),
    local.chain,
    vaultChainProtocol
  );
  try {
    if (keyHex(peer.public_key()) !== local.key) throw new Error("Chain identity changed.");
    await peer.revoke(peerKey(remote.key));
  } finally {
    peer.free();
  }
}

export class Pairing {
  readonly key: string;
  readonly chain: string;
  private readonly peer: DirectPeer;
  private readonly transport: Transport;

  constructor(chain: string, peer: DirectPeer, transport: Transport) {
    this.chain = chain;
    this.peer = peer;
    this.transport = transport;
    this.key = keyHex(peer.public_key());
  }

  get invitation() {
    return `of-vault-sync-1:${this.chain}:${this.key}`;
  }

  close() {
    this.peer.free();
  }

  attach(
    remote: Invitation,
    options: {
      database: Database;
      records: readonly HistoryRecord[];
      validate: (stage: Database) => Promise<void>;
    },
    report: (status: DirectStatus) => void
  ) {
    if (remote.chain !== this.chain || remote.key === this.key)
      throw new Error("Wrong peer invitation.");
    const key = peerKey(remote.key);
    options.database.registerDirectReplica(
      this.peer,
      this.chain,
      options.records,
      options.validate
    );
    const cancel = new AbortController();
    const approved = this.peer.approve(key);
    const { done, request } = this.run(approved, key, this.key < remote.key, cancel, report);
    return {
      request,
      detach: async (revoke = false) => {
        cancel.abort();
        try {
          if (revoke) {
            // Do not let an in-flight approval overwrite revocation.
            await approved.catch(() => {});
            await this.peer.revoke(key);
          }
        } finally {
          try {
            await done;
          } finally {
            this.close();
          }
        }
      },
    };
  }

  private run(
    approved: Promise<void>,
    key: Uint8Array,
    offerer: boolean,
    cancel: AbortController,
    report: (status: DirectStatus) => void
  ) {
    const { signal } = cancel;
    // Keep triggers received during an exchange for the next pass, not a second worker.
    let queued = false;
    let resume: (() => void) | undefined;
    const request = () => {
      if (signal.aborted) return;
      queued = true;
      resume?.();
    };
    localVaultCommits.addEventListener("commit", request, { signal });
    for (const event of ["online", "focus", "pageshow"]) {
      window.addEventListener(event, request, { signal });
    }
    document.addEventListener(
      "visibilitychange",
      () => {
        if (document.visibilityState === "visible") request();
      },
      { signal }
    );

    const done = (async () => {
      await approved;
      let lastOffer: string | undefined;
      let nextOffer = 0;
      let synced = false;
      const status = (next: DirectStatus) => {
        if (!signal.aborted) report(next);
      };
      while (!signal.aborted) {
        if (!navigator.onLine) {
          synced = false;
          status("waiting");
        } else if (queued || !offerer || Date.now() >= nextOffer) {
          queued = false;
          let exchanging = offerer;
          try {
            if (offerer) {
              nextOffer = Date.now() + attemptTtl;
              await this.offer(key, signal, status);
              synced = true;
              status("synced");
            } else {
              const hint = await this.lookup(key);
              if (hint?.offer && lastOffer !== hint.attempt) {
                exchanging = true;
                lastOffer = hint.attempt;
                status("connecting");
                const attempt = await this.transport.WebRtcChainAttempt.gather({}, hint.offer);
                try {
                  signal.throwIfAborted();
                  await this.peer.publish_signal(key, hint.attempt, attempt);
                  signal.throwIfAborted();
                  status("syncing");
                  await this.peer.synchronize(key, this.chain, attempt);
                  synced = true;
                  status("synced");
                } finally {
                  attempt.free();
                }
              } else if (!synced) status("waiting");
            }
          } catch {
            // Rendezvous hints do not prove the other peer's approval or presence.
            if (exchanging || !synced) status("waiting");
          }
        }
        if (!queued || !navigator.onLine) {
          await pause(signal, (finish) => {
            resume = finish;
          });
          resume = undefined;
        }
      }
    })()
      .catch(() => {
        if (!signal.aborted) report("stopped");
      })
      .finally(() => cancel.abort());
    return { done, request };
  }

  private async lookup(key: Uint8Array) {
    const value = await this.peer.lookup_signal(key);
    if (
      value === null ||
      typeof value !== "object" ||
      !("attempt" in value) ||
      typeof value.attempt !== "string"
    )
      return;
    return {
      attempt: value.attempt,
      offer: "offer" in value && typeof value.offer === "string" ? value.offer : undefined,
      answer: "answer" in value && typeof value.answer === "string" ? value.answer : undefined,
    };
  }

  private async offer(
    key: Uint8Array,
    signal: AbortSignal,
    report: (status: DirectStatus) => void
  ) {
    const id = crypto.randomUUID();
    report("connecting");
    const attempt = await this.transport.WebRtcChainAttempt.gather({});
    try {
      signal.throwIfAborted();
      await this.peer.publish_signal(key, id, attempt);
      report("waiting");
      const deadline = Date.now() + 24_000;
      while (!signal.aborted && navigator.onLine && Date.now() < deadline) {
        const hint = await this.lookup(key);
        if (hint?.attempt === id && hint.answer) {
          signal.throwIfAborted();
          report("syncing");
          await this.peer.synchronize(key, this.chain, attempt, hint.answer);
          return;
        }
        await pause(signal);
      }
      throw new Error("Direct sync attempt ended.");
    } finally {
      attempt.free();
    }
  }
}

function pause(signal: AbortSignal, onWait?: (resume: () => void) => void) {
  if (signal.aborted) return Promise.resolve();
  return new Promise<void>((resolve) => {
    const timer = setTimeout(finish, pollInterval);
    function finish() {
      clearTimeout(timer);
      signal.removeEventListener("abort", finish);
      resolve();
    }
    signal.addEventListener("abort", finish, { once: true });
    onWait?.(finish);
  });
}
