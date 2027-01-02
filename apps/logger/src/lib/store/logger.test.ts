import { FileClient } from "@ofsdk/file-system";
import { CommitError, Database, MigrationError, Transaction } from "@ofsdk/sql";
import { expect, it, vi } from "vitest";
import { attachmentPath } from "$lib/domain/attachment";
import type { Entry } from "$lib/domain/entry";
import { getTemplate, instantiateTemplate } from "$lib/domain/templates";
import {
  closeAttachmentsFileSystem,
  openAttachmentsFileSystem,
  readAttachmentContent,
} from "./attachments";
import { type EntryDraft, LoggerStore } from "./logger";
import {
  loggerHistoryRecords,
  loggerMigrations,
  migrateLoggerDatabase,
  validateLoggerDatabase,
} from "./schema";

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
          fieldId: image.id,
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

it("generates UUIDv7 record IDs and keeps field and image references in history", async () => {
  const store = await LoggerStore.open();
  try {
    const { log, entry, id, path } = await fixture(store);
    const [field, ...others] = await store.getFields(log.id);
    if (!field) throw new Error("Missing Logger field.");
    const summary = await store.createSummary(log.id, { occurredAt, text: "Summary" });
    const fields = await store.saveFields(log.id, [
      ...others,
      { ...field, id: "draft-field", label: "New field" },
    ]);
    const newField = fields.find((item) => item.label === "New field");
    for (const recordId of [log.id, entry.id, field.id, summary.id, newField?.id]) {
      expect(recordId).toMatch(
        /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/
      );
    }
    expect(fields.find((item) => item.id === field.id)?.archived).toBe(true);
    expect(await store.logStats()).toEqual(
      new Map([[log.id, { entries: 1, summaries: 1, lastEntryAt: occurredAt }]])
    );
    expect(await store.readHistory(log.id)).toMatchObject({
      entries: [entry],
      summaries: [summary],
      attachments: [{ id, path, logId: log.id, entryId: entry.id }],
    });
  } finally {
    store.close();
  }
});

it("fills an image caption from the Entry notes when the image has none", async () => {
  const store = await LoggerStore.open();
  try {
    const template = getTemplate("meals");
    if (!template) throw new Error("Missing Meals template.");
    const draft = instantiateTemplate(template, occurredAt, "UTC");
    const { log, fields } = await store.createLog(
      draft.log,
      draft.fields.map((field) => ({ ...field, required: false }))
    );
    const photo = fields.find((field) => field.kind === "image");
    const notes = fields.find((field) => field.label === "Notes");
    if (!photo || !notes) throw new Error("Meals template needs a photo and a notes field.");
    const id = crypto.randomUUID();
    const values = {
      [photo.id]: { kind: "image" as const, attachmentIds: [id] },
      [notes.id]: { kind: "shortText" as const, text: "Oats and berries" },
    };
    const entry = await store.createEntry(log.id, {
      occurredAt,
      values,
      newAttachments: [
        {
          attachment: {
            id,
            logId: log.id,
            entryId: null,
            fieldId: photo.id,
            path: attachmentPath(id, "image/webp"),
            mediaType: "image/webp",
            sizeBytes: 1,
            width: null,
            height: null,
            caption: null,
            createdAt: occurredAt,
          },
          bytes: new Uint8Array([7]),
        },
      ],
    });
    expect((await store.readAttachment(id))?.attachment.caption).toBe("Oats and berries");

    // An edit keeps the stored caption, so a later note never rewrites an image caption.
    await store.updateEntry(entry.id, {
      occurredAt,
      values: { ...values, [notes.id]: { kind: "shortText" as const, text: "Porridge" } },
      newAttachments: [],
    });
    expect((await store.readAttachment(id))?.attachment.caption).toBe("Oats and berries");
  } finally {
    store.close();
  }
});

