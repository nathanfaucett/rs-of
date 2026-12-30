import { expect, test } from "./test.js";

test.beforeEach(async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
});

test("public history synchronizes both IndexedDB peers without duplicating rows", async ({
  page,
}) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;

    function transportPair() {
      interface TransportEndpoint {
        queue: Uint8Array[];
        waiting: ((data: Uint8Array) => void) | undefined;
        cancel?: () => void;
        closed?: boolean;
        peer: TransportEndpoint | undefined;
      }
      const endpoints: TransportEndpoint[] = [0, 1].map(() => ({
        queue: [],
        waiting: undefined,
        peer: undefined,
      }));
      const [first, second] = endpoints;
      if (!first || !second) throw new Error("transport pair is required");
      first.peer = second;
      second.peer = first;
      return endpoints.map((endpoint) => ({
        canApply: () => !endpoint.closed,
        send(data: Uint8Array) {
          const peer = endpoint.peer;
          if (!peer) return Promise.reject(new Error("transport peer is not connected"));
          const copy = new Uint8Array(data);
          if (peer.waiting) {
            peer.waiting(copy);
            peer.waiting = undefined;
          } else {
            peer.queue.push(copy);
          }
          return Promise.resolve();
        },
        receive() {
          if (endpoint.closed) return Promise.reject(new Error("test transport closed"));
          const data = endpoint.queue.shift();
          if (data) return Promise.resolve(data);
          return new Promise<Uint8Array>((resolve, reject) => {
            endpoint.waiting = resolve;
            endpoint.cancel = () => reject(new Error("test transport closed"));
          });
        },
        cancel() {
          endpoint.closed = true;
          endpoint.cancel?.();
        },
      }));
    }

    let a = await Database.open("history-a");
    let b = await Database.open("history-b");
    let aClient = a.client();
    let bClient = b.client();
    const close = () => {
      aClient.close();
      bClient.close();
      a.close();
      b.close();
    };
    const read = async (client: import("../src/index.js").Client) => {
      const results = await client.executeRaw("SELECT id, value FROM entries ORDER BY id");
      return results[0].rows.map((row) =>
        row.map((value) => ("value" in value ? value.value : undefined))
      );
    };
    const sync = async () => {
      const [aTransport, bTransport] = transportPair();
      await Promise.all([
        a.synchronizeHistory(aTransport, "initiator"),
        b.synchronizeHistory(bTransport, "responder"),
      ]);
    };

    try {
      await aClient.executeRaw("CREATE TABLE entries (id INTEGER PRIMARY KEY, value TEXT)");
      await bClient.executeRaw("CREATE TABLE entries (id INTEGER PRIMARY KEY, value TEXT)");
      await aClient.executeRaw("INSERT INTO entries VALUES (1, 'from-a')");
      await bClient.executeRaw("INSERT INTO entries VALUES (2, 'from-b')");
      const savedTag = await a.replaceInitialRestoreTag(undefined, Uint8Array.of(3, 4), () => true);
      const replacedExisting = await a.replaceInitialRestoreTag(
        undefined,
        Uint8Array.of(5),
        () => true
      );
      const cancelledAttempts = [];
      await bClient.executeRaw("CREATE TABLE remote_only (id INTEGER PRIMARY KEY)");
      for (const boundary of ["state", "commit"]) {
        const cancelled = new AbortController();
        const [pull, serve] = transportPair();
        const serving = b.synchronizeHistory(serve, "responder").catch(() => {});
        let error: string | undefined;
        try {
          let receivedState = false;
          await a.synchronizeHistory(
            {
              ...pull,
              canApply() {
                if (cancelled.signal.aborted) return false;
                // Admit preparation of the first batch, but forbid its commit.
                if (boundary === "commit" && receivedState) cancelled.abort();
                return true;
              },
              async receive() {
                const bytes = await pull.receive();
                // Deliver the received row state (StateChunks or DeltaChunks) even though
                // the fence closed.
                if (bytes[0] === 7 || bytes[0] === 8) {
                  receivedState = true;
                  if (boundary === "state") cancelled.abort();
                }
                return bytes;
              },
            },
            "initiator"
          );
        } catch (cause) {
          error = String(cause);
        } finally {
          serve.cancel();
          await serving;
        }
        cancelledAttempts.push({
          error,
          rows: await read(aClient),
          tables: await aClient.execute("SELECT name FROM tables", (row) => row.name),
        });
      }
      await sync();
      const first = [await read(aClient), await read(bClient)];
      let repeatCommits = 0;
      const stopA = a.onCommit(() => {
        repeatCommits++;
      });
      const stopB = b.onCommit(() => {
        repeatCommits++;
      });
      try {
        await sync();
      } finally {
        stopA();
        stopB();
      }
      const repeated = [await read(aClient), await read(bClient)];

      close();
      a = await Database.open("history-a");
      b = await Database.open("history-b");
      aClient = a.client();
      bClient = b.client();
      const reopened = [await read(aClient), await read(bClient)];
      const retainedTag = Array.from((await a.initialRestoreTag()) ?? []);
      const peerTag = (await b.initialRestoreTag()) ?? null;

      await aClient.executeRaw("UPDATE entries SET value = 'updated-a' WHERE id = 1");
      await bClient.executeRaw("UPDATE entries SET value = 'updated-b' WHERE id = 2");
      await sync();
      const updated = [await read(aClient), await read(bClient)];

      await aClient.executeRaw("DELETE FROM entries WHERE id = 2");
      await bClient.executeRaw("DELETE FROM entries WHERE id = 1");
      await sync();
      const deleted = [await read(aClient), await read(bClient)];
      await sync();
      const repeatedDelete = [await read(aClient), await read(bClient)];
      return {
        cancelledAttempts,
        first,
        repeated,
        repeatCommits,
        reopened,
        updated,
        deleted,
        repeatedDelete,
        savedTag,
        replacedExisting,
        retainedTag,
        peerTag,
      };
    } finally {
      close();
    }
  });

  const expected = [
    ["1", "from-a"],
    ["2", "from-b"],
  ];
  expect(result.savedTag).toBe(true);
  expect(result.replacedExisting).toBe(false);
  expect(result.retainedTag).toEqual([3, 4]);
  expect(result.peerTag).toBeNull();
  for (const attempt of result.cancelledAttempts) {
    expect(attempt.error).toContain("local history apply cancelled");
    expect(attempt.rows).toEqual([expected[0]]);
    expect(attempt.tables).not.toContain("remote_only");
  }
  expect(result.first).toEqual([expected, expected]);
  expect(result.repeated).toEqual([expected, expected]);
  expect(result.repeatCommits).toBe(0);
  expect(result.reopened).toEqual([expected, expected]);
  const updated = [
    ["1", "updated-a"],
    ["2", "updated-b"],
  ];
  expect(result.updated).toEqual([updated, updated]);
  expect(result.deleted).toEqual([[], []]);
  expect(result.repeatedDelete).toEqual([[], []]);
});

