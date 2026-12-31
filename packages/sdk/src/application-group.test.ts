import "fake-indexeddb/auto";
import { readFileSync } from "node:fs";
import { Database } from "@ofsdk/sql";
import { initSync } from "@ofsdk/sql/pkg";
import { beforeAll, expect, it, vi } from "vitest";
import { editGroup, openGroup } from "./application-group.js";
import protocol from "./device-group.json" with { type: "json" };

beforeAll(() => {
  initSync({
    module: readFileSync(new URL("../../sql/pkg/ofdb_sql_wasm_bg.wasm", import.meta.url)),
  });
});

it("loads a member that another handle approves while the group opens", async () => {
  const room = { id: "room", phrase: "", signalingUrl: "", revision: "one" };
  const [self, other] = ["a".repeat(64), "b".repeat(64)];
  await editGroup("app", room, self, self, "create");

  const open = Database.open.bind(Database);
  vi.spyOn(Database, "open").mockImplementationOnce(async (...args) => {
    const db = await open(...args);
    const client = db.client.bind(db);
    let approved = false;
    vi.spyOn(db, "client").mockImplementation(() => {
      const reader = client();
      const executeRaw = reader.executeRaw.bind(reader);
      reader.executeRaw = async (sql, ...rest) => {
        const result = await executeRaw(sql, ...rest);
        if (sql === protocol.devices && !approved) {
          approved = true;
          await editGroup("app", room, self, other, "add");
        }
        return result;
      };
      return reader;
    });
    return db;
  });

  const group = await openGroup("app", room, self);
  try {
    await vi.waitFor(() => expect(group.peers.list()).toEqual([other]), 5000);
  } finally {
    await group.close();
  }
}, 60_000);

it("opens after another handle commits during the migration check", async () => {
  const room = { id: "room", phrase: "", signalingUrl: "", revision: "two" };
  const [self, other] = ["a".repeat(64), "b".repeat(64)];
  await editGroup("app", room, self, self, "create");

  const open = Database.open.bind(Database);
  let checks = 0;
  vi.spyOn(Database, "open").mockImplementationOnce(async (...args) => {
    const db = await open(...args);
    const client = db.client.bind(db);
    vi.spyOn(db, "client").mockImplementationOnce(() => {
      const migrator = client();
      const transaction = migrator.transaction.bind(migrator);
      migrator.transaction = async () => {
        const tx = await transaction();
        if (checks++ === 0) await editGroup("app", room, self, other, "add");
        return tx;
      };
      return migrator;
    });
    return db;
  });

  const group = await openGroup("app", room, self);
  expect(checks).toBe(2);
  expect(group.peers.list()).toEqual([other]);
  await group.close();
}, 60_000);