it("retains removal intents until cleanup completes, without touching unrelated images", async () => {
  const store = await LoggerStore.open();
  try {
    const edited = await fixture(store);
    const deleted = await fixture(store);
    const removedLog = await fixture(store);
    const unrelated = await fixture(store);
    await store.updateEntry(edited.entry.id, { occurredAt, values: {}, newAttachments: [] });
    await store.deleteEntry(deleted.entry.id);
    await store.deleteEntry(deleted.entry.id);
    await store.deleteLog(removedLog.log.id);
    const intents = await store.listAttachmentDeletionIntents();
    for (const { id, path } of [edited, deleted, removedLog]) {
      expect(intents.filter((intent) => intent.id === id)).toEqual([{ id, path }]);
      expect(await store.getAttachment(id)).toBeUndefined();
    }
    expect(intents.some(({ id }) => id === unrelated.id)).toBe(false);

    await store.retryAttachmentDeletions();
    expect(await store.listAttachmentDeletionIntents()).toHaveLength(0);
    expect(await readAttachmentContent(edited.path)).toBeUndefined();
    expect(await readAttachmentContent(deleted.path)).toBeUndefined();
    expect(await readAttachmentContent(removedLog.path)).toBeUndefined();
    expect((await store.getEntry(edited.entry.id))?.values).toEqual({});
    expect(await store.getEntry(deleted.entry.id)).toBeUndefined();
    expect(await store.getLog(removedLog.log.id)).toBeUndefined();
    expect(await store.readAttachment(unrelated.id)).toBeDefined();
    await validateLoggerDatabase(store.database);
  } finally {
    store.close();
  }
});

it("completes pending cleanup after reopen", async () => {
  let store = await LoggerStore.open();
  try {
    const removed = await fixture(store);
    await store.deleteEntry(removed.entry.id);
    expect(await store.listAttachmentDeletionIntents()).toContainEqual({
      id: removed.id,
      path: removed.path,
    });
    store.close();
    // Reopening resumes the image half of the committed removal.
    store = await LoggerStore.open();
    expect(await store.listAttachmentDeletionIntents()).toHaveLength(0);
    expect(await readAttachmentContent(removed.path)).toBeUndefined();
    expect(await store.getAttachment(removed.id)).toBeUndefined();
  } finally {
    store.close();
  }
});

it.each([false, true])(
  "retries interrupted retirement when the path was retired: %s",
  async (retired) => {
    let store = await LoggerStore.open();
    const removed = await fixture(store);
    await store.deleteEntry(removed.entry.id);
    const { retireFile } = FileClient.prototype;
    const failure = vi
      .spyOn(FileClient.prototype, "retireFile")
      .mockImplementationOnce(async function (this: FileClient, path) {
        if (retired) await retireFile.call(this, path);
        throw new Error("Retirement acknowledgement lost");
      });
    try {
      await expect(store.retryAttachmentDeletions()).rejects.toThrow(
        "Retirement acknowledgement lost"
      );
      expect(await store.getAttachment(removed.id)).toBeUndefined();
      expect(await store.pendingAttachmentDeletions()).toBe(1);
      const database = store.database.storageName ?? "logger.records";
      const root = store.fileSystemName;
      store.close();
      await closeAttachmentsFileSystem(root);
      store = await LoggerStore.open({ databaseName: database, fileSystemName: root });
      expect(await store.pendingAttachmentDeletions()).toBe(0);
      expect(await readAttachmentContent(removed.path, root)).toBeUndefined();
    } finally {
      failure.mockRestore();
      store.close();
    }
  }
);

it("removal wins over a reference another replica kept", async () => {
  const store = await LoggerStore.open();
  try {
    const { entry, id, path } = await fixture(store);
    const client = store.database.client();
    try {
      // A replica that did not see the removal edits the same Attachment.
      await client.executeRaw("UPDATE attachments SET caption = ? WHERE id = ?", [
        { type: "text", value: "offline edit" },
        { type: "text", value: id },
      ]);
      await client.executeRaw("INSERT INTO attachment_deletion_intents (id, path) VALUES (?, ?)", [
        { type: "text", value: id },
        { type: "text", value: path },
      ]);
    } finally {
      client.close();
    }
    await store.retryAttachmentDeletions();
    expect(await store.getAttachment(id)).toBeUndefined();
    expect(await store.listAttachmentDeletionIntents()).toHaveLength(0);
    expect(await readAttachmentContent(path)).toBeUndefined();
    expect((await store.getEntry(entry.id))?.values).toEqual({});
  } finally {
    store.close();
  }
});