test("restore refuses retained history from another IndexedDB handle during exchange", async ({
  page,
}) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const source = await Database.open("restore-source");
    const destination = await Database.open("restore-destination");
    const otherHandle = await Database.open("restore-destination");
    const sourceClient = source.client();
    const writer = otherHandle.client();
    const channel = new MessageChannel();
    function endpoint(port: MessagePort) {
      const queued: Uint8Array[] = [];
      let waiting: ((bytes: Uint8Array) => void) | undefined;
      port.onmessage = ({ data }: MessageEvent<Uint8Array>) => {
        if (waiting) {
          const resolve = waiting;
          waiting = undefined;
          resolve(data);
        } else queued.push(data);
      };
      return {
        canApply: () => true,
        async send(bytes: Uint8Array) {
          port.postMessage(bytes);
        },
        async receive() {
          return (
            queued.shift() ??
            new Promise<Uint8Array>((resolve) => {
              waiting = resolve;
            })
          );
        },
      };
    }
    const pull = endpoint(channel.port1);
    const serve = endpoint(channel.port2);
    let first = true;
    try {
      await sourceClient.executeRaw("CREATE TABLE remote_items (id INTEGER PRIMARY KEY)");
      const [restored] = await Promise.allSettled([
        destination.restoreHistory(
          {
            ...(await pull),
            async send(bytes: Uint8Array) {
              if (first) {
                first = false;
                await otherHandle.withSchemaTransaction(
                  "CREATE TABLE local_items (id INTEGER PRIMARY KEY, name TEXT NOT NULL)",
                  (transaction) =>
                    transaction.executeRaw("INSERT INTO local_items VALUES (1, 'local vault')")
                );
              }
              await pull.send(bytes);
            },
          },
          new AbortController().signal,
          Uint8Array.of(1)
        ),
        source.synchronizeHistory(serve, "responder"),
      ]);
      const tables = await writer.execute("SELECT name FROM tables", (row) => row.name);
      const localRows = await writer.execute("SELECT id, name FROM local_items", (row) => ({
        id: row.id,
        name: row.name,
      }));
      return {
        error: restored.status === "rejected" ? String(restored.reason) : null,
        tables,
        localRows,
        eligible: await destination.initialRestoreIsEligible(),
        tag: (await destination.initialRestoreTag()) ?? null,
      };
    } finally {
      channel.port1.close();
      channel.port2.close();
      writer.close();
      sourceClient.close();
      otherHandle.close();
      destination.close();
      source.close();
    }
  });
  expect(result.error).toMatch(/destination (already has retained history|history changed)/);
  expect(result.tables).toEqual([{ type: "text", value: "local_items" }]);
  expect(result.localRows).toEqual([
    {
      id: { type: "integer", value: "1" },
      name: { type: "text", value: "local vault" },
    },
  ]);
  expect(result.eligible).toBe(false);
  expect(result.tag).toBeNull();
});

