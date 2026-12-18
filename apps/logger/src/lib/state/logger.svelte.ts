/**
 * Reactive application state over the Logger store. Views read `loggerState`
 * and `LogController` and never touch SQL, the File System, or the SDK.
 */

import {
  type Attachment,
  browserTimeZone,
  type Entry,
  type EntryValues,
  type Field,
  type Grouping,
  getTemplate,
  groupHistory,
  instantiateTemplate,
  type Log,
  type ReminderSchedule,
  type Summary,
  type TemplateConfiguration,
  templates,
} from "$lib/domain";
import type { NewAttachment } from "$lib/store/attachments";
import { type EntryDraft, LoggerStore, type LogHistory, type LogStats } from "$lib/store/logger";

function message(cause: unknown, fallback: string): string {
  return cause instanceof Error ? cause.message : fallback;
}

class LoggerState {
  store: LoggerStore | undefined;
  ready = $state(false);
  error = $state<string | null>(null);
  logs = $state<Log[]>([]);
  /** Entry totals per Log id, for the logs list. */
  logStats = $state<Map<string, LogStats>>(new Map());
  groupingOverrides = $state<Record<string, Grouping | undefined>>({});
  /** Removals whose image content is not yet retired. */
  pendingImageCleanup = $state(0);

  private startup: Promise<LoggerStore> | undefined;
  private unsubscribe: (() => void) | undefined;
  private listeners = new Set<() => void>();

  /** Open the local store. Never requires Node discovery, OIDC, or a network. */
  start(): Promise<LoggerStore> {
    this.startup ??= this.open().catch((cause) => {
      this.startup = undefined;
      this.error = message(cause, "Could not open local Logger storage.");
      throw cause;
    });
    return this.startup;
  }

  private async open(): Promise<LoggerStore> {
    const store = await LoggerStore.open();
    try {
      this.logs = await store.listLogs();
    } catch (cause) {
      store.close();
      throw cause;
    }
    this.store = store;
    this.logStats = await store.logStats();
    this.pendingImageCleanup = await store.pendingAttachmentDeletions();
    this.unsubscribe = store.onChange(() => void this.refresh());
    this.ready = true;
    this.error = null;
    return store;
  }

  private requireStore(): LoggerStore {
    if (!this.store) throw new Error("Logger store is not open.");
    return this.store;
  }

  onChange(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  async refresh(): Promise<void> {
    if (!this.store) return;
    this.logs = await this.store.listLogs();
    this.logStats = await this.store.logStats();
    this.pendingImageCleanup = await this.store.pendingAttachmentDeletions();
    for (const listener of this.listeners) listener();
  }

  /**
   * Resume the image half of removals. Called after a sync exchange, because a
   * removal committed on another device arrives with its intent.
   */
  async retryImageCleanup(): Promise<void> {
    if (!this.store) return;
    try {
      await this.store.retryAttachmentDeletions();
      this.error = null;
    } catch (cause) {
      this.error = message(cause, "Image cleanup is incomplete. Reload Logger to try again.");
    } finally {
      await this.refresh();
    }
  }

  stop(): void {
    this.unsubscribe?.();
    this.unsubscribe = undefined;
  }

  async createLogFromTemplate(
    templateId: string,
    configuration?: TemplateConfiguration
  ): Promise<Log> {
    await this.start();
    const template = getTemplate(templateId);
    if (!template) throw new Error(`Unknown Template "${templateId}".`);
    const now = new Date().toISOString();
    const { log, fields } = instantiateTemplate(template, now, browserTimeZone(), configuration);
    const created = await this.requireStore().createLog(log, fields);
    await this.refresh();
    return created.log;
  }

  async renameLog(logId: string, name: string): Promise<void> {
    await this.requireStore().updateLog(logId, { name: name.trim() });
    await this.refresh();
  }

  async deleteLog(logId: string): Promise<void> {
    await this.requireStore().deleteLog(logId);
    await this.refresh();
  }

  async createBlankLog(name: string): Promise<Log> {
    await this.start();
    const now = new Date().toISOString();
    const log: Log = {
      id: crypto.randomUUID(),
      name: name.trim(),
      timeZone: browserTimeZone(),
      history: { grouping: "day", firstWeekday: 1 },
      schedule: null,
      createdAt: now,
      updatedAt: now,
    };
    const created = await this.requireStore().createLog(log, []);
    await this.refresh();
    return created.log;
  }
}

export const loggerState = new LoggerState();
export { templates };

/** Reactive per-Log view model: history read model, grouping, and operations. */
export class LogController {
  history = $state<LogHistory | undefined>(undefined);

