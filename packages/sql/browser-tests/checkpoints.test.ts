import { expect, test } from "./test.js";

test.beforeEach(async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
});

test("local commit listeners ignore rows applied from a peer", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const local = await Database.open("local-commits");
    const peer = await Database.open("local-commits-peer");
    const client = local.client();
    const peerClient = peer.client();
    const seen = { any: 0, local: 0 };
    const stopAny = local.onCommit(() => seen.any++);
    const stopLocal = local.onLocalCommit(() => seen.local++);
    const settle = () => local.checkForCommits();
    function pair() {
      const queues = [[], []] as Uint8Array[][];
      const waiting: (((bytes: Uint8Array) => void) | undefined)[] = [undefined, undefined];
      return [0, 1].map((side) => ({
        canApply: () => true,
        async send(bytes: Uint8Array) {
          const other = 1 - side;
          const resolve = waiting[other];
          waiting[other] = undefined;
          if (resolve) resolve(new Uint8Array(bytes));
          else queues[other]?.push(new Uint8Array(bytes));
        },
        async receive() {
          return (
            queues[side]?.shift() ??
            new Promise<Uint8Array>((resolve) => {
              waiting[side] = resolve;
            })
          );
        },
      }));
    }
    try {
      const schema = "CREATE TABLE entries (id INTEGER PRIMARY KEY)";
      await client.executeRaw(schema);
      await peerClient.executeRaw(schema);
      await peerClient.executeRaw("INSERT INTO entries VALUES (1)");
      await settle();
      const before = { ...seen };
      const [first, second] = pair();
      if (!first || !second) throw new Error("transport pair is required");
      await Promise.all([
        local.synchronizeHistory(first, "initiator"),
        peer.synchronizeHistory(second, "responder"),
      ]);
      await settle();
      const applied = { any: seen.any - before.any, local: seen.local - before.local };
      await client.executeRaw("INSERT INTO entries VALUES (2)");
      await settle();
      return { applied, written: seen.local - before.local };
    } finally {
      stopAny();
      stopLocal();
      client.close();
      peerClient.close();
      local.close();
      peer.close();
    }
  });
  expect(result.applied.any).toBeGreaterThan(0);
  expect(result.applied.local).toBe(0);
  expect(result.written).toBe(1);
});

test("a reloaded replica keeps its Storage destination", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const source = await Database.open("binding-source");
    const sourceClient = source.client();
    let located = 0;
    // Serves one pull from the source over in-memory frames.
    const peer = {
      active: () => true,
      async locate() {
        located++;
        return "destination";
      },
      resolve: async () => false,
      async open() {
        const toSource: Uint8Array[] = [];
        const toLocal: Uint8Array[] = [];
        const waiting = new Map<Uint8Array[], (bytes: Uint8Array) => void>();
        const push = (queue: Uint8Array[], bytes: Uint8Array) => {
          const resolve = waiting.get(queue);
          waiting.delete(queue);
          if (resolve) resolve(new Uint8Array(bytes));
          else queue.push(new Uint8Array(bytes));
        };
        const pull = async (queue: Uint8Array[]) =>
          queue.shift() ?? new Promise<Uint8Array>((resolve) => waiting.set(queue, resolve));
        const revision = await source.historyRevision();
        const served = source.synchronizeHistory(
          {
            canApply: () => true,
            send: async (bytes) => push(toLocal, bytes),
            receive: () => pull(toSource),
          },
          "responder"
        );
        return {
          send: (bytes: Uint8Array) => push(toSource, bytes),
          receive: () => pull(toLocal),
          close() {},
          failure: () => undefined,
          async receipt() {
            await served;
            return { revision, cursor: undefined };
          },
        };
      },
    };
    const options = {
      scope: "slot",
      login: "user",
      established: undefined,
      records: [{ table: "items", identity: "id", envelope: ["cipher"] }],
      validate: async () => {},
    };
    try {
      await sourceClient.executeRaw("CREATE TABLE items (id TEXT PRIMARY KEY, cipher TEXT)");
      await sourceClient.executeRaw("INSERT INTO items VALUES ('one', 'sealed')");
      let replica = await Database.open("binding-replica");
      const first = await replica.syncReplica(peer, options);
      replica.close();
      replica = await Database.open("binding-replica");
      const reloaded = await replica.syncReplica(peer, options);
      const afterReload = located;
      await replica.syncReplica(peer, { ...options, login: "someone-else" });
      replica.close();
      return { first, reloaded, afterReload, otherLogin: located };
    } finally {
      sourceClient.close();
      source.close();
    }
  });
  expect(result).toEqual({
    first: "destination",
    reloaded: "destination",
    afterReload: 1,
    otherLogin: 2,
  });
});
