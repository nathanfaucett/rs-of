/**
 * Logger store: the only persistence interface for views. It hides SQL
 * statements, schema creation, transactions, File System paths, image
 * encoding, and commit subscriptions. SQL owns Log/Entry/Summary records and
 * Attachment metadata; the offline-first File System owns immutable image
 * bytes. A store operation coordinates both facades without a cross-Resource
 * transaction: image bytes are written before SQL publishes a reference, SQL
 * removals retain deletion intents for the File System owner.
 */

import {
  type Client,
  CommitError,
  Database,
  type Row,
  type SqlValue,
  type Transaction,
} from "@ofsdk/sql";
import {
  type Attachment,
  attachmentPath,
  attachmentsRoot,
  validateAttachment,
} from "$lib/domain/attachment";
import {
  type Entry,
  type EntryValues,
  isValidOccurredAt,
  type Summary,
  validateEntry,
} from "$lib/domain/entry";
import { type Field, validateFieldDefinition } from "$lib/domain/fields";
import { newId } from "$lib/domain/ids";
import { type Log, validateLog } from "$lib/domain/log";

import {
  type NewAttachment,
  openAttachmentsFileSystem,
  retireAttachmentPath,
  writeAttachmentContent,
} from "./attachments";
import {
  type AttachmentDeletionIntent,
  decodeAttachment,
  decodeAttachmentDeletionIntent,
  decodeEntry,
  decodeField,
  decodeLog,
  decodeSummary,
  LOGGER_DATABASE_NAME,
  LOGGER_SCHEMA,
} from "./schema";

const text = (value: string): SqlValue => ({ type: "text", value });
const int = (value: number): SqlValue => ({ type: "integer", value: String(value) });
const nil = (): SqlValue => ({ type: "null" });

/**
 * Image membership lives in `attachments` rows, never in the Entry row. Only
 * scalar values are stored on the Entry, so removing an image cannot rewrite
 * the Entry that a Concurrent edit also changed.
 */
function scalarValues(values: EntryValues): EntryValues {
  const scalars: EntryValues = {};
  for (const [fieldId, value] of Object.entries(values)) {
    if (value.kind !== "image") scalars[fieldId] = value;
  }
  return scalars;
}

/** Restore each image field's value from the Entry's live Attachment rows. */
function withImageValues(
  scalars: EntryValues,
  idsByField: Map<string, string[]> | undefined
): EntryValues {
  const values: EntryValues = { ...scalars };
  for (const [fieldId, attachmentIds] of idsByField ?? []) {
    values[fieldId] = { kind: "image", attachmentIds };
  }
  return values;
}

function addAttachmentId(
  byEntry: Map<string, Map<string, string[]>>,
  entryId: string,
  fieldId: string,
  id: string
): void {
  const fields = byEntry.get(entryId) ?? new Map<string, string[]>();
  byEntry.set(entryId, fields);
  const ids = fields.get(fieldId) ?? [];
  ids.push(id);
  fields.set(fieldId, ids);
}

/** One editor's save, scoped to its original workspace. */
export interface EntrySave {
  expectedUpdatedAt?: string;
  expectedValues?: EntryValues;
  store?: LoggerStore;
  id?: string;
  recover?: (draft: EntryDraft) => Promise<Entry>;
}

function draftContent(occurredAt: string, values: EntryValues): string {
  return JSON.stringify([
    occurredAt,
    Object.entries(values)
      .filter(([, value]) => value.kind !== "image" || value.attachmentIds.length > 0)
      .map(
        ([key, value]) =>
          [key, value.kind === "image" ? [...value.attachmentIds].sort() : value] as const
      )
      .sort(([left], [right]) => left.localeCompare(right)),
  ]);
}

/** An Entry being created or edited, before persistence. */
export interface EntryDraft {
  occurredAt: string;
  values: EntryValues;
  /** New image attachments referenced by image field values. */
  newAttachments: NewAttachment[];
  save?: EntrySave;
}

export interface LogHistory {
  log: Log;
  fields: Field[];
  entries: Entry[];
  summaries: Summary[];
  attachments: Attachment[];
}

/** Per-Log totals for the logs list: record counts and the newest entry's instant. */
export interface LogStats {
  entries: number;
  summaries: number;
  lastEntryAt: string | null;
}

/** The grouped COUNT(*) projects its count under this column name. */
const COUNT_COLUMN = "COUNT(*)";

function decodeGroupCount(row: Row): { logId: string; count: number } {
  const logId = row["log_id"];
  const count = row[COUNT_COLUMN];
  return {
    logId: logId?.type === "text" ? logId.value : "",
    count: count?.type === "integer" ? Number(count.value) : 0,
  };
}

function decodeOccurredAt(row: Row): string | null {
  const occurredAt = row["occurred_at"];
  return occurredAt?.type === "text" ? occurredAt.value : null;
}