  error = $state<string | null>(null);

  private unsubscribe: (() => void) | undefined;

  readonly logId: string;

  constructor(logId: string) {
    this.logId = logId;
  }

  get groupingOverride(): Grouping | undefined {
    return loggerState.groupingOverrides[this.logId];
  }

  set groupingOverride(value: Grouping | undefined) {
    if (value === undefined) delete loggerState.groupingOverrides[this.logId];
    else loggerState.groupingOverrides[this.logId] = value;
  }

  private get store(): LoggerStore {
    const store = loggerState.store;
    if (!store) throw new Error("Logger store is not open.");
    return store;
  }

  async start(): Promise<void> {
    await loggerState.start();
    await this.load();
    this.unsubscribe = loggerState.onChange(() => void this.load());
  }

  stop(): void {
    this.unsubscribe?.();
    this.unsubscribe = undefined;
  }

  async load(): Promise<void> {
    try {
      this.history = await this.store.readHistory(this.logId);
      this.error = null;
    } catch (cause) {
      this.error = message(cause, "Could not load this Log.");
    }
  }

  get log(): Log | undefined {
    return this.history?.log;
  }

  get fields(): Field[] {
    return this.history?.fields ?? [];
  }

  get activeFields(): Field[] {
    return this.fields.filter((field) => !field.archived);
  }

  get entriesById(): Map<string, Entry> {
    return new Map((this.history?.entries ?? []).map((entry) => [entry.id, entry]));
  }

  get summariesById(): Map<string, Summary> {
    return new Map((this.history?.summaries ?? []).map((summary) => [summary.id, summary]));
  }

  get attachmentsById(): Map<string, Attachment> {
    return new Map(
      (this.history?.attachments ?? []).map((attachment) => [attachment.id, attachment])
    );
  }

  /** Newest-first display groups; Summaries appear with the group containing their instant. */
  get groups() {
    const history = this.history;
    if (!history) return [];
    const grouping = this.groupingOverride ?? history.log.history.grouping;
    const items = [
      ...history.entries.map((entry) => ({
        id: entry.id,
        kind: "entry" as const,
        occurredAt: entry.occurredAt,
      })),
      ...history.summaries.map((summary) => ({
        id: summary.id,
        kind: "summary" as const,
        occurredAt: summary.occurredAt,
      })),
    ];
    return groupHistory(items, grouping, history.log.timeZone, history.log.history.firstWeekday);
  }

  async updateLog(
    patch: Partial<Pick<Log, "name" | "timeZone" | "history" | "schedule">>
  ): Promise<void> {
    await this.store.updateLog(this.logId, patch);
    await this.load();
    await loggerState.refresh();
  }

  async saveFields(fields: Field[]): Promise<void> {
    await this.store.saveFields(this.logId, fields);
    await this.load();
  }

  async createEntry(draft: EntryDraft): Promise<Entry> {
    const entry = await this.store.createEntry(this.logId, draft);
    await this.load();
    return entry;
  }

  async updateEntry(entryId: string, draft: EntryDraft): Promise<Entry> {
    const entry = await this.store.updateEntry(entryId, draft);
    await this.load();
    return entry;
  }

  async deleteEntry(entryId: string): Promise<void> {
    await this.store.deleteEntry(entryId);
    await this.load();
  }

  async createSummary(summary: { occurredAt: string; text: string }): Promise<void> {
    await this.store.createSummary(this.logId, summary);
    await this.load();
  }

  async updateSummary(
    summaryId: string,
    patch: { occurredAt?: string; text?: string }
  ): Promise<void> {
    await this.store.updateSummary(summaryId, patch);
    await this.load();
  }

  async deleteSummary(summaryId: string): Promise<void> {
    await this.store.deleteSummary(summaryId);
    await this.load();
  }

  async readAttachment(attachmentId: string) {
    return this.store.readAttachment(attachmentId);
  }
}

export type { EntryDraft, EntryValues, NewAttachment, ReminderSchedule };
