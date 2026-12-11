import { type Database, type DirectPeer, type HistoryRecord, loadDirectReplica } from "@ofsdk/sql";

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
  const name = pairingName(chain);
  const stored = localStorage.getItem(name) === "created";
  const peer = await transport.WebRtcChainPeer[stored ? "open_local" : "create_local"](
    name,
    chain,
    vaultChainProtocol
  );
  try {
    if (!stored) localStorage.setItem(name, "created");
    return new Pairing(chain, peer, transport);
  } catch (cause) {
    peer.free();
    throw cause;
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
    this.key = Array.from(peer.public_key(), (byte) => byte.toString(16).padStart(2, "0")).join("");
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
    const key = Uint8Array.from(remote.key.match(/../g) ?? [], (b) => Number.parseInt(b, 16));
    options.database.registerDirectReplica(
      this.peer,
      this.chain,
      options.records,
      options.validate
    );
    const cancel = new AbortController();
    const approved = this.peer.approve(key);
    const done = this.run(approved, key, this.key < remote.key, cancel.signal, report);
    return {
      detach: async (revoke = false) => {
        cancel.abort();
        try {
          if (revoke) {
            // Do not let an in-flight approval overwrite revocation.
            await approved.catch(() => {});
            await this.peer.revoke(key);
          }
        } finally {
          await done;
        }
        this.close();
      },
    };
  }

  private run(
    approved: Promise<void>,
    key: Uint8Array,
    offerer: boolean,
    signal: AbortSignal,
    report: (status: DirectStatus) => void
  ) {
    return (async () => {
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
        } else if (!offerer || Date.now() >= nextOffer) {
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
        await pause(signal);
      }
    })().catch(() => {
      if (!signal.aborted) report("stopped");
    });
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

function pause(signal: AbortSignal) {
  if (signal.aborted) return Promise.resolve();
  return new Promise<void>((resolve) => {
    const timer = setTimeout(finish, pollInterval);
    function finish() {
      clearTimeout(timer);
      signal.removeEventListener("abort", finish);
      resolve();
    }
    signal.addEventListener("abort", finish, { once: true });
  });
}