export class LoggerStore {
  private readonly db: Database;
  private readonly client: Client;
  private readonly attachmentsName: string;
  private closed: boolean = false;
  private imageCleanup: Promise<void> | undefined;
  private readonly pendingAttachments = new Set<Promise<unknown>>();

  private constructor(db: Database, client: Client, attachmentsName: string) {
    this.db = db;
    this.client = client;
    this.attachmentsName = attachmentsName;
  }

  /** Open a persistent Logger SQL Database paired with its attachment File System root. */
  static async open(
    options: { databaseName?: string; fileSystemName?: string } = {}
  ): Promise<LoggerStore> {
    const databaseName = options.databaseName ?? LOGGER_DATABASE_NAME;
    const fileSystemName = options.fileSystemName ?? attachmentsRoot;
    const database = await Database.open(databaseName);
    try {
      await database.withSchemaTransaction(LOGGER_SCHEMA, async () => {});
      const store = new LoggerStore(database, database.client(), fileSystemName);
      // Resume the image half of removals committed before the last stop.
      await store.retryAttachmentDeletions().catch(() => {});
      return store;
    } catch (error) {
      database.close();
      throw error;
    }
  }

  close(): void {
    this.closed = true;
    this.client.close();
    this.db.close();
  }

  async drainAttachments(): Promise<void> {
    await Promise.allSettled([...this.pendingAttachments]);
  }

  private trackAttachment<T>(run: () => Promise<T>): Promise<T> {
    if (this.closed) return Promise.reject(new Error("Logger store is closed."));
    const task = run();
    this.pendingAttachments.add(task);
    return task.finally(() => {
      this.pendingAttachments.delete(task);
    });
  }

  /**
   * The open SQL Database handle and its stable storage name. Exposed only for
   * the synchronization module, which attaches the exact handle through the
   * public SDK seam; views never see them.
   */
  get database(): Database {
    return this.db;
  }

  get databaseName(): string | undefined {
    return this.db.storageName;
  }

  get fileSystemName(): string {
    return this.attachmentsName;
  }

  /** Store-level change notification for views (wraps the SQL commit subscription). */
  onChange(listener: () => void): () => void {
    return this.db.onCommit(listener);
  }

  // --- Logs and fields -------------------------------------------------------

