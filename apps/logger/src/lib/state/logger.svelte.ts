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
import { closeAttachmentsFileSystem, type NewAttachment } from "$lib/store/attachments";
import { type EntryDraft, LoggerStore, type LogHistory, type LogStats } from "$lib/store/logger";
import { type LoggerWorkspace, readActiveWorkspace } from "$lib/store/workspace";

function message(cause: unknown, fallback: string): string {
  return cause instanceof Error ? cause.message : fallback;
}

class LoggerState {
  store: LoggerStore | undefined;
  workspace = $state.raw<LoggerWorkspace | undefined>(undefined);
  ready = $state(false);
  error = $state<string | null>(null);
  logs = $state<Log[]>([]);
  /** Entry totals per Log id, for the logs list. */
  logStats = $state<Map<string, LogStats>>(new Map());
  groupingOverrides = $state<Record<string, Grouping | undefined>>({});
  /** Removals whose image content is not yet retired. */
  pendingImageCleanup = $state(0);
  imageCleanupError = $state<string | null>(null);

  private transition: Promise<unknown> = Promise.resolve();
  private unsubscribe: (() => void) | undefined;
  private listeners = new Set<() => void>();

  private enqueue<T>(task: () => Promise<T>): Promise<T> {
    const result = this.transition.then(task, task);
    this.transition = result.catch(() => {});
    return result;
  }

  /** Hide the previous workspace's view state immediately while switching accounts. */
  beginWorkspaceSwitch(): void {
    this.stop();
    this.ready = false;
    this.logs = [];
    this.logStats = new Map();
    this.groupingOverrides = {};
    this.pendingImageCleanup = 0;
    this.imageCleanupError = null;
    this.error = null;
    for (const listener of this.listeners) listener();
  }

  /** Open the local store. Never requires Node discovery, OIDC, or a network. */
  start(): Promise<LoggerStore> {
    return this.enqueue(async () => {
      if (this.store && this.ready) return this.store;
      try {
        return (await this.applyWorkspace(await readActiveWorkspace())).store;
      } catch (cause) {
        this.error = message(cause, "Could not open local Logger storage.");
        throw cause;
      }
    });
  }

  /** Switch to the requested local workspace, skipping reopen when storage names match. */
  openWorkspace(target: LoggerWorkspace): Promise<{ store: LoggerStore; switched: boolean }> {
    return this.enqueue(async () => {
      try {
        return await this.applyWorkspace(target);
      } catch (cause) {
        this.error = message(cause, "Could not open local Logger storage.");
        throw cause;
      }
    });
  }

  private async loadSnapshot(store: LoggerStore): Promise<void> {
    const [logs, logStats, pendingImageCleanup] = await Promise.all([
      store.listLogs(),
      store.logStats(),
      store.pendingAttachmentDeletions(),
    ]);
    this.logs = logs;
    this.logStats = logStats;
    this.pendingImageCleanup = pendingImageCleanup;
  }

  private async applyWorkspace(
    target: LoggerWorkspace
  ): Promise<{ store: LoggerStore; switched: boolean }> {
    const current = this.store;
    if (
      current &&
      current.databaseName === target.databaseName &&
      current.fileSystemName === target.fileSystemName
    ) {
      this.workspace = target;
      if (!this.ready) {
        await this.loadSnapshot(current);
        this.ready = true;
        this.error = null;
        for (const listener of this.listeners) listener();
      } else {
        this.error = null;
      }
      return { store: current, switched: false };
    }

    const previousFs = current?.fileSystemName;
    this.store = undefined;
    this.workspace = undefined;
    this.beginWorkspaceSwitch();
    if (current) {
      current.close();
      await current.drainAttachments();
    }
    if (previousFs) await closeAttachmentsFileSystem(previousFs);

    const store = await LoggerStore.open({
      databaseName: target.databaseName,
      fileSystemName: target.fileSystemName,
    });
    let changedWhileOpening = false;
    const earlyUnsubscribe = store.onChange(() => {
      changedWhileOpening = true;
    });
    try {
      await this.loadSnapshot(store);
    } catch (cause) {
      earlyUnsubscribe();
      store.close();
      throw cause;
    }
    earlyUnsubscribe();
    this.store = store;
    this.workspace = target;
    let commit = 0;
    const triggerRefresh = (pending: number) => {
      void this.enqueue(async () => {
        if (this.store !== store || pending !== commit) return;
        try {
          await this.refresh();
          if (this.store === store && this.pendingImageCleanup > 0) await this.retryImageCleanup();
        } catch (cause) {
          if (this.store === store && pending === commit) {
            this.error = message(cause, "Could not refresh local Logger data.");
          }
        }
      });
    };
    this.unsubscribe = store.onChange(() => {
      triggerRefresh(++commit);
    });
    if (changedWhileOpening) triggerRefresh(++commit);
    this.ready = true;
    this.error = null;
    for (const listener of this.listeners) listener();
    return { store, switched: current !== undefined };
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
    const store = this.store;
    if (!store) return;
    try {
      const [logs, logStats, pendingImageCleanup] = await Promise.all([
        store.listLogs(),
        store.logStats(),
        store.pendingAttachmentDeletions(),
      ]);
      if (this.store !== store) return;
      this.error = null;
      this.logs = logs;
      this.logStats = logStats;
      this.pendingImageCleanup = pendingImageCleanup;
      for (const listener of this.listeners) listener();
    } catch (cause) {
      if (this.store === store) throw cause;
    }
  }

  /**
   * Resume the image half of removals. Called after a sync exchange, because a
   * removal committed on another device arrives with its intent.
   */
  async retryImageCleanup(): Promise<void> {
    const store = this.store;
    if (!store) return;
    try {
      await store.retryAttachmentDeletions();
      if (this.store === store) this.imageCleanupError = null;
    } catch (cause) {
      if (this.store === store) {
        this.imageCleanupError = message(cause, "Image cleanup is incomplete.");
      }
    } finally {
      if (this.store === store) await this.refresh();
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
  private stopped = $state(false);
  private loadSeq = 0;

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
    if (this.stopped) return;
    await this.load();
    if (this.stopped) return;
    this.unsubscribe = loggerState.onChange(() => void this.load());
  }

  stop(): void {
    this.stopped = true;
    this.loadSeq += 1;
    this.unsubscribe?.();
    this.unsubscribe = undefined;
  }

  async load(): Promise<void> {
    const seq = ++this.loadSeq;
    const store = loggerState.store;
    if (!store || !loggerState.ready) {
      this.history = undefined;
      this.error = loggerState.error;
      return;
    }
    try {
      const history = await store.readHistory(this.logId);
      if (this.stopped || seq !== this.loadSeq || loggerState.store !== store) return;
      this.history = history;
      this.error = null;
    } catch (cause) {
      if (this.stopped || seq !== this.loadSeq || loggerState.store !== store) return;
      this.history = undefined;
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
    const store = this.store;
    const entry = await store.createEntry(this.logId, draft);
    if (this.stopped || loggerState.store !== store)
      throw new Error("The Logger workspace changed.");
    await this.load();
    if (this.stopped || loggerState.store !== store)
      throw new Error("The Logger workspace changed.");
    return entry;
  }

  async updateEntry(entryId: string, draft: EntryDraft): Promise<Entry> {
    const store = this.store;
    const entry = await store.updateEntry(entryId, draft);
    if (this.stopped || loggerState.store !== store)
      throw new Error("The Logger workspace changed.");
    await this.load();
    if (this.stopped || loggerState.store !== store)
      throw new Error("The Logger workspace changed.");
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
