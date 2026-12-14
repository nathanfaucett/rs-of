import type { Client } from "./client.js";
import type { SqlValue } from "./value.js";

async function catalogRows(client: Client, sql: string): Promise<SqlValue[][]> {
  for (const result of await client.executeRaw(sql)) return result.rows;
  return [];
}

async function schemaCatalog(client: Client) {
  const tables = await catalogRows(client, "SELECT DISTINCT name FROM tables ORDER BY name");
  const fields = await catalogRows(
    client,
    "SELECT DISTINCT table, name, type, default, primary_key, position FROM table_fields ORDER BY table, position"
  );
  const indices = await catalogRows(
    client,
    "SELECT DISTINCT name, table, unique FROM indices ORDER BY name"
  );
  const indexFields = await catalogRows(
    client,
    "SELECT DISTINCT index_id, position, column FROM index_fields ORDER BY index_id, position"
  );
  const indexGroups = new Map<string, SqlValue[][]>();
  for (const row of indexFields) {
    const key = JSON.stringify(row[0]);
    const group = indexGroups.get(key) ?? [];
    group.push(row.slice(1));
    indexGroups.set(key, group);
  }
  return {
    tables,
    fields,
    indices,
    indexFields: [...indexGroups.values()].map((group) => JSON.stringify(group)).sort(),
  };
}

/** Compare the complete table and index definitions visible through the SQL engine. */
export async function matchesSchema(actual: Client, expected: Client): Promise<boolean> {
  return (
    JSON.stringify(await schemaCatalog(actual)) === JSON.stringify(await schemaCatalog(expected))
  );
}