  async createLog(log: Log, fields: Field[]): Promise<{ log: Log; fields: Field[] }> {
    const now = new Date().toISOString();
    const fullLog: Log = {
      ...log,
      id: log.id || newId(),
      createdAt: log.createdAt || now,
      updatedAt: log.updatedAt || now,
    };
    const fullFields = fields.map((field) => ({
      ...field,
      id: field.id || newId(),
      logId: fullLog.id,
      createdAt: field.createdAt || now,
      updatedAt: field.updatedAt || now,
    }));
    const issues = validateLog(fullLog, fullFields);
    if (issues.length > 0) throw new Error(`Invalid Log: ${issues.join(" ")}`);
    const tx = await this.client.transaction();
    try {
      await tx.executeRaw(
        "INSERT INTO logs (id, name, time_zone, grouping, first_weekday, schedule, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        [
          text(fullLog.id),
          text(fullLog.name),
          text(fullLog.timeZone),
          text(fullLog.history.grouping),
          int(fullLog.history.firstWeekday),
          fullLog.schedule ? text(JSON.stringify(fullLog.schedule)) : nil(),
          text(fullLog.createdAt),
          text(fullLog.updatedAt),
        ]
      );
      for (const field of fullFields) {
        await insertField(tx, field);
      }
      await tx.commit();
    } catch (error) {
      await tx.rollback().catch(() => {});
      throw error;
    } finally {
      tx.close();
    }
    return { log: fullLog, fields: fullFields };
  }

  async listLogs(): Promise<Log[]> {
    return this.client.execute("SELECT * FROM logs ORDER BY created_at ASC, id ASC", decodeLog);
  }

  /** Per-Log record totals for the logs list. */
  async logStats(): Promise<Map<string, LogStats>> {
    const entryCounts = await this.client.execute(
      "SELECT log_id, COUNT(*) FROM entries GROUP BY log_id",
      decodeGroupCount
    );
    const summaryCounts = await this.client.execute(
      "SELECT log_id, COUNT(*) FROM summaries GROUP BY log_id",
      decodeGroupCount
    );
    const stats = new Map<string, LogStats>();
    for (const { logId, count } of entryCounts) {
      stats.set(logId, { entries: count, summaries: 0, lastEntryAt: null });
    }
    for (const { logId, count } of summaryCounts) {
      const existing = stats.get(logId) ?? { entries: 0, summaries: 0, lastEntryAt: null };
      stats.set(logId, { ...existing, summaries: count });
    }
    const logs = await this.client.execute("SELECT id FROM logs", (row) => {
      const id = row["id"];
      return id?.type === "text" ? id.value : "";
    });
    for (const logId of logs) {
      const rows = await this.client.execute(
        "SELECT occurred_at FROM entries WHERE log_id = ? ORDER BY occurred_at DESC LIMIT 1",
        decodeOccurredAt,
        [text(logId)]
      );
      const existing = stats.get(logId) ?? { entries: 0, summaries: 0, lastEntryAt: null };
      stats.set(logId, { ...existing, lastEntryAt: rows[0] ?? null });
    }
    return stats;
  }

  /** Delete a Log and retain intents for its image content. */
  async deleteLog(logId: string): Promise<void> {
    const tx = await this.client.transaction();
    try {
      const attachments = await tx.execute(
        "SELECT * FROM attachments WHERE log_id = ?",
        decodeAttachment,
        [text(logId)]
      );
      for (const attachment of attachments) await retainAttachmentDeletion(tx, attachment);
      await tx.executeRaw("DELETE FROM attachments WHERE log_id = ?", [text(logId)]);
      await tx.executeRaw("DELETE FROM entries WHERE log_id = ?", [text(logId)]);
      await tx.executeRaw("DELETE FROM summaries WHERE log_id = ?", [text(logId)]);
      await tx.executeRaw("DELETE FROM fields WHERE log_id = ?", [text(logId)]);
      await tx.executeRaw("DELETE FROM logs WHERE id = ?", [text(logId)]);
      await tx.commit();
    } catch (error) {
      await tx.rollback().catch(() => {});
      throw error;
    } finally {
      tx.close();
    }
  }

  async getLog(logId: string): Promise<Log | undefined> {
    const rows = await this.client.execute("SELECT * FROM logs WHERE id = ?", decodeLog, [
      text(logId),
    ]);
    return rows[0];
  }

  async getFields(logId: string): Promise<Field[]> {
    return this.client.execute(
      "SELECT * FROM fields WHERE log_id = ? ORDER BY ord ASC, created_at ASC, id ASC",
      decodeField,
      [text(logId)]
    );
  }

  async getLogWithFields(logId: string): Promise<{ log: Log; fields: Field[] } | undefined> {
    const log = await this.getLog(logId);
    if (!log) return undefined;
    return { log, fields: await this.getFields(logId) };
  }

  async requireLog(logId: string): Promise<Log> {
    const log = await this.getLog(logId);
    if (!log) throw new Error(`Unknown Log "${logId}".`);
    return log;
  }

  async updateLog(
    logId: string,
    patch: Partial<Pick<Log, "name" | "timeZone" | "history" | "schedule">>
  ): Promise<Log> {
    const existing = await this.requireLog(logId);
    const log: Log = { ...existing, ...patch, id: logId, updatedAt: new Date().toISOString() };
    const issues = validateLog(log, await this.getFields(logId));
    if (issues.length > 0) throw new Error(`Invalid Log: ${issues.join(" ")}`);
    await this.client.executeRaw(
      "UPDATE logs SET name = ?, time_zone = ?, grouping = ?, first_weekday = ?, schedule = ?, updated_at = ? WHERE id = ?",
      [
        text(log.name),
        text(log.timeZone),
        text(log.history.grouping),
        int(log.history.firstWeekday),
        log.schedule ? text(JSON.stringify(log.schedule)) : nil(),
        text(log.updatedAt),
        text(logId),
      ]
    );
    return log;
  }

  /**
   * Replace the field set of a Log. Field type is immutable: changing the kind
   * of an existing field is rejected; create a replacement field and archive
   * the old one instead. Fields absent from `fields` are archived, never
   * deleted, so historical Entry values stay readable.
   */
  async saveFields(logId: string, fields: Field[]): Promise<Field[]> {
    const log = await this.requireLog(logId);
    const existing = await this.getFields(logId);
    const existingById = new Map(existing.map((field) => [field.id, field]));
    const now = new Date().toISOString();
    const fullFields = fields.map((field) => {
      const previous = field.id ? existingById.get(field.id) : undefined;
      if (previous && previous.kind !== field.kind) {
        throw new Error(
          `Field "${field.label}" cannot change type from "${previous.kind}" to "${field.kind}". Create a replacement field and archive the old one.`
        );
      }
      return {
        ...field,
        id: field.id || newId(),
        logId,
        createdAt: previous?.createdAt ?? now,
        updatedAt: now,
      };
    });
    for (const field of fullFields) {
      const issues = validateFieldDefinition(field);
      if (issues.length > 0) throw new Error(`Invalid field "${field.label}": ${issues.join(" ")}`);
    }
    const issues = validateLog(log, fullFields);
    if (issues.length > 0) throw new Error(`Invalid Log: ${issues.join(" ")}`);
    const keepIds = new Set(fullFields.map((field) => field.id));
    const tx = await this.client.transaction();
    try {
      for (const field of fullFields) {
        await upsertField(tx, field);
      }
      for (const previous of existing) {
        if (!keepIds.has(previous.id) && !previous.archived) {
          await tx.executeRaw("UPDATE fields SET archived = 1, updated_at = ? WHERE id = ?", [
            int(1),
            text(previous.id),
          ]);
        }
      }
      await tx.commit();
    } catch (error) {
      await tx.rollback().catch(() => {});
      throw error;
    } finally {
      tx.close();
    }
    return this.getFields(logId);
  }

  // --- Entries ---------------------------------------------------------------

  /**
   * Entries with their values assembled. Image membership is a row in
   * `attachments`, never a value inside the Entry row, so removing an image
   * never rewrites the Entry and a Concurrent edit cannot relive it.
   */
  async listEntries(logId: string): Promise<Entry[]> {
    return this.assembleEntries(await this.listEntryRows(logId));
  }

  private listEntryRows(logId: string): Promise<Entry[]> {
    return this.client.execute(
      "SELECT * FROM entries WHERE log_id = ? ORDER BY occurred_at DESC, created_at DESC, id DESC",
      decodeEntry,
      [text(logId)]
    );
  }

  async getEntry(entryId: string): Promise<Entry | undefined> {
    const rows = await this.client.execute("SELECT * FROM entries WHERE id = ?", decodeEntry, [
      text(entryId),
    ]);
    const [entry] = rows;
    if (!entry) return undefined;
    const images = new Map<string, Map<string, string[]>>();
    for (const { id, fieldId } of await this.listAttachmentsForEntry(entryId)) {
      addAttachmentId(images, entryId, fieldId, id);
    }
    return { ...entry, values: withImageValues(entry.values, images.get(entryId)) };
  }

  /** Fill in each Entry's image values from its live Attachment rows. */
  private async assembleEntries(rows: Entry[]): Promise<Entry[]> {
    if (rows.length === 0) return rows;
    const live = await this.liveAttachmentIds();
    return rows.map((entry) => ({
      ...entry,
      values: withImageValues(entry.values, live.get(entry.id)),
    }));
  }

  /** Live Attachment ids per Entry id and image field id. */
  private async liveAttachmentIds(): Promise<Map<string, Map<string, string[]>>> {
    const rows = await this.client.execute(
      `SELECT entry_id, field_id, id FROM attachments
       WHERE entry_id IS NOT NULL
         AND id NOT IN (SELECT id FROM attachment_deletion_intents)
       ORDER BY created_at ASC, id ASC`,
      (row) => row
    );
    const byEntry = new Map<string, Map<string, string[]>>();
    for (const row of rows) {
      const entryId = row["entry_id"];
      const fieldId = row["field_id"];
      const id = row["id"];
      if (entryId?.type !== "text" || fieldId?.type !== "text" || id?.type !== "text") continue;
      addAttachmentId(byEntry, entryId.value, fieldId.value, id.value);
    }
    return byEntry;
  }

  async listAttachmentsForEntry(entryId: string): Promise<Attachment[]> {
    return this.client.execute(
      `SELECT * FROM attachments WHERE entry_id = ?
       AND id NOT IN (SELECT id FROM attachment_deletion_intents)
       ORDER BY created_at ASC, id ASC`,
      decodeAttachment,
      [text(entryId)]
    );
  }

  /** Retained evidence, not authorization to delete a path. */
  async listAttachmentDeletionIntents(): Promise<AttachmentDeletionIntent[]> {
    return this.client.execute(
      "SELECT * FROM attachment_deletion_intents",
      decodeAttachmentDeletionIntent
    );
  }

  /** Number of removal intents whose image content is not yet retired. */
  async pendingAttachmentDeletions(): Promise<number> {
    const rows = await this.client.execute(
      "SELECT id FROM attachment_deletion_intents",
      (row) => row["id"]
    );
    return rows.length;
  }

  /**
   * Retire immutable paths before acknowledging their removal in SQL.
   * A failure keeps the intent so cleanup can resume in this workspace.
   */
  retryAttachmentDeletions(): Promise<void> {
    this.imageCleanup ??= this.trackAttachment(() => this.finishAttachmentDeletions()).finally(
      () => {
        this.imageCleanup = undefined;
      }
    );
    return this.imageCleanup;
  }

  private async finishAttachmentDeletions(): Promise<void> {
    while (!this.closed) {
      const intents = await this.listAttachmentDeletionIntents();
      if (intents.length === 0) return;
      const failures: string[] = [];
      for (const intent of intents) {
        if (this.closed) return;
        try {
          await this.retireAttachment(intent);
        } catch (cause) {
          failures.push(intent.path, cause instanceof Error ? cause.message : String(cause));
        }
      }
      if (failures.length > 0)
        throw new Error(`Image cleanup is incomplete: ${failures.join(" ")}`);
    }
  }

  private async retireAttachment(intent: AttachmentDeletionIntent): Promise<void> {
    await retireAttachmentPath(intent.path, this.attachmentsName);
    if (this.closed) return;
    const tx = await this.client.transaction();
    try {
      const kept = await tx.execute("SELECT id FROM attachments WHERE id = ?", (row) => row["id"], [
        text(intent.id),
      ]);
      if (kept.length > 0) {
        // A Concurrent replica re-published the reference; removal still wins.
        await tx.executeRaw("DELETE FROM attachments WHERE id = ?", [text(intent.id)]);
      }
      await tx.executeRaw("DELETE FROM attachment_deletion_intents WHERE id = ?", [
        text(intent.id),
      ]);
      await tx.commit();
    } catch (error) {
      await tx.rollback().catch(() => {});
      throw error;
    } finally {
      tx.close();
    }
  }

  async getAttachment(attachmentId: string): Promise<Attachment | undefined> {
    const rows = await this.client.execute(
      `SELECT * FROM attachments WHERE id = ?
       AND id NOT IN (SELECT id FROM attachment_deletion_intents)`,
      decodeAttachment,
      [text(attachmentId)]
    );
    return rows[0];
  }

  /** Read the current local revision without fetching content. */
  async readAttachment(attachmentId: string) {
    const attachment = await this.getAttachment(attachmentId);
    if (!attachment) return undefined;
    return this.trackAttachment(async () => {
      try {
        const fs = await openAttachmentsFileSystem(this.attachmentsName);
        if (!(await fs.hasContent(attachment.path))) {
          return { attachment, content: undefined, status: "pending" as const };
        }
        const bytes = await fs.read(attachment.path);
        return {
          attachment,
          content: new Blob([bytes.buffer as ArrayBuffer], { type: attachment.mediaType }),
          status: "local" as const,
        };
      } catch (cause) {
        const blocked = cause instanceof Error && "code" in cause && cause.code === "root-locked";
        return {
          attachment,
          content: undefined,
          status: blocked ? ("blocked" as const) : ("failed" as const),
        };
      }
    });
  }

  async createEntry(logId: string, draft: EntryDraft): Promise<Entry> {
    this.bindEntrySave(draft.save);
    if (draft.save?.recover) return draft.save.recover(draft);
    await this.requireLog(logId);
    const fields = await this.getFields(logId);
    const entry = await this.persistEntry(null, logId, draft, fields);
    return entry;
  }

  async updateEntry(entryId: string, draft: EntryDraft): Promise<Entry> {
    this.bindEntrySave(draft.save);
    if (draft.save?.recover) return draft.save.recover(draft);
    const existing = await this.getEntry(entryId);
    if (!existing) throw new Error(`Unknown Entry "${entryId}".`);
    const { expectedUpdatedAt, expectedValues } = draft.save ?? {};
    if (
      (expectedUpdatedAt && expectedUpdatedAt !== existing.updatedAt) ||
      (expectedValues &&
        draftContent(existing.occurredAt, expectedValues) !==
          draftContent(existing.occurredAt, existing.values))
    )
      throw new Error("This Entry changed. Open it again before editing.");
    const fields = await this.getFields(existing.logId);
    return this.persistEntry(existing, existing.logId, draft, fields);
  }

  private bindEntrySave(save: EntrySave | undefined): void {
    if (!save) return;
    if (this.closed || (save.store && save.store !== this))
      throw new Error("The Logger workspace changed.");
    save.store = this;
    save.id ??= newId();
  }

  /**
   * Caption text of an Entry's images: its notes, in field order. An explicit
   * caption on an Attachment wins; this only fills what has none.
   */
  private captionText(fields: Field[], values: EntryValues): string {
    const parts: string[] = [];
    for (const field of fields) {
      const value = values[field.id];
      if (value === undefined) continue;
      if (value.kind !== "shortText" && value.kind !== "multilineText") continue;
      const note = value.text.trim();
      if (note) parts.push(note);
    }
    return parts.join("\n").trim();
  }

  /**
   * Validate a draft, write new image bytes to the File System, then publish
   * Attachment metadata and the Entry through one SQL transaction. Failed
   * writes remain because another replica may publish the same path.
   */
  private async persistEntry(
    existing: Entry | null,
    logId: string,
    draft: EntryDraft,
    fields: Field[]
  ): Promise<Entry> {
    if (!isValidOccurredAt(draft.occurredAt)) {
      throw new Error("Entry needs a valid occurrence timestamp.");
    }
    const attachmentCounts: Record<string, number> = {};
    const referencedIds = new Set<string>();
    const fieldOfAttachment = new Map<string, string>();
    for (const [fieldId, value] of Object.entries(draft.values)) {
      if (value.kind !== "image") continue;
      attachmentCounts[fieldId] = value.attachmentIds.length;
      for (const id of value.attachmentIds) {
        referencedIds.add(id);
        const previous = fieldOfAttachment.get(id);
        if (previous && previous !== fieldId)
          throw new Error("An image belongs to one image field only.");
        fieldOfAttachment.set(id, fieldId);
      }
    }
    const issues = validateEntry(fields, draft.values, attachmentCounts, existing?.values);
    const messages = Object.values(issues).flat();
    if (messages.length > 0) throw new Error(messages.join(" "));

    const now = new Date().toISOString();
    // Notes are the caption of the Entry's images when the image has none yet.
    const noteCaption = this.captionText(fields, draft.values);
    const entry: Entry = {
      id: existing?.id ?? draft.save?.id ?? newId(),
      logId,
      occurredAt: draft.occurredAt,
      values: draft.values,
      createdAt: existing?.createdAt ?? now,
      updatedAt: now,
    };
    const newIds = new Set(draft.newAttachments.map(({ attachment }) => attachment.id));
    if (newIds.size !== draft.newAttachments.length) throw new Error("Duplicate new attachment.");
    for (const item of draft.newAttachments) {
      const attachmentIssues = validateAttachment(item.attachment);
      if (attachmentIssues.length > 0) throw new Error(attachmentIssues.join(" "));
      const { id, path, mediaType } = item.attachment;
      if (!/^[\w-]+$/.test(id) || path !== attachmentPath(id, mediaType)) {
        throw new Error("Invalid Logger attachment path.");
      }
      if (item.attachment.fieldId !== fieldOfAttachment.get(id))
        throw new Error(`Attachment "${id}" does not belong to the image field that lists it.`);
      if (!referencedIds.has(item.attachment.id)) {
        throw new Error(`Attachment "${item.attachment.id}" is not referenced by any image field.`);
      }
    }
    const revisions = new Map<string, { attachment: Attachment; revision: string }>();
    const nextScalars = scalarValues(draft.values);
    const entryChanged =
      existing === null ||
      existing.occurredAt !== draft.occurredAt ||
      JSON.stringify(scalarValues(existing.values)) !== JSON.stringify(nextScalars);
    const tx = await this.client.transaction();
    try {
      const existingAttachments = existing
        ? await tx.execute(
            `SELECT * FROM attachments WHERE entry_id = ?
             AND id NOT IN (SELECT id FROM attachment_deletion_intents)`,
            decodeAttachment,
            [text(entry.id)]
          )
        : [];
      if (existing) {
        const [current] = await tx.execute("SELECT * FROM entries WHERE id = ?", decodeEntry, [
          text(entry.id),
        ]);
        const images = new Map<string, string[]>();
        for (const { id, fieldId } of existingAttachments) {
          const ids = images.get(fieldId) ?? [];
          ids.push(id);
          images.set(fieldId, ids);
        }
        if (
          !current ||
          current.updatedAt !== existing.updatedAt ||
          draftContent(existing.occurredAt, existing.values) !==
            draftContent(current.occurredAt, withImageValues(current.values, images))
        )
          throw new Error("This Entry changed. Open it again before editing.");
      }
      const existingIds = new Set(existingAttachments.map(({ id }) => id));
      for (const id of referencedIds) {
        if (!newIds.has(id) && !existingIds.has(id)) {
          throw new Error(`Entry references unknown attachment "${id}".`);
        }
      }
      for (const { attachment, bytes } of draft.newAttachments) {
        const params = [text(attachment.id)];
        const live = await tx.execute(
          "SELECT id FROM attachments WHERE id = ?",
          (row) => row,
          params
        );
        const intents = await tx.execute(
          "SELECT id FROM attachment_deletion_intents WHERE id = ?",
          (row) => row,
          params
        );
        if (live.length || intents.length) throw new Error("Attachment identity cannot be reused.");
        const expected = {
          ...attachment,
          entryId: entry.id,
          caption: attachment.caption?.trim() || noteCaption || null,
        };
        await insertAttachment(tx, expected);
        const revision = await this.trackAttachment(() =>
          writeAttachmentContent(attachment, bytes, this.attachmentsName)
        );
        revisions.set(attachment.id, { attachment: expected, revision });
      }
      // Removing an image writes no Entry row: its reference is the Attachment
      // row. A Concurrent edit to a different field therefore survives, and the
      // removed image cannot come back through a stale whole-Entry write.
      if (!existing) {
        await tx.executeRaw(
          "INSERT INTO entries (id, log_id, occurred_at, values, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
          [
            text(entry.id),
            text(entry.logId),
            text(entry.occurredAt),
            text(JSON.stringify(nextScalars)),
            text(entry.createdAt),
            text(entry.updatedAt),
          ]
        );
      } else if (entryChanged) {
        await tx.executeRaw(
          "UPDATE entries SET occurred_at = ?, values = ?, updated_at = ? WHERE id = ?",
          [
            text(entry.occurredAt),
            text(JSON.stringify(nextScalars)),
            text(entry.updatedAt),
            text(entry.id),
          ]
        );
      }
      // Records saved before notes became captions still read their image caption.
      if (noteCaption) {
        for (const attachment of existingAttachments) {
          if (!referencedIds.has(attachment.id)) continue;
          if (attachment.caption?.trim()) continue;
          await tx.executeRaw("UPDATE attachments SET caption = ? WHERE id = ?", [
            text(noteCaption),
            text(attachment.id),
          ]);
        }
      }
      for (const attachment of existingAttachments) {
        if (referencedIds.has(attachment.id)) continue;
        await retainAttachmentDeletion(tx, attachment);
        await tx.executeRaw("DELETE FROM attachments WHERE id = ?", [text(attachment.id)]);
      }
    } catch (error) {
      await tx.rollback().catch(() => {});
      tx.close();

      throw error;
    }
    try {
      await tx.commit();
    } catch (error) {
      if (!(error instanceof CommitError) || !draft.save) throw error;
      const expectedContent = draftContent(entry.occurredAt, entry.values);
      const expectedUpdatedAt = entryChanged ? entry.updatedAt : existing?.updatedAt;
      draft.save.recover = async (retry) => {
        if (draftContent(retry.occurredAt, retry.values) !== expectedContent) {
          throw new Error("An earlier save is unconfirmed. Restore that draft to check the save.");
        }
        try {
          const current = await this.getEntry(entry.id);
          if (
            current?.updatedAt === expectedUpdatedAt &&
            current &&
            current.logId === logId &&
            draftContent(current.occurredAt, current.values) === expectedContent
          ) {
            for (const { attachment, revision } of revisions.values()) {
              const reference = await this.getAttachment(attachment.id);
              if (
                reference?.entryId !== entry.id ||
                reference.fieldId !== attachment.fieldId ||
                reference.path !== attachment.path ||
                !(await this.trackAttachment(async () => {
                  const fs = await openAttachmentsFileSystem(this.attachmentsName);
                  return (
                    (await fs.hasContent(attachment.path)) &&
                    (await fs.contentIsCurrent(attachment.path, revision))
                  );
                }))
              ) {
                throw new Error("The saved image is unavailable.");
              }
            }
            if (!this.closed) return current;
          }
        } catch (cause) {
          throw new Error("Save is unconfirmed. Save again to check the stored Entry and images.", {
            cause,
          });
        }
        throw new Error("Save is unconfirmed. Save again to check the stored Entry and images.");
      };
      return draft.save.recover(draft);
    } finally {
      tx.close();
    }
    return entry;
  }

  /** Delete an Entry and retain intents for its image content. */
  async deleteEntry(entryId: string): Promise<void> {
    const tx = await this.client.transaction();
    try {
      const attachments = await tx.execute(
        "SELECT * FROM attachments WHERE entry_id = ?",
        decodeAttachment,
        [text(entryId)]
      );
      for (const attachment of attachments) await retainAttachmentDeletion(tx, attachment);
      await tx.executeRaw("DELETE FROM attachments WHERE entry_id = ?", [text(entryId)]);
      await tx.executeRaw("DELETE FROM entries WHERE id = ?", [text(entryId)]);
      await tx.commit();
    } catch (error) {
      await tx.rollback().catch(() => {});
      throw error;
    } finally {
      tx.close();
    }
  }

  // --- Summaries ---------------------------------------------------------------

  async listSummaries(logId: string): Promise<Summary[]> {
    return this.client.execute(
      "SELECT * FROM summaries WHERE log_id = ? ORDER BY occurred_at DESC, created_at DESC, id DESC",
      decodeSummary,
      [text(logId)]
    );
  }

  async createSummary(
    logId: string,
    summary: { occurredAt: string; text: string }
  ): Promise<Summary> {
    await this.requireLog(logId);
    return this.persistSummary(null, logId, summary);
  }

  async updateSummary(
    summaryId: string,
    patch: { occurredAt?: string; text?: string }
  ): Promise<Summary> {
    const rows = await this.client.execute("SELECT * FROM summaries WHERE id = ?", decodeSummary, [
      text(summaryId),
    ]);
    const existing = rows[0];
    if (!existing) throw new Error(`Unknown Summary "${summaryId}".`);
    return this.persistSummary(existing, existing.logId, {
      occurredAt: patch.occurredAt ?? existing.occurredAt,
      text: patch.text ?? existing.text,
    });
  }

  private async persistSummary(
    existing: Summary | null,
    logId: string,
    draft: { occurredAt: string; text: string }
  ): Promise<Summary> {
    if (!isValidOccurredAt(draft.occurredAt)) {
      throw new Error("Summary needs a valid occurrence timestamp.");
    }
    if (!draft.text.trim()) throw new Error("Summary text is required.");
    const now = new Date().toISOString();
    const summary: Summary = {
      id: existing?.id ?? newId(),
      logId,
      occurredAt: draft.occurredAt,
      text: draft.text,
      createdAt: existing?.createdAt ?? now,
      updatedAt: now,
    };
    if (existing) {
      await this.client.executeRaw(
        "UPDATE summaries SET occurred_at = ?, text = ?, updated_at = ? WHERE id = ?",
        [text(summary.occurredAt), text(summary.text), text(summary.updatedAt), text(summary.id)]
      );
    } else {
      await this.client.executeRaw(
        "INSERT INTO summaries (id, log_id, occurred_at, text, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
        [
          text(summary.id),
          text(summary.logId),
          text(summary.occurredAt),
          text(summary.text),
          text(summary.createdAt),
          text(summary.updatedAt),
        ]
      );
    }
    return summary;
  }

  async deleteSummary(summaryId: string): Promise<void> {
    await this.client.executeRaw("DELETE FROM summaries WHERE id = ?", [text(summaryId)]);
  }

  // --- Read models ---------------------------------------------------------------

  /** One read model for the history view: Log, fields, and all its records. */
  async readHistory(logId: string): Promise<LogHistory> {
    const [log, fields, entries, summaries, attachments] = await Promise.all([
      this.requireLog(logId),
      this.getFields(logId),
      this.listEntryRows(logId),
      this.listSummaries(logId),
      this.client.execute(
        `SELECT * FROM attachments WHERE log_id = ?
         AND id NOT IN (SELECT id FROM attachment_deletion_intents)
         ORDER BY created_at ASC, id ASC`,
        decodeAttachment,
        [text(logId)]
      ),
    ]);
    const byEntry = new Map<string, Map<string, string[]>>();
    for (const { id, entryId, fieldId } of attachments) {
      if (entryId !== null) addAttachmentId(byEntry, entryId, fieldId, id);
    }
    return {
      log,
      fields,
      entries: entries.map((entry) => ({
        ...entry,
        values: withImageValues(entry.values, byEntry.get(entry.id)),
      })),
      summaries,
      attachments,
    };
  }
}

