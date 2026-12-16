import { Database, type HistoryRecord, type Row, type SqlValue } from "@ofsdk/sql";
import { type Attachment, attachmentPath, validateAttachment } from "$lib/domain/attachment";
import { type Entry, isValidOccurredAt } from "$lib/domain/entry";
import { type Field, fieldKinds, validateFieldDefinition } from "$lib/domain/fields";
import { groupings, type Log } from "$lib/domain/log";
import { validateSchedule } from "$lib/domain/schedule";
import { isValidTimeZone, parseDate } from "$lib/domain/time";

/** Stable SQL Database name and Storage creation key for all Logger records. */
export const LOGGER_DATABASE_NAME = "logger";

export const LOGGER_SCHEMA = `
CREATE TABLE IF NOT EXISTS logs (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  time_zone TEXT NOT NULL,
  grouping TEXT NOT NULL DEFAULT 'day',
  first_weekday INTEGER NOT NULL DEFAULT 1,
  schedule TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS fields (
  id TEXT PRIMARY KEY,
  log_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  label TEXT NOT NULL,
  help_text TEXT NOT NULL DEFAULT '',
  required INTEGER NOT NULL DEFAULT 0,
  ord INTEGER NOT NULL DEFAULT 0,
  archived INTEGER NOT NULL DEFAULT 0,
  config TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_fields_log ON fields(log_id);
CREATE TABLE IF NOT EXISTS entries (
  id TEXT PRIMARY KEY,
  log_id TEXT NOT NULL,
  occurred_at TEXT NOT NULL,
  values TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_entries_log ON entries(log_id, occurred_at);
CREATE TABLE IF NOT EXISTS summaries (
  id TEXT PRIMARY KEY,
  log_id TEXT NOT NULL,
  occurred_at TEXT NOT NULL,
  text TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_summaries_log ON summaries(log_id, occurred_at);
CREATE TABLE IF NOT EXISTS attachments (
  id TEXT PRIMARY KEY,
  log_id TEXT NOT NULL,
  entry_id TEXT,
  field_id TEXT NOT NULL,
  path TEXT NOT NULL UNIQUE,
  media_type TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  width INTEGER,
  height INTEGER,
  caption TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_attachments_log ON attachments(log_id);
CREATE INDEX IF NOT EXISTS idx_attachments_entry ON attachments(entry_id);
CREATE TABLE IF NOT EXISTS attachment_deletion_intents (
  id TEXT PRIMARY KEY,
  path TEXT NOT NULL
);
`;

// No resolveBy: Logger rows are updated partially (e.g. only `archived`), and
// the engine requires every resolve_by column to be co-written in one change.
// Disjoint-row merges need no selector; same-row conflicts surface as errors.
export const loggerHistoryRecords: HistoryRecord[] = [
  {
    table: "logs",
    identity: "id",
    stable: ["created_at"],
    envelope: ["name", "time_zone", "grouping", "first_weekday", "schedule", "updated_at"],
  },
  {
    table: "fields",
    identity: "id",
    stable: ["log_id", "created_at"],
    envelope: ["kind", "label", "help_text", "required", "ord", "archived", "config", "updated_at"],
  },
  {
    table: "entries",
    identity: "id",
    stable: ["log_id", "created_at"],
    envelope: ["occurred_at", "values", "updated_at"],
  },
  {
    table: "summaries",
    identity: "id",
    stable: ["log_id", "created_at"],
    envelope: ["occurred_at", "text", "updated_at"],
  },
  {
    table: "attachments",
    identity: "id",
    stable: ["log_id", "field_id", "created_at", "path"],
    envelope: ["entry_id", "media_type", "size_bytes", "width", "height", "caption"],
  },
  {
    table: "attachment_deletion_intents",
    identity: "id",
    envelope: ["path"],
  },
];

// --- row codecs: SQL rows <-> validated domain records ---------------------
// Domain validation stays independent from SQL row decoding: rows are decoded
// to plain JSON, then validated through the domain module.

function parseJson(text: string, what: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    throw new Error(`Invalid Logger ${what}: not valid JSON.`);
  }
}

