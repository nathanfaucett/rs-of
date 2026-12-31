import type { Database } from "@ofsdk/sql";
import { expect, it } from "vitest";
import fixtures from "./device-group.cases.json" with { type: "json" };
import { groupValidator, permits } from "./device-group.js";
import protocol from "./device-group.json" with { type: "json" };

function reader(devices: string[][], removed: string[]) {
  return {
    async executeRaw(sql: string) {
      const rows = sql === protocol.devices ? devices : removed.map((id) => [id, "yes"]);
      return [
        {
          columns: [],
          rows: rows.map((row) => row.map((value) => ({ type: "text" as const, value }))),
        },
      ];
    },
    close() {},
  };
}

for (const test of fixtures.cases) {
  it(test.title, async () => {
    const validate = await groupValidator(reader(fixtures.initial, ["a"]), "node");
    const stage = {
      initialRestoreIsEligible: async () => false,
      client: () => ({ ...reader(test.rows, test.removed), withTransaction: async () => {} }),
    } as unknown as Database;
    if (!test.valid) {
      await expect(validate(stage)).rejects.toThrow();
      return;
    }
    const result = await validate(stage);
    expect([...result.trusted.keys()].sort()).toEqual(test.keys);
    const member = result.devices.get("b");
    if (!member) throw new Error("Missing tablet");
    expect(permits(member, "app", "owner")).toBe(true);
    expect(permits(member, "other", "owner")).toBe(false);
    expect(permits(member, "app", "other")).toBe(false);
  });
}
