import type { SqlPublication } from "../pkg/ofdb_sql_wasm.js";
import type { Database, HistoryRecord } from "./database.js";
import type { SyncRole, SyncTransport } from "./sync.js";

export interface DirectReplicaConnection extends SyncTransport {
  readonly role: SyncRole;
  readonly closed: AbortSignal;
  close(): void;
}

export interface DirectReplicaOptions {
  scope: string;
  peerKey: string;
  records: readonly HistoryRecord[];
  /** Upgrades a private copy of an older peer's history. The initiator runs it. */
  migrate?(remote: Database): Promise<unknown>;
  validate(stage: Database): Promise<unknown>;
}

interface Destination {
  serve(
    transport: SyncTransport,
    peer: string,
    agreed: Uint8Array | undefined
  ): Promise<Uint8Array>;
  receive(transport: SyncTransport, peer: string, tuple: string | undefined): Promise<void>;
  resolve(tuple: string, active: () => boolean): Promise<boolean>;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });
const invalid = () => new Error("Invalid direct SQL replica operation");
function tuple(publication: SqlPublication) {
  return {
    operation: publication.operation,
    expected: [...publication.expected],
    candidate: [...publication.candidate],
  };
}
function revision(value: unknown): Uint8Array {
  if (
    !Array.isArray(value) ||
    value.length !== 32 ||
    !value.every((n) => Number.isInteger(n) && n >= 0 && n <= 255)
  )
    throw invalid();
  return Uint8Array.from(value);
}

export async function directReplica(
  db: Database,
  connection: DirectReplicaConnection,
  options: DirectReplicaOptions,
  dest: Destination
): Promise<void> {
  const active = () => !connection.closed.aborted && connection.canApply();
  function check() {
    if (!active()) throw new Error("Direct SQL replica closed");
  }
  const send = (frame: Uint8Array) => {
    check();
    return connection.send(frame);
  };
  async function receive() {
    check();
    const frame = await connection.receive();
    check();
    return frame;
  }
  function control(...parts: unknown[]) {
    const bytes = encoder.encode(JSON.stringify(parts));
    if (bytes.length > 4096) throw invalid();
    return send(bytes);
  }
  async function read(frame = receive()): Promise<unknown[]> {
    const bytes = await frame;
    if (bytes.length > 4096) throw invalid();
    const parts: unknown = JSON.parse(decoder.decode(bytes));
    if (!Array.isArray(parts)) throw invalid();
    return parts;
  }
  async function result() {
    const [op, value] = await read();
    if (op !== "ok") throw invalid();
    return value;
  }
  try {
    if (!options.scope || !options.peerKey) throw invalid();
    const route = "of/sql/direct-replica/2";
    if (connection.role === "initiator") {
      await control(route, options.scope);
      await result();
      await db.syncReplica(
        {
          active,
          locate: async () => options.scope,
          async resolve(_id, pub) {
            await control("resolve", tuple(pub));
            const value = await result();
            if (typeof value !== "boolean") throw invalid();
            return value;
          },
          async open(_id, intent, pub, checkpoint) {
            const agreed = checkpoint?.agreed && [...checkpoint.agreed];
            await control(intent, pub ? tuple(pub) : agreed);
            return {
              send,
              receive,
              failure: () => undefined,
              close() {},
              async receipt() {
                const value = await result();
                if (intent === "pull") return { revision: revision(value), cursor: undefined };
                if (value !== undefined) throw invalid();
                return undefined;
              },
            };
          },
        },
        {
          ...options,
          scope: JSON.stringify([route, options.scope, options.peerKey]),
          login: options.peerKey,
          established: undefined,
          directPeer: true,
        }
      );
      check();
      // Once delivered, the terminal acknowledgment needs no further I/O or apply checks.
      const [, [ack, ...extra]] = await Promise.all([control("done"), read(connection.receive())]);
      if (ack !== "ok" || extra.length) throw invalid();
      connection.close();
    } else if (connection.role === "responder") {
      const [protocol, scope] = await read();
      if (protocol !== route || scope !== options.scope) throw invalid();
      await control("ok");
      for (;;) {
        const [op, detail] = await read();
        if (op === "done") {
          await control("ok");
          break;
        }
        if (op === "resolve") {
          await control("ok", await dest.resolve(JSON.stringify(detail), active));
          continue;
        }
        if (op !== "pull" && op !== "publish" && op !== "upload") throw invalid();
        if (op === "publish" && !detail) throw invalid();
        const transport = { send, receive, canApply: active };
        if (op === "pull") {
          const agreed = detail ? revision(detail) : undefined;
          await control("ok", [...(await dest.serve(transport, options.peerKey, agreed))]);
        } else {
          const publication = op === "publish" ? JSON.stringify(detail) : undefined;
          await dest.receive(transport, options.peerKey, publication);
          await control("ok");
        }
      }
    } else throw invalid();
  } catch (error) {
    connection.close();
    throw error;
  }
}