function cellOf(row: Row, key: string): SqlValue | undefined {
  return row[key];
}

export function decodeLog(row: Row): Log {
  const scheduleCell = cellOf(row, "schedule");
  return {
    id: expectText(row, "id", "logs.id"),
    name: expectText(row, "name", "logs.name"),
    timeZone: expectText(row, "time_zone", "logs.time_zone"),
    history: {
      grouping: expectText(row, "grouping", "logs.grouping") as Log["history"]["grouping"],
      firstWeekday: expectInteger(row, "first_weekday", "logs.first_weekday"),
    },
    schedule:
      scheduleCell && scheduleCell.type !== "null"
        ? (parseJson(expectText(row, "schedule", "logs.schedule"), "schedule") as Log["schedule"])
        : null,
    createdAt: expectText(row, "created_at", "logs.created_at"),
    updatedAt: expectText(row, "updated_at", "logs.updated_at"),
  };
}

export function decodeField(row: Row): Field {
  return {
    id: expectText(row, "id", "fields.id"),
    logId: expectText(row, "log_id", "fields.log_id"),
    kind: expectText(row, "kind", "fields.kind") as Field["kind"],
    label: expectText(row, "label", "fields.label"),
    helpText: expectText(row, "help_text", "fields.help_text"),
    required: expectInteger(row, "required", "fields.required") === 1,
    order: expectInteger(row, "ord", "fields.ord"),
    archived: expectInteger(row, "archived", "fields.archived") === 1,
    config: parseJson(
      expectText(row, "config", "fields.config"),
      "field config"
    ) as Field["config"],
    createdAt: expectText(row, "created_at", "fields.created_at"),
    updatedAt: expectText(row, "updated_at", "fields.updated_at"),
  };
}

export function decodeEntry(row: Row): Entry {
  return {
    id: expectText(row, "id", "entries.id"),
    logId: expectText(row, "log_id", "entries.log_id"),
    occurredAt: expectText(row, "occurred_at", "entries.occurred_at"),
    values: parseJson(
      expectText(row, "values", "entries.values"),
      "entry values"
    ) as Entry["values"],
    createdAt: expectText(row, "created_at", "entries.created_at"),
    updatedAt: expectText(row, "updated_at", "entries.updated_at"),
  };
}

export function decodeSummary(row: Row): {
  id: string;
  logId: string;
  occurredAt: string;
  text: string;
  createdAt: string;
  updatedAt: string;
} {
  return {
    id: expectText(row, "id", "summaries.id"),
    logId: expectText(row, "log_id", "summaries.log_id"),
    occurredAt: expectText(row, "occurred_at", "summaries.occurred_at"),
    text: expectText(row, "text", "summaries.text"),
    createdAt: expectText(row, "created_at", "summaries.created_at"),
    updatedAt: expectText(row, "updated_at", "summaries.updated_at"),
  };
}

export function decodeAttachment(row: Row): Attachment {
  const entryId = cellOf(row, "entry_id");
  const width = cellOf(row, "width");
  const height = cellOf(row, "height");
  const caption = cellOf(row, "caption");
  return {
    id: expectText(row, "id", "attachments.id"),
    logId: expectText(row, "log_id", "attachments.log_id"),
    entryId:
      entryId && entryId.type !== "null"
        ? expectText(row, "entry_id", "attachments.entry_id")
        : null,
    fieldId: expectText(row, "field_id", "attachments.field_id"),
    path: expectText(row, "path", "attachments.path"),
    mediaType: expectText(row, "media_type", "attachments.media_type"),
    sizeBytes: expectInteger(row, "size_bytes", "attachments.size_bytes"),
    width: width && width.type !== "null" ? expectInteger(row, "width", "attachments.width") : null,
    height:
      height && height.type !== "null" ? expectInteger(row, "height", "attachments.height") : null,
    caption:
      caption && caption.type !== "null" ? expectText(row, "caption", "attachments.caption") : null,
    createdAt: expectText(row, "created_at", "attachments.created_at"),
  };
}

export interface AttachmentDeletionIntent {
  id: string;
  path: string;
}