for (const competing of ["vault write", "destination", "detach"]) {
  test(`local replica tag CAS preserves a competing ${competing}`, async ({ page }) => {
    const result = await page.evaluate(async (competing) => {
      const { Database } = window.sql;
      const db = await Database.open("tag-race");
      const other = await Database.open("tag-race");
      const writer = other.client();
      try {
        await writer.executeRaw("CREATE TABLE vaults (id INTEGER PRIMARY KEY)");
        const expected = competing === "detach" ? Uint8Array.of(1) : undefined;
        if (expected) await other.replaceInitialRestoreTag(undefined, expected, () => true);
        const hold = window.faults.holdNextCompletion("readonly");
        const pending = db
          .replaceInitialRestoreTag(expected, Uint8Array.of(2), () => true)
          .then(
            (saved) => saved,
            (error: unknown) => String(error)
          );
        try {
          await hold.completed;
          if (competing === "vault write") await writer.executeRaw("INSERT INTO vaults VALUES (1)");
          else await other.replaceInitialRestoreTag(expected, Uint8Array.of(3), () => true);
        } finally {
          hold.release();
        }
        const saved = await pending;
        const tag = Array.from((await db.initialRestoreTag()) ?? []);
        const { rows } = (await writer.executeRaw("SELECT id FROM vaults"))[0];
        return { saved, tag, rows };
      } finally {
        writer.close();
        other.close();
        db.close();
      }
    }, competing);
    expect(result).toEqual(
      competing === "vault write"
        ? { saved: true, tag: [2], rows: [[{ type: "integer", value: "1" }]] }
        : { saved: false, tag: [3], rows: [] }
    );
  });
}

