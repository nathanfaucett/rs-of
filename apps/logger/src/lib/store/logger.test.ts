import { Database, Transaction } from "@ofsdk/sql";
import { expect, it, vi } from "vitest";
import { attachmentPath } from "$lib/domain/attachment";
import { getTemplate, instantiateTemplate } from "$lib/domain/templates";
import { openAttachmentsFileSystem } from "./attachments";
import { LoggerStore } from "./logger";
import { LOGGER_SCHEMA, loggerHistoryRecords, validateLoggerDatabase } from "./schema";

const occurredAt = "2026-06-15T12:00:00.000Z";

async function fixture(store: LoggerStore) {
  const template = getTemplate("diary");
  if (!template) throw new Error("Missing Diary template.");
  const draft = instantiateTemplate(template, occurredAt, "UTC");
  const { log, fields } = await store.createLog(
    draft.log,
    draft.fields.map((field) => ({ ...field, required: false }))
  );
  const image = fields.find((field) => field.kind === "image");
  if (!image) throw new Error("Missing Diary image field.");
  const id = crypto.randomUUID();
  const path = attachmentPath(id, "image/webp");
  const entry = await store.createEntry(log.id, {
    occurredAt,
    values: { [image.id]: { kind: "image", attachmentIds: [id] } },
    newAttachments: [
      {
        attachment: {
          id,
          logId: log.id,
          entryId: null,
          path,
          mediaType: "image/webp",
          sizeBytes: 1,
          width: null,
          height: null,
          caption: null,
          createdAt: occurredAt,
        },
        bytes: new Uint8Array([42]),
      },
    ],
  });
  return { log, entry, id, path };
}

it("retains intents for edits and deletes after reopen without touching unrelated images", async () => {
  let store = await LoggerStore.open();
  try {
    const edited = await fixture(store);
    const deleted = await fixture(store);
    const removedLog = await fixture(store);
    const unrelated = await fixture(store);
    await store.updateEntry(edited.entry.id, { occurredAt, values: {}, newAttachments: [] });
    await (await openAttachmentsFileSystem()).delete(deleted.path);
    await store.deleteEntry(deleted.entry.id);
    await store.deleteEntry(deleted.entry.id);
    await store.deleteLog(removedLog.log.id);
    store.close();
    store = await LoggerStore.open();
    await validateLoggerDatabase(store.database);
    const intents = await store.listAttachmentDeletionIntents();
    for (const { id, path } of [edited, deleted, removedLog]) {
      expect(intents.filter((intent) => intent.id === id)).toEqual([{ id, path }]);
      expect(await store.getAttachment(id)).toBeUndefined();
    }
    expect((await store.getEntry(edited.entry.id))?.values).toEqual({});
    expect(await store.getEntry(deleted.entry.id)).toBeUndefined();
    expect(await store.getLog(removedLog.log.id)).toBeUndefined();
    expect(intents.some(({ id }) => id === unrelated.id)).toBe(false);
    expect(await store.readAttachment(unrelated.id)).toBeDefined();
  } finally {
    store.close();
  }
});

it("blocks retirement after reopen and retains image bytes and intent", async () => {
  let store = await LoggerStore.open();
  try {
    const removed = await fixture(store);
    await store.deleteEntry(removed.entry.id);
    store.close();
    store = await LoggerStore.open();
    await expect(store.retryAttachmentDeletions()).rejects.toThrow("Image cleanup is pending");
    expect(await store.listAttachmentDeletionIntents()).toContainEqual({
      id: removed.id,
      path: removed.path,
    });
    expect(await (await openAttachmentsFileSystem()).read(removed.path)).toEqual(
      new Uint8Array([42])
    );
  } finally {
    store.close();
  }
});

it("does not retire an attachment that remains live", async () => {
  const store = await LoggerStore.open();
  try {
    const live = await fixture(store);
    const client = store.database.client();
    try {
      await client.executeRaw("INSERT INTO attachment_deletion_intents (id, path) VALUES (?, ?)", [
        { type: "text", value: live.id },
        { type: "text", value: live.path },
      ]);
    } finally {
      client.close();
    }
    await expect(store.retryAttachmentDeletions()).rejects.toThrow("Image cleanup is pending");
    expect(await store.readAttachment(live.id)).toBeDefined();
  } finally {
    store.close();
  }
});

