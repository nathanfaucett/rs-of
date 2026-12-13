import { JsSqlSyncTransport, SqlHistoryRole, type SqlPublication } from "../pkg/ofdb_sql_wasm.js";
import type { Database, HistoryRecord } from "./database.js";

export interface DirectReplicaConnection {
  readonly role: "initiator" | "responder";
  readonly closed: AbortSignal;
  canApply(): boolean;
  send(frame: Uint8Array): Promise<void>;
  receive(): Promise<Uint8Array>;
  close(): void;
}

export interface DirectReplicaOptions {
  scope: string;
  peerKey: string;
  records: readonly HistoryRecord[];
  validate(stage: Database): Promise<unknown>;
}

interface Destination {
  pin(): Promise<Database>;
  empty(): Promise<Database>;
  publish(stage: Database, tuple: string | undefined, active: () => boolean): Promise<void>;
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
    const route = "of/sql/direct-replica/1";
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
          async open(_id, intent, pub) {
            if (intent === "sync") throw invalid();
            await control(intent, pub && tuple(pub));
            return {
              send,
              receive,
              failure: () => undefined,
              close() {},
              async receipt() {
                const value = await result();
                if (intent === "pull") return revision(value);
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
        const [op, publication] = await read();
        if (op === "done") {
          await control("ok");
          break;
        }
        if (op === "resolve") {
          await control("ok", await dest.resolve(JSON.stringify(publication), active));
          continue;
        }
        if (op !== "pull" && op !== "publish" && op !== "upload") throw invalid();
        if (op === "publish" && !publication) throw invalid();
        const stage = op === "pull" ? await dest.pin() : await dest.empty();
        try {
          const pinned = op === "pull" ? await stage.historyRevision() : undefined;
          const transport = new JsSqlSyncTransport({ send, receive });
          try {
            (await stage.synchronizeHistory(transport, SqlHistoryRole.Responder, active)).free();
          } finally {
            transport.free();
          }
          if (pinned) {
            await control("ok", [...pinned]);
            continue;
          }
          const before = await stage.historyRevision();
          await options.validate(stage);
          if (!(await stage.historyRevision()).every((n, i) => n === before[i])) throw invalid();
          await dest.publish(
            stage,
            op === "publish" ? JSON.stringify(publication) : undefined,
            active
          );
          await control("ok");
        } finally {
          stage.close();
        }
      }
    } else throw invalid();
  } catch (error) {
    connection.close();
    throw error;
  }
}
