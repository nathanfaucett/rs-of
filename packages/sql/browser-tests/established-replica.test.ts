import { expect, test } from "./test.js";

test("an established replica stages a pulled snapshot instead of a live exchange", async ({
  page,
}) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
  const intents = await page.evaluate(async () => {
    const { Database } = window.sql;
    const database = await Database.open("established-replica");
    const client = database.client();
    const opened: string[] = [];
    try {
      await client.executeRaw("CREATE TABLE items (id TEXT PRIMARY KEY, cipher TEXT)");
      await database
        .syncReplica(
          {
            active: () => true,
            locate: async () => "destination",
            resolve: async () => false,
            async open(_id, intent) {
              opened.push(intent);
              throw Error("stop after the first attachment");
            },
          },
          {
            scope: "slot",
            login: "user",
            established: "destination",
            records: [{ table: "items", identity: "id", envelope: ["cipher"] }],
            validate: async () => {},
          }
        )
        .catch(() => {});
      return opened;
    } finally {
      client.close();
      database.close();
    }
  });
  expect(intents).toEqual(["pull"]);
});