async function insertField(
  tx: { executeRaw(sql: string, params?: SqlValue[]): Promise<unknown> },
  field: Field
): Promise<void> {
  await tx.executeRaw(
    "INSERT INTO fields (id, log_id, kind, label, help_text, required, ord, archived, config, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    [
      text(field.id),
      text(field.logId),
      text(field.kind),
      text(field.label),
      text(field.helpText),
      int(field.required ? 1 : 0),
      int(field.order),
      int(field.archived ? 1 : 0),
      text(JSON.stringify(field.config)),
      text(field.createdAt),
      text(field.updatedAt),
    ]
  );
}

async function upsertField(
  tx: { executeRaw(sql: string, params?: SqlValue[]): Promise<unknown> },
  field: Field
): Promise<void> {
  await tx.executeRaw(
    `INSERT INTO fields (id, log_id, kind, label, help_text, required, ord, archived, config, created_at, updated_at)
     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
     ON CONFLICT(id) DO UPDATE SET kind = excluded.kind, label = excluded.label, help_text = excluded.help_text,
       required = excluded.required, ord = excluded.ord, archived = excluded.archived, config = excluded.config,
       updated_at = excluded.updated_at`,
    [
      text(field.id),
      text(field.logId),
      text(field.kind),
      text(field.label),
      text(field.helpText),
      int(field.required ? 1 : 0),
      int(field.order),
      int(field.archived ? 1 : 0),
      text(JSON.stringify(field.config)),
      text(field.createdAt),
      text(field.updatedAt),
    ]
  );
}