/** Exchange the two Databases both ways through the real direct-replica seam. */
async function exchange(store: LoggerStore, remote: Database, scope: string): Promise<void> {
  const abort = new AbortController();
  const pipes = [new TransformStream<Uint8Array>(), new TransformStream<Uint8Array>()] as const;
  await Promise.all(
    [store.database, remote].map(async (db, index) => {
      const writer = (index ? pipes[1] : pipes[0]).writable.getWriter();
      const reader = (index ? pipes[0] : pipes[1]).readable.getReader();
      abort.signal.addEventListener("abort", () => void reader.cancel().catch(() => {}));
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
          scope,
          peerKey: index ? "local" : "remote",
          records: loggerHistoryRecords,
          migrate: migrateLoggerDatabase,
          validate: validateLoggerDatabase,
        }
      );
    })
  );
}

it("rejects a database that ran different SQL for the same migration version", async () => {
  const changed = await Database.inMemory();
  const client = changed.client();
  try {
    await client.migrate(
      Object.fromEntries(
        Object.entries(loggerMigrations).map(([path, sql]) => [path, `${sql}-- changed\n`])
      )
    );
    await expect(validateLoggerDatabase(changed)).rejects.toThrow(MigrationError);
  } finally {
    client.close();
    changed.close();
  }
});

it("syncs two independently created databases and opens them again", async () => {
  const names = [crypto.randomUUID(), crypto.randomUUID()].map((id) => ({
    databaseName: `logger-sync-${id}`,
    fileSystemName: `logger-sync-files-${id}`,
  }));
  const open = () => Promise.all(names.map((name) => LoggerStore.open(name)));
  let stores = await open();
  try {
    const logs: string[] = [];
    for (const store of stores) logs.push((await fixture(store)).log.id);
    const [first, second] = stores;
    if (!first || !second) throw new Error("The test needs two stores.");
    await exchange(first, second.database, "logger-independent");
    await exchange(first, second.database, "logger-independent");
    for (const store of stores) store.close();
    stores = await open();
    for (const store of stores) {
      for (const id of logs) expect((await store.getLog(id))?.id).toBe(id);
    }
  } finally {
    for (const store of stores) store.close();
    for (const name of names) await closeAttachmentsFileSystem(name.fileSystemName);
  }
}, 60000);

it("completes cleanup across a concurrent Entry deletion and edit through SQL sync", async () => {
  const store = await LoggerStore.open();
  const remote = await Database.open(`logger-conflict-${crypto.randomUUID()}`);
  try {
    await migrateLoggerDatabase(remote);
    const removed = await fixture(store);
    await exchange(store, remote, "logger-delete-edit");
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
    await exchange(store, remote, "logger-delete-edit");
    expect(await store.getEntry(removed.entry.id)).toBeUndefined();
    expect(await store.getAttachment(removed.id)).toBeUndefined();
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
    await store.retryAttachmentDeletions();
    expect(await store.listAttachmentDeletionIntents()).toHaveLength(0);
    expect(await readAttachmentContent(removed.path)).toBeUndefined();
  } finally {
    remote.close();
    store.close();
  }
}, 60000);

