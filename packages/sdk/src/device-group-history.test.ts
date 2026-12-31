import { readFileSync } from "node:fs";
import { Database, type Transaction } from "@ofsdk/sql";
import { initSync } from "@ofsdk/sql/pkg";
import { expect, it } from "vitest";
import {
  groupMigrations,
  groupRecords,
  groupValidator,
  groupWriter,
  readGroup,
} from "./device-group.js";

async function write(database: Database, action: (tx: Transaction) => Promise<void>) {
  const client = database.client();
  try {
    const tx = await client.transaction();
    try {
      await tx.migrate(groupMigrations);
      await action(tx);
      await tx.commit();
    } finally {
      tx.close();
    }
  } finally {
    client.close();
  }
}

it("retains removal across a concurrent edit and rejects a deleted removal", async () => {
  initSync({
    module: readFileSync(new URL("../../sql/pkg/ofdb_sql_wasm_bg.wasm", import.meta.url)),
  });
  const original = await Database.inMemory();
  const key = "a".repeat(64);
  const member = { id: "one", name: "one", publicKey: key, applications: [], users: [] };
  await write(original, async (tx) => {
    const writer = groupWriter(tx, "application");
    await writer.add(member);
    await writer.add({ ...member, id: "two", publicKey: "b".repeat(64) });
  });
  const other = await original.stageHistory(original, groupRecords);
  await write(original, (tx) => groupWriter(tx, "application").remove("one"));
  await write(other, (tx) => groupWriter(tx, "application").rename("one", "renamed"));
  const local = original.client();
  const validate = await groupValidator(local, "application");
  for (const stage of [
    await original.stageHistory(other, groupRecords),
    await other.stageHistory(original, groupRecords),
  ]) {
    const state = await validate(stage);
    expect([...state.trusted.keys()]).toEqual(["b".repeat(64)]);
    const client = stage.client();
    await client.executeRaw("DELETE FROM removals WHERE id = 'one'");
    await expect(validate(stage)).rejects.toThrow("Deleted removal");
    client.close();
    stage.close();
  }
  expect((await readGroup(local, "application")).removals.has("one")).toBe(true);
  const changed = other.client();
  await changed.executeRaw("UPDATE devices SET public_key = $1 WHERE id = 'one'", [
    { type: "text", value: "c".repeat(64) },
  ]);
  await expect(original.stageHistory(other, groupRecords)).rejects.toThrow();
  changed.close();
  local.close();
  other.close();
  original.close();
}, 60000);