async function retainAttachmentDeletion(tx: Transaction, attachment: Attachment): Promise<void> {
  await tx.executeRaw(
    "INSERT INTO attachment_deletion_intents (id, path) VALUES (?, ?) ON CONFLICT (id) DO NOTHING",
    [text(attachment.id), text(attachment.path)]
  );
}

async function insertAttachment(
  tx: { executeRaw(sql: string, params?: SqlValue[]): Promise<unknown> },
  attachment: Attachment
): Promise<void> {
  await tx.executeRaw(
    "INSERT INTO attachments (id, log_id, entry_id, field_id, path, media_type, size_bytes, width, height, caption, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    [
      text(attachment.id),
      text(attachment.logId),
      attachment.entryId ? text(attachment.entryId) : nil(),
      text(attachment.fieldId),
      text(attachment.path),
      text(attachment.mediaType),
      int(attachment.sizeBytes),
      attachment.width === null ? nil() : int(attachment.width),
      attachment.height === null ? nil() : int(attachment.height),
      attachment.caption ? text(attachment.caption) : nil(),
      text(attachment.createdAt),
    ]
  );
}

export { loggerHistoryRecords, validateLoggerDatabase } from "./schema";
export { LOGGER_DATABASE_NAME, LOGGER_SCHEMA };