it("keeps retirement blocked across concurrent deletion and edit through SQL sync", async () => {
  const store = await LoggerStore.open();
  const remote = await Database.open(`logger-conflict-${crypto.randomUUID()}`);
  try {
    await remote.withSchemaTransaction(LOGGER_SCHEMA, async () => {});
    const removed = await fixture(store);
    async function sync() {
      const abort = new AbortController();
      const pipes = [new TransformStream<Uint8Array>(), new TransformStream<Uint8Array>()] as const;
      await Promise.all(
        [store.database, remote].map(async (db, index) => {
          const writer = (index ? pipes[1] : pipes[0]).writable.getWriter();
          const reader = (index ? pipes[0] : pipes[1]).readable.getReader();
          await db.syncDirectReplica(
            {
              role: index ? "responder" : "initiator",
              closed: abort.signal,
              close: () => abort.abort(),
              canApply: () => !abort.signal.aborted,
              async send(frame) {
                void writer.write(frame.slice()).catch(() => abort.abort());
              },
              async receive() {
                const { value } = await reader.read();
                if (!value) throw new Error("Sync closed.");
                return value;
              },
            },
            {
              scope: "logger-conflict-test",
              peerKey: index ? "local" : "remote",
              records: loggerHistoryRecords,
              validate: validateLoggerDatabase,
            }
          );
        })
      );
    }
    await sync();
    await store.deleteEntry(removed.entry.id);
    const other = remote.client();
    try {
      await other.executeRaw("UPDATE attachments SET caption = ? WHERE id = ?", [
        { type: "text", value: "offline edit" },
        { type: "text", value: removed.id },
      ]);
    } finally {
      other.close();
    }
    await sync();
    expect(await store.getEntry(removed.entry.id)).toBeUndefined();
    expect(await store.getAttachment(removed.id)).toBeUndefined();
    expect(await store.listAttachmentDeletionIntents()).toContainEqual({
      id: removed.id,
      path: removed.path,
    });
    const merged = remote.client();
    try {
      expect(
        await merged.execute("SELECT * FROM entries WHERE id = ?", (row) => row, [
          { type: "text", value: removed.entry.id },
        ])
      ).toHaveLength(0);
      expect(
        await merged.execute("SELECT * FROM attachments WHERE id = ?", (row) => row, [
          { type: "text", value: removed.id },
        ])
      ).toHaveLength(0);
      expect(
        await merged.execute(
          "SELECT * FROM attachment_deletion_intents WHERE id = ?",
          (row) => row,
          [{ type: "text", value: removed.id }]
        )
      ).toHaveLength(1);
    } finally {
      merged.close();
    }
    await expect(store.retryAttachmentDeletions()).rejects.toThrow("Image cleanup is pending");
    expect(await (await openAttachmentsFileSystem()).read(removed.path)).toEqual(
      new Uint8Array([42])
    );
  } finally {
    remote.close();
    store.close();
  }
}, 30000);

it("retains bytes when publishing an Entry fails", async () => {
  const store = await LoggerStore.open();
  const fs = await openAttachmentsFileSystem();
  const write = vi.spyOn(fs, "write");
  const execute = Transaction.prototype.executeRaw;
  const failure = vi.spyOn(Transaction.prototype, "executeRaw").mockImplementation(function (
    this: Transaction,
    sql,
    params
  ) {
    if (sql.startsWith("INSERT INTO entries")) throw new Error("Injected publication failure");
    return execute.call(this, sql, params);
  });
  try {
    await expect(fixture(store)).rejects.toThrow("Injected publication failure");
    const path = write.mock.calls[0]?.[0];
    expect(path).toBeDefined();
    if (!path) throw new Error("No image write observed.");
    expect(await fs.read(path)).toEqual(new Uint8Array([42]));
  } finally {
    failure.mockRestore();
    write.mockRestore();
    store.close();
  }
});

it("rolls back the intent and attachment removal when Entry deletion fails", async () => {
  const store = await LoggerStore.open();
  try {
    const { entry, id } = await fixture(store);
    const execute = Transaction.prototype.executeRaw;
    const failure = vi.spyOn(Transaction.prototype, "executeRaw").mockImplementation(function (
      this: Transaction,
      sql,
      params
    ) {
      if (sql.startsWith("DELETE FROM entries")) throw new Error("Injected deletion failure");
      return execute.call(this, sql, params);
    });
    try {
      await expect(store.deleteEntry(entry.id)).rejects.toThrow("Injected deletion failure");
    } finally {
      failure.mockRestore();
    }
    expect(await store.getEntry(entry.id)).toEqual(entry);
    expect(await store.readAttachment(id)).toBeDefined();
    expect((await store.listAttachmentDeletionIntents()).some((intent) => intent.id === id)).toBe(
      false
    );
  } finally {
    store.close();
  }
});
