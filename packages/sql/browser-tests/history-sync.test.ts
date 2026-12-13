import { expect, test } from "./test.js";

test.beforeEach(async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
});

test("public history v7 synchronizes both IndexedDB peers without duplicating rows", async ({
  page,
}) => {
  const result = await page.evaluate(async () => {
    const { Database, JsSqlSyncTransport, SqlHistoryRole } = window.sql;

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
        a.synchronizeHistory(
          new JsSqlSyncTransport(aTransport),
          SqlHistoryRole.Initiator,
          () => true
        ),
        b.synchronizeHistory(
          new JsSqlSyncTransport(bTransport),
          SqlHistoryRole.Responder,
          () => true
        ),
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
      for (const boundary of ["done", "commit"]) {
        const cancelled = new AbortController();
        const [pull, serve] = transportPair();
        const serving = b
          .synchronizeHistory(new JsSqlSyncTransport(serve), SqlHistoryRole.Responder, () => true)
          .catch(() => {});
        let error: string | undefined;
        try {
          await a.synchronizeHistory(
            new JsSqlSyncTransport({
              ...pull,
              async receive() {
                const bytes = await pull.receive();
                // Return the already-received SQL v7 Done even though the fence closed.
                if (boundary === "done" && bytes.length === 1 && bytes[0] === 8) cancelled.abort();
                return bytes;
              },
            }),
            SqlHistoryRole.Initiator,
            () => {
              if (cancelled.signal.aborted) return false;
              // Admit preparation of the first batch, but forbid its commit.
              if (boundary === "commit") cancelled.abort();
              return true;
            }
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
    const { Database, JsSqlSyncTransport, SqlHistoryRole } = window.sql;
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
          new JsSqlSyncTransport({
            ...pull,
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
          }),
          new AbortController().signal,
          Uint8Array.of(1),
          () => true
        ),
        source.synchronizeHistory(
          new JsSqlSyncTransport(serve),
          SqlHistoryRole.Responder,
          () => true
        ),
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

test("local publication checks the candidate, source revision and tag before atomic IndexedDB commit", async ({
  page,
}) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const local = await Database.open("merge-local");
    const other = await Database.inMemory();
    const concurrent = await Database.open("merge-local");
    const left = local.client();
    const right = other.client();
    const writer = concurrent.client();
    const records = [{ table: "items", identity: "id", envelope: ["secret"] }];
    const tag = Uint8Array.of(8, 6);
    const error = (promise: Promise<void>) =>
      promise.then(
        () => null,
        (reason: unknown) => String(reason)
      );
    try {
      const schema = "CREATE TABLE items (id TEXT PRIMARY KEY, secret TEXT)";
      await left.executeRaw(schema);
      await right.executeRaw(schema);
      await left.executeRaw("INSERT INTO items VALUES ('local', 'local ciphertext')");
      await right.executeRaw("INSERT INTO items VALUES ('remote', 'remote ciphertext')");
      const stale = await local.historyRevision();
      const first = await local.stageHistory(other, records);
      try {
        const firstRevision = await first.historyRevision();
        const wrongCandidate = await error(
          local.publishLocalHistory(first, stale, stale, tag, () => true)
        );
        await writer.executeRaw("INSERT INTO items VALUES ('later', 'other tab ciphertext')");
        const staleError = await error(
          local.publishLocalHistory(first, stale, firstRevision, tag, () => true)
        );
        const expected = await local.historyRevision();
        const stage = await local.stageHistory(other, records);
        try {
          const candidate = await stage.historyRevision();
          const cancelled = await error(
            local.publishLocalHistory(stage, expected, candidate, tag, () => false)
          );
          const tagBefore = (await local.initialRestoreTag()) ?? null;
          await local.publishLocalHistory(stage, expected, candidate, tag, () => true);
          const competing = await error(
            local.publishLocalHistory(stage, candidate, candidate, Uint8Array.of(4), () => true)
          );
          const reopened = await Database.open("merge-local");
          const read = reopened.client();
          try {
            return {
              wrongCandidate,
              staleError,
              cancelled,
              tagBefore,
              competing,
              tagAfter: Array.from((await reopened.initialRestoreTag()) ?? []),
              matchingRevision:
                Array.from(await reopened.historyRevision()).join() ===
                Array.from(candidate).join(),
              rows: await read.execute("SELECT id FROM items ORDER BY id", (row) => row.id),
            };
          } finally {
            read.close();
            reopened.close();
          }
        } finally {
          stage.close();
        }
      } finally {
        first.close();
      }
    } finally {
      writer.close();
      right.close();
      left.close();
      concurrent.close();
      other.close();
      local.close();
    }
  });
  expect(result.wrongCandidate).toContain("invalid publication candidate revision");
  expect(result.staleError).toContain("destination history revision changed");
  expect(result.cancelled).toContain("local history apply cancelled");
  expect(result.tagBefore).toBeNull();
  expect(result.competing).toContain("local replica tag already exists");
  expect(result.tagAfter).toEqual([8, 6]);
  expect(result.matchingRevision).toBe(true);
  expect(result.rows).toEqual(
    ["later", "local", "remote"].map((value) => ({ type: "text", value }))
  );
});

test("a commit from another Chromium tab invalidates a reviewed send", async ({
  page,
  context,
}) => {
  const outcome = page.evaluate(async () => {
    const database = await window.sql.Database.open("reviewed-send");
    const client = database.client();
    try {
      await client.executeRaw("CREATE TABLE items (id INTEGER PRIMARY KEY)");
      const reviewed = Array.from(await database.historyRevision()).join();
      const sendIfUnchanged = await database.fenceHistorySends(async () => {
        if (Array.from(await database.historyRevision()).join() !== reviewed)
          throw new Error("The review changed before the first send");
      });
      let sends = 0;
      await sendIfUnchanged(() => sends++);
      await new Promise<void>((resolve) => {
        window.addEventListener("resume-reviewed-send", () => resolve(), { once: true });
        document.body.dataset.reviewedSend = "paused";
      });
      const error = await sendIfUnchanged(() => sends++).catch((cause) => String(cause));
      return { sends, error };
    } finally {
      client.close();
      database.close();
    }
  });
  void outcome.catch(() => {});
  const second = await context.newPage();
  try {
    await expect(page.locator("body")).toHaveAttribute("data-reviewed-send", "paused");
    await second.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
    await second.waitForFunction(() => "sql" in window);
    await second.evaluate(async () => {
      const database = await window.sql.Database.open("reviewed-send");
      const client = database.client();
      try {
        await client.executeRaw("INSERT INTO items VALUES (1)");
      } finally {
        client.close();
        database.close();
      }
    });
  } finally {
    await page.evaluate(() => window.dispatchEvent(new Event("resume-reviewed-send")));
    await second.close();
  }
  await expect(outcome).resolves.toEqual({
    sends: 1,
    error: expect.stringContaining("Local history changed"),
  });
});
