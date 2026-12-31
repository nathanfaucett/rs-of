import type { Client, Database, SqlValue, Transaction } from "@ofsdk/sql";
import protocol from "./device-group.json" with { type: "json" };
import { isPeerKey } from "./peer-identity.js";

export const groupMigrations = protocol.migrations;
export const groupRecords = protocol.records;

export interface GroupDevice {
  id: string;
  publicKey: string;
  name: string;
  applications: string[];
  users: string[];
}

export function permits(device: GroupDevice, application: string, owner: string) {
  return (
    (!device.applications.length || device.applications.includes(application)) &&
    (!device.users.length || device.users.includes(owner))
  );
}

function text(value: SqlValue | undefined) {
  if (value?.type !== "text") throw new Error("Invalid group field");
  return value.value;
}

function ids(encoded: string): string[] {
  const values: unknown = JSON.parse(encoded);
  if (!Array.isArray(values) || values.some((v) => typeof v !== "string" || !v.length))
    throw new Error("Invalid sync rule");
  return values;
}

type Reader = Pick<Client, "executeRaw">;
export async function readGroup(db: Reader, kind: "application" | "node") {
  const devices = new Map<string, GroupDevice>();
  const removals = new Set<string>();
  const trusted = new Map<string, GroupDevice>();
  for (const result of await db.executeRaw(protocol.devices)) {
    for (const row of result.rows) {
      const [id, key, name, apps, users] = row;
      const device = {
        id: text(id),
        publicKey: text(key),
        name: text(name),
        applications: ids(text(apps)),
        users: ids(text(users)),
      };
      if (
        !device.id ||
        !isPeerKey(device.publicKey) ||
        devices.has(device.id) ||
        (kind === "application" && (device.applications.length || device.users.length))
      )
        throw new Error("Invalid group member");
      devices.set(device.id, device);
    }
  }
  for (const result of await db.executeRaw(protocol.removals)) {
    for (const [id, marker] of result.rows) {
      if (!devices.has(text(id)) || text(marker) !== "yes") throw new Error("Invalid removal");
      removals.add(text(id));
    }
  }
  for (const device of devices.values()) {
    if (removals.has(device.id)) continue;
    if (trusted.has(device.publicKey)) throw new Error("Duplicate active key");
    trusted.set(device.publicKey, device);
  }
  return { devices, removals, trusted };
}

export async function migrateGroup(db: Database) {
  const client = db.client();
  try {
    await client.withTransaction((transaction) => transaction.migrate(groupMigrations));
  } finally {
    client.close();
  }
}

/** Rejects an empty stage and history that does not match the migrations. */
export async function checkGroupHistory(stage: Database) {
  if (await stage.initialRestoreIsEligible()) throw new Error("No device group");
  await migrateGroup(stage);
}

export async function groupValidator(local: Reader, kind: "application" | "node") {
  const before = await readGroup(local, kind);
  return async (stage: Database) => {
    await checkGroupHistory(stage);
    const client = stage.client();
    try {
      const after = await readGroup(client, kind);
      for (const [id, device] of before.devices)
        if (after.devices.get(id)?.publicKey !== device.publicKey)
          throw new Error("Changed device key");
      for (const id of before.removals)
        if (!after.removals.has(id)) throw new Error("Deleted removal");
      return after;
    } finally {
      client.close();
    }
  };
}

export function groupWriter(transaction: Transaction, kind: "application" | "node") {
  async function write(sql: string, ...values: string[]) {
    await transaction.executeRaw(
      sql,
      values.map((value) => ({ type: "text" as const, value }))
    );
    await readGroup(transaction, kind);
  }
  return {
    add: (d: GroupDevice) =>
      write(
        protocol.add,
        d.id,
        d.publicKey,
        d.name,
        JSON.stringify(d.applications),
        JSON.stringify(d.users)
      ),
    rename: (id: string, name: string) => write(protocol.rename, id, name),
    remove: (id: string) => write(protocol.remove, id),
    setRule: (id: string, applications: string[], users: string[]) =>
      write(protocol.rule, id, JSON.stringify(applications), JSON.stringify(users)),
  };
}