it("keeps an unrelated Entry edit when another replica removes an image", async () => {
  const store = await LoggerStore.open();
  const remote = await Database.open(`logger-merge-${crypto.randomUUID()}`);
  try {
    await migrateLoggerDatabase(remote);
    const { log } = await fixture(store);
    const fields = await store.getFields(log.id);
    const text = fields.find((field) => field.kind === "multilineText");
    const image = fields.find((field) => field.kind === "image");
    if (!text || !image) throw new Error("The Diary template needs a text and an image field.");
    const firstText = { kind: "multilineText" as const, text: "first replica" };
    const id = crypto.randomUUID();
    const path = attachmentPath(id, "image/webp");
    const entry = await store.createEntry(log.id, {
      occurredAt,
      values: { [text.id]: firstText, [image.id]: { kind: "image", attachmentIds: [id] } },
      newAttachments: [
        {
          attachment: {
            id,
            logId: log.id,
            entryId: null,
            fieldId: image.id,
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
    await exchange(store, remote, "logger-remove-image");

    // One replica removes only the image, so it writes no Entry row at all.
    await store.updateEntry(entry.id, {
      occurredAt,
      values: { [text.id]: firstText, [image.id]: { kind: "image", attachmentIds: [] } },
      newAttachments: [],
    });
    // The other replica edits the unrelated text field of the same Entry.
    const other = remote.client();
    try {
      await other.executeRaw("UPDATE entries SET values = ? WHERE id = ?", [
        {
          type: "text",
          value: JSON.stringify({ [text.id]: { kind: "multilineText", text: "offline edit" } }),
        },
        { type: "uuid", value: entry.id },
      ]);
    } finally {
      other.close();
    }
    await exchange(store, remote, "logger-remove-image");

    const merged = await store.getEntry(entry.id);
    expect(merged).toBeDefined();
    if (!merged) throw new Error("The Entry disappeared.");
    expect(merged.values[text.id]).toEqual({ kind: "multilineText", text: "offline edit" });
    for (const value of Object.values(merged.values)) {
      if (value.kind === "image") expect(value.attachmentIds).not.toContain(id);
    }
    expect(await store.getAttachment(id)).toBeUndefined();
    expect(await store.listAttachmentDeletionIntents()).toContainEqual({ id, path });
    // The other replica reaches the same merged state.
    const mirrored = remote.client();
    try {
      expect(
        await mirrored.execute("SELECT * FROM attachments WHERE id = ?", (row) => row, [
          { type: "text", value: id },
        ])
      ).toHaveLength(0);
    } finally {
      mirrored.close();
    }
    await store.retryAttachmentDeletions();
    expect(await readAttachmentContent(path)).toBeUndefined();
  } finally {
    remote.close();
    store.close();
  }
}, 60000);

it("retains bytes when publishing an Entry fails", async () => {
  const store = await LoggerStore.open();
  const fs = await openAttachmentsFileSystem();
  const write = vi.spyOn(FileClient.prototype, "write");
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
    expect(await fs.client().read(path)).toEqual(new Uint8Array([42]));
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

it("isolates SQL rows, attachment bytes, and retirements between two store workspaces", async () => {
  const suffix = crypto.randomUUID();
  const namesA = {
    databaseName: `logger-iso-a-${suffix}`,
    fileSystemName: `logger.images.iso-a-${suffix}`,
  };
  const namesB = {
    databaseName: `logger-iso-b-${suffix}`,
    fileSystemName: `logger.images.iso-b-${suffix}`,
  };
  const storeA = await LoggerStore.open(namesA);
  const storeB = await LoggerStore.open(namesB);
  try {
    expect(storeA.databaseName).toBe(namesA.databaseName);
    expect(storeA.fileSystemName).toBe(namesA.fileSystemName);
    expect(storeB.databaseName).toBe(namesB.databaseName);
    expect(storeB.fileSystemName).toBe(namesB.fileSystemName);

    const itemA = await fixture(storeA);
    const itemB = await fixture(storeB);

    expect((await storeA.listLogs()).map((log) => log.id)).toEqual([itemA.log.id]);
    expect((await storeB.listLogs()).map((log) => log.id)).toEqual([itemB.log.id]);
    expect(await readAttachmentContent(itemA.path, namesA.fileSystemName)).toEqual(
      new Uint8Array([42])
    );
    expect(await readAttachmentContent(itemA.path, namesB.fileSystemName)).toBeUndefined();
    expect(await readAttachmentContent(itemB.path, namesB.fileSystemName)).toEqual(
      new Uint8Array([42])
    );

    await storeA.deleteEntry(itemA.entry.id);
    await storeA.retryAttachmentDeletions();
    expect(await readAttachmentContent(itemA.path, namesA.fileSystemName)).toBeUndefined();
    expect(await readAttachmentContent(itemB.path, namesB.fileSystemName)).toEqual(
      new Uint8Array([42])
    );
  } finally {
    storeA.close();
    storeB.close();
    await closeAttachmentsFileSystem(namesA.fileSystemName);
    await closeAttachmentsFileSystem(namesB.fileSystemName);
  }
});

it("distinguishes pending image bytes from read failure and local content", async () => {
  const store = await LoggerStore.open();
  try {
    const item = await fixture(store);
    expect((await store.readAttachment(item.id))?.status).toBe("local");
    const fs = await openAttachmentsFileSystem(store.fileSystemName);
    const read = vi
      .spyOn(FileClient.prototype, "read")
      .mockRejectedValueOnce(new Error("Read failed"));
    try {
      expect((await store.readAttachment(item.id))?.status).toBe("failed");
    } finally {
      read.mockRestore();
    }
    await fs.client().delete(item.path);
    expect((await store.readAttachment(item.id))?.status).toBe("pending");
    expect(await store.getEntry(item.entry.id)).toBeDefined();

    await closeAttachmentsFileSystem(store.fileSystemName);
    await navigator.locks.request(`offs:${store.fileSystemName}`, async () => {
      expect((await store.readAttachment(item.id))?.status).toBe("blocked");
    });
  } finally {
    store.close();
  }
});

it("rejects attachment reads started after close and drains in-flight attachment work", async () => {
  const store = await LoggerStore.open();
  try {
    const item = await fixture(store);
    let releaseRead!: () => void;
    const readGate = new Promise<void>((resolve) => {
      releaseRead = resolve;
    });
    const { read: originalRead } = FileClient.prototype;
    const readSpy = vi.spyOn(FileClient.prototype, "read").mockImplementation(async function (
      this: FileClient,
      path
    ) {
      await readGate;
      return originalRead.call(this, path);
    });
    try {
      const inFlight = store.readAttachment(item.id);
      await vi.waitFor(() => expect(readSpy).toHaveBeenCalledOnce());
      let drained = false;
      const drainPromise = store.drainAttachments().then(() => {
        drained = true;
      });
      await Promise.resolve();
      expect(drained).toBe(false);
      releaseRead();
      await drainPromise;
      expect(drained).toBe(true);
      expect((await inFlight)?.content).toBeDefined();
    } finally {
      readSpy.mockRestore();
    }

    const attachment = await store.getAttachment(item.id);
    if (!attachment) throw new Error("Expected fixture attachment");
    const getSpy = vi.spyOn(store, "getAttachment").mockImplementation(async () => {
      store.close();
      return attachment;
    });
    try {
      await expect(store.readAttachment(item.id)).rejects.toThrow("Logger store is closed.");
    } finally {
      getSpy.mockRestore();
    }
  } finally {
    store.close();
  }
});

it("keeps an Entry draft bound to its original workspace", async () => {
  const first = await LoggerStore.open({ databaseName: `logger-save-${crypto.randomUUID()}` });
  const second = await LoggerStore.open({ databaseName: `logger-save-${crypto.randomUUID()}` });
  try {
    const { log } = await fixture(first);
    const draft = { occurredAt, values: {}, newAttachments: [], save: {} };
    const entry = await first.createEntry(log.id, draft);
    first.close();
    await expect(second.createEntry(log.id, draft)).rejects.toThrow("Logger workspace changed");
    expect(await second.getEntry(entry.id)).toBeUndefined();
  } finally {
    first.close();
    second.close();
  }
});

it("recovers a committed entry when commit result is lost", async () => {
  const store = await LoggerStore.open();
  try {
    const { log } = await fixture(store);
    const draft: EntryDraft = { occurredAt, values: {}, newAttachments: [], save: {} };
    // Spy on commit: call original to persist, then throw CommitError to simulate a lost result.
    const originalCommit = Transaction.prototype.commit;
    let intercepted = false;
    const spy = vi.spyOn(Transaction.prototype, "commit").mockImplementation(async function (
      this: Transaction
    ) {
      if (!intercepted) {
        intercepted = true;
        await originalCommit.call(this);
        throw new CommitError(new Error("simulated lost completion"));
      }
      return originalCommit.call(this);
    });
    let entry: Entry;
    try {
      entry = await store.createEntry(log.id, draft);
    } finally {
      spy.mockRestore();
    }
    // The recover path should have returned the committed entry.
    expect(entry).toBeDefined();
    expect(entry.logId).toBe(log.id);
    expect(draft.save?.id).toBeDefined();
    expect(entry.id).toBe(draft.save?.id);
    // Verify no duplicate was created.
    const all = await store.listEntries(log.id);
    expect(all.filter((e) => e.id === entry.id)).toHaveLength(1);
    // Calling recover again with the same draft returns the same entry without duplicating.
    const recovered = await draft.save?.recover?.({ ...draft });
    expect(recovered?.id).toBe(entry.id);
    expect((await store.listEntries(log.id)).filter((e) => e.id === entry.id)).toHaveLength(1);
  } finally {
    store.close();
  }
});

it("recovers a committed entry with image when commit result is lost", async () => {
  const store = await LoggerStore.open();
  try {
    const template = getTemplate("diary");
    if (!template) throw new Error("Missing Diary template.");
    const draftTemplate = instantiateTemplate(template, occurredAt, "UTC");
    const { log, fields } = await store.createLog(
      draftTemplate.log,
      draftTemplate.fields.map((field) => ({ ...field, required: false }))
    );
    const image = fields.find((field) => field.kind === "image");
    if (!image) throw new Error("Missing Diary image field.");
    const id = crypto.randomUUID();
    const path = attachmentPath(id, "image/webp");
    const imageBytes = new Uint8Array([99, 42, 7]);
    const draft: EntryDraft = {
      occurredAt,
      values: { [image.id]: { kind: "image" as const, attachmentIds: [id] } },
      newAttachments: [
        {
          attachment: {
            id,
            logId: log.id,
            entryId: null,
            fieldId: image.id,
            path,
            mediaType: "image/webp",
            sizeBytes: imageBytes.length,
            width: null,
            height: null,
            caption: null,
            createdAt: occurredAt,
          },
          bytes: imageBytes,
        },
      ],
      save: {},
    };
    const originalCommit = Transaction.prototype.commit;
    let intercepted = false;
    const spy = vi.spyOn(Transaction.prototype, "commit").mockImplementation(async function (
      this: Transaction
    ) {
      if (!intercepted) {
        intercepted = true;
        await originalCommit.call(this);
        throw new CommitError(new Error("simulated lost completion with image"));
      }
      return originalCommit.call(this);
    });
    let entry: Entry;
    try {
      entry = await store.createEntry(log.id, draft);
    } finally {
      spy.mockRestore();
    }
    expect(entry).toBeDefined();
    expect(entry.id).toBe(draft.save?.id);
    // The image bytes must still be accessible after the CommitError recover.
    const result = await store.readAttachment(id);
    expect(result?.status).toBe("local");
    expect(result?.content).toBeDefined();
    // Confirm no duplicate entry was created.
    const all = await store.listEntries(log.id);
    expect(all.filter((e) => e.id === entry.id)).toHaveLength(1);
  } finally {
    store.close();
  }
});

it("saves an Entry and its image once when other commits land during the save", async () => {
  const store = await LoggerStore.open({ databaseName: `logger-race-${crypto.randomUUID()}` });
  // Another connection stands in for a sync round.
  const other = await Database.open(store.databaseName ?? "");
  const client = other.client();
  let commits = 0;
  const commit = () =>
    client.executeRaw(
      `INSERT INTO attachment_deletion_intents (id, path) VALUES ('race-${commits++}', 'race')`
    );
  const { write } = FileClient.prototype;
  const writes = vi.spyOn(FileClient.prototype, "write").mockImplementation(async function (
    this: FileClient,
    ...args
  ) {
    const result = await write.apply(this, args);
    await commit();
    return result;
  });
  const execute = Transaction.prototype.executeRaw;
  let publications = 0;
  const publish = vi.spyOn(Transaction.prototype, "executeRaw").mockImplementation(async function (
    this: Transaction,
    sql,
    params
  ) {
    if (sql.startsWith("INSERT INTO entries") && publications++ === 0) await commit();
    return execute.call(this, sql, params);
  });
  try {
    const { log, entry, id } = await fixture(store);
    expect(commits).toBe(2);
    expect(publications).toBe(2);
    expect(writes).toHaveBeenCalledOnce();
    expect(await store.listEntries(log.id)).toEqual([entry]);
    expect((await store.readAttachment(id))?.status).toBe("local");
  } finally {
    publish.mockRestore();
    writes.mockRestore();
    client.close();
    other.close();
    store.close();
  }
});

it("releases the image root when directory creation fails and allows a retry", async () => {
  const root = crypto.randomUUID();
  const failure = new Error("Cannot create directory");
  const create = vi.spyOn(FileClient.prototype, "createDir").mockRejectedValueOnce(failure);
  try {
    await expect(openAttachmentsFileSystem(root)).rejects.toBe(failure);
    const files = await openAttachmentsFileSystem(root);
    await expect(files.client().isDirectory("attachments")).resolves.toBe(true);
  } finally {
    create.mockRestore();
    await closeAttachmentsFileSystem(root);
  }
});