test("public history sends each table name once and survives an interrupted discovery", async ({
  page,
}) => {
  const result = await page.evaluate(async () => {
    const source = await window.sql.Database.open("large-manifest-source");
    const target = await window.sql.Database.open("large-manifest-target");
    const sourceClient = source.client();
    const targetClient = target.client();
    const tables = Array.from({ length: 11 }, (_, index) => `items_${index}_${"x".repeat(16384)}`);
    try {
      for (const [index, table] of tables.entries()) {
        await sourceClient.executeRaw(`CREATE TABLE ${table} (n INTEGER PRIMARY KEY)`);
        const values = Array.from({ length: 8 }, (_, row) => `(${index * 8 + row})`).join(",");
        await sourceClient.executeRaw(`INSERT INTO ${table} VALUES ${values}`);
      }
      await sourceClient.executeRaw(`DELETE FROM ${tables[0]} WHERE n < 2`);
      let dictionaryBytes = 0;
      let largestFrame = 0;
      let interrupted = false;
      const exchange = async (interrupt: boolean) => {
        const sourceToTarget = new TransformStream<Uint8Array, Uint8Array>();
        const targetToSource = new TransformStream<Uint8Array, Uint8Array>();
        const targetReader = sourceToTarget.readable.getReader();
        const sourceReader = targetToSource.readable.getReader();
        const abort = () => Promise.allSettled([targetReader.cancel(), sourceReader.cancel()]);
        const transport = (
          reader: ReadableStreamDefaultReader<Uint8Array>,
          write: WritableStream<Uint8Array>,
          sendingFromSource: boolean
        ) => {
          const writer = write.getWriter();
          let receivedDiscovery = false;
          return {
            canApply: () => true,
            send(frame: Uint8Array) {
              if (!interrupt) {
                // TableDictionary is the only frame that carries table names.
                if (sendingFromSource && frame[0] === 2) dictionaryBytes += frame.length;
                largestFrame = Math.max(largestFrame, frame.length);
              }
              return writer.write(frame);
            },
            async receive() {
              const { value } = await reader.read();
              if (!value) throw new Error("Peer closed");
              // Drop the frame that follows the first accepted discovery frame.
              if (interrupt && !sendingFromSource) {
                if (receivedDiscovery) {
                  interrupted = true;
                  await abort();
                  throw new Error("Discovery transport interrupted");
                }
                receivedDiscovery = value[0] === 2;
              }
              return value;
            },
          };
        };
        const peers = [
          source.synchronizeHistory(
            transport(sourceReader, sourceToTarget.writable, true),
            "initiator"
          ),
          target.synchronizeHistory(
            transport(targetReader, targetToSource.writable, false),
            "responder"
          ),
        ];
        try {
          await Promise.all(peers);
        } finally {
          await abort();
          await Promise.allSettled(peers);
        }
      };

      const before = String(await target.historyRevision());
      const failure = await exchange(true).then(
        () => false,
        () => true
      );
      const unchanged = before === String(await target.historyRevision());
      await targetClient.executeRaw("CREATE TABLE local_only (id INTEGER PRIMARY KEY)");
      await targetClient.executeRaw("INSERT INTO local_only VALUES (1)");
      const local = await targetClient.executeRaw("SELECT id FROM local_only");
      await exchange(false);
      const values: unknown[] = [];
      for (const table of tables) {
        const selected = await targetClient.executeRaw(`SELECT n FROM ${table} ORDER BY n`);
        values.push(...selected[0].rows.map((row) => row[0]));
      }
      return {
        failure,
        interrupted,
        unchanged,
        local: local[0].rows[0][0],
        dictionaryBytes,
        largestFrame,
        rowCount: values.length,
        first: values[0],
        converged:
          String(await source.historyRevision()) === String(await target.historyRevision()),
      };
    } finally {
      sourceClient.close();
      targetClient.close();
      source.close();
      target.close();
    }
  });
  expect(result.failure).toBe(true);
  expect(result.interrupted).toBe(true);
  expect(result.unchanged).toBe(true);
  expect(result.local).toEqual({ type: "integer", value: "1" });
  // Eleven 16 KiB names once each, not once for every one of the 88 rows.
  expect(result.dictionaryBytes).toBeGreaterThan(11 * 16384);
  expect(result.dictionaryBytes).toBeLessThan(2 * 11 * 16384);
  expect(result.largestFrame).toBeLessThanOrEqual(1024 * 1024);
  expect(result.rowCount).toBe(86);
  expect(result.first).toEqual({ type: "integer", value: "2" });
  expect(result.converged).toBe(true);
});