export function decodeAttachmentDeletionIntent(row: Row): AttachmentDeletionIntent {
  const id = expectText(row, "id", "attachment_deletion_intents.id");
  const path = expectText(row, "path", "attachment_deletion_intents.path");
  if (
    !/^[\w-]+$/.test(id) ||
    !["image/webp", "image/png", "image/jpeg"].some((type) => path === attachmentPath(id, type))
  ) {
    throw new Error("Invalid Logger attachment deletion intent path.");
  }
  return { id, path };
}

function cellType(cell: SqlValue | undefined): string {
  return cell === undefined ? "missing" : cell.type;
}

function expectText(row: Row, column: string, what: string): string {
  const cell = cellOf(row, column);
  if (
    cell === undefined ||
    (cell.type !== "text" && cell.type !== "uuid") ||
    typeof cell.value !== "string"
  ) {
    throw new Error(`Invalid Logger row: ${what} must be text, got ${cellType(cell)}.`);
  }
  return cell.value;
}

function expectInteger(row: Row, column: string, what: string): number {
  const cell = cellOf(row, column);
  if (cell === undefined || cell.type !== "integer" || typeof cell.value !== "string") {
    throw new Error(`Invalid Logger row: ${what} must be an integer, got ${cellType(cell)}.`);
  }
  return Number.parseInt(cell.value, 10);
}

// --- whole-database validation used by the synchronization stage ----------

export async function validateLoggerDatabase(database: Database): Promise<void> {
  const reference = await Database.inMemory();
  const client = reference.client();
  try {
    await client.executeRaw(LOGGER_SCHEMA);
    const staged = await database.stageHistory(reference, loggerHistoryRecords);
    staged.close();
  } finally {
    client.close();
    reference.close();
  }
  const check = database.client();
  try {
    const logs = await check.execute("SELECT * FROM logs", decodeLog);
    for (const log of logs) {
      if (!groupings.includes(log.history.grouping)) throw new Error("Invalid Logger grouping.");
      if (!isValidTimeZone(log.timeZone)) throw new Error("Invalid Logger time zone.");
      if (log.schedule) {
        const issues = validateSchedule(log.schedule);
        if (issues.length > 0)
          throw new Error(`Invalid Logger reminder schedule: ${issues.join(" ")}`);
      }
    }
    const fields = await check.execute("SELECT * FROM fields", decodeField);
    for (const field of fields) {
      if (!fieldKinds.includes(field.kind)) throw new Error("Invalid Logger field kind.");
      const issues = validateFieldDefinition(field);
      if (issues.length > 0)
        throw new Error(`Invalid Logger field "${field.label}": ${issues.join(" ")}`);
    }
    const entries = await check.execute("SELECT * FROM entries", decodeEntry);
    for (const entry of entries) {
      if (!isValidOccurredAt(entry.occurredAt)) throw new Error("Invalid Logger entry timestamp.");
    }
    const summaries = await check.execute("SELECT * FROM summaries", decodeSummary);
    for (const summary of summaries) {
      if (!isValidOccurredAt(summary.occurredAt))
        throw new Error("Invalid Logger summary timestamp.");
    }
    const attachments = await check.execute("SELECT * FROM attachments", decodeAttachment);
    for (const attachment of attachments) {
      if (
        !/^[\w-]+$/.test(attachment.id) ||
        !/^[\w-]+$/.test(attachment.fieldId) ||
        attachment.path !== attachmentPath(attachment.id, attachment.mediaType)
      )
        throw new Error("Invalid Logger attachment path.");
      const issues = validateAttachment(attachment);
      if (issues.length > 0) throw new Error(`Invalid Logger attachment: ${issues.join(" ")}`);
      if (
        parseDate(attachment.createdAt) === undefined &&
        Number.isNaN(Date.parse(attachment.createdAt))
      ) {
        throw new Error("Invalid Logger attachment timestamp.");
      }
    }
    await check.execute(
      "SELECT * FROM attachment_deletion_intents",
      decodeAttachmentDeletionIntent
    );
  } finally {
    check.close();
  }
}
