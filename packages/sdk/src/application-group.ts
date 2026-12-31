import { Database } from "@ofsdk/sql";
import { appName } from "./app-names.js";
import {
  checkGroupHistory,
  groupMigrations,
  groupRecords,
  groupValidator,
  groupWriter,
  migrateGroup,
  readGroup,
} from "./device-group.js";
import { PeerApprovals } from "./peer-approvals.js";
import type { PeerConnection } from "./peer-frames.js";
import type { PeerRoom } from "./peer-store.js";

function database(app: string, room: PeerRoom) {
  return Database.open(appName(app, "group", room.revision));
}

export async function editGroup(
  app: string,
  room: PeerRoom,
  self: string,
  key: string,
  action: "create" | "add" | "remove"
) {
  const db = await database(app, room);
  try {
    if (action !== "create" && (await db.initialRestoreIsEligible())) return false;
    const client = db.client();
    try {
      await client.withTransaction(async (tx) => {
        await tx.migrate(groupMigrations);
        const group = await readGroup(tx, "application");
        const writer = groupWriter(tx, "application");
        if (action !== "create" && !group.trusted.has(self))
          throw new Error("This device is no longer a member.");
        const member = group.trusted.get(key);
        if (action === "remove") {
          if (member) await writer.remove(member.id);
        } else if (!member) {
          await writer.add({
            id: crypto.randomUUID(),
            publicKey: key,
            name: "",
            applications: [],
            users: [],
          });
        }
      });
    } finally {
      client.close();
    }
    return true;
  } finally {
    db.close();
  }
}

export async function openGroup(app: string, room: PeerRoom, self: string) {
  const db = await database(app, room);
  const peers = new PeerApprovals(self);
  let refreshing = Promise.resolve();
  function refresh() {
    const next = refreshing.then(loadMembers);
    refreshing = next.catch(() => {
      for (const key of peers.list()) peers.invalidate(key);
    });
    return next;
  }
  async function loadMembers() {
    const client = db.client();
    try {
      const current = await readGroup(client, "application");
      const keys = current.trusted.has(self)
        ? [...current.trusted.keys()].filter((k) => k !== self)
        : [];
      for (const key of peers.list()) if (!keys.includes(key)) await peers.remove(key);
      for (const key of keys) if (!peers.list().includes(key)) await peers.add(key);
    } finally {
      client.close();
    }
  }
  // Subscribe before the first read. A member approved during it must still be loaded.
  const unwatch = db.onCommit(() => {
    void refresh().catch(() => {});
  });
  try {
    if (await db.initialRestoreIsEligible()) {
      if (room.inviter) await peers.add(room.inviter);
    } else {
      await migrateGroup(db);
      await refresh();
    }
  } catch (error) {
    unwatch();
    db.close();
    throw error;
  }
  // SQL and file channels share one membership exchange per peer. Concurrent
  // publications on those channels would race on the same SQL revision.
  let wakeGroup: (() => void) | undefined;
  const waiting = new Map<string, Set<() => void>>();
  function watchChanges(wake: () => void) {
    wakeGroup = wake;
    const stop = db.onCommit(wake);
    return () => {
      wakeGroup = undefined;
      stop();
    };
  }

  async function beforeData(connection: PeerConnection, key: string) {
    const active = AbortSignal.any([
      connection.closed,
      peers.signal(key),
      AbortSignal.timeout(30000),
    ]);
    active.throwIfAborted();
    await new Promise<void>((resolve, reject) => {
      const listeners = waiting.get(key) ?? new Set<() => void>();
      function done() {
        active.removeEventListener("abort", done);
        listeners.delete(done);
        if (!listeners.size) waiting.delete(key);
        if (active.aborted) reject(active.reason);
        else resolve();
      }
      active.addEventListener("abort", done, { once: true });
      listeners.add(done);
      waiting.set(key, listeners);
      if (listeners.size === 1) wakeGroup?.();
    });
    active.throwIfAborted();
  }

  async function exchange(connection: PeerConnection, key: string) {
    const signal = peers.signal(key);
    signal.throwIfAborted();
    const first = await db.initialRestoreIsEligible();
    if (first && room.inviter !== key) throw new Error("Unknown inviter");
    const local = db.client();
    try {
      const validate = first
        ? async (stage: Database) => {
            await checkGroupHistory(stage);
            const client = stage.client();
            try {
              const { trusted } = await readGroup(client, "application");
              if (!trusted.has(self) || !trusted.has(key)) throw new Error("Incomplete invitation");
            } finally {
              client.close();
            }
          }
        : await groupValidator(local, "application");
      // The initiator checks a remote snapshot before it checks the merged candidate.
      // An older snapshot can legitimately lack local additions and removals.
      let snapshot = !first && connection.role === "initiator";
      await db.syncDirectReplica(connection, {
        scope: `of/group/${room.id}`,
        peerKey: key,
        records: groupRecords,
        migrate: migrateGroup,
        async validate(stage) {
          if (!snapshot) return validate(stage);
          snapshot = false;
          await checkGroupHistory(stage);
          const remote = stage.client();
          try {
            const checkRemote = await groupValidator(remote, "application");
            const merged = await db.stageHistory(stage, groupRecords);
            try {
              await checkRemote(merged);
              return await validate(merged);
            } finally {
              merged.close();
            }
          } finally {
            remote.close();
          }
        },
      });
      await refresh();
      signal.throwIfAborted();
      for (const done of waiting.get(key) ?? []) done();
    } finally {
      local.close();
    }
  }
  return {
    beforeData,
    watchChanges,
    peers,
    exchange,
    async close() {
      unwatch();
      await refreshing;
      db.close();
    },
  };
}
