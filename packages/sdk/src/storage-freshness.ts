import { DatabaseOperationError, type StorageClient } from "@ofsdk/storage-client";

type Watch = (
  | { kind: "sql"; storage: Pick<StorageClient, "checkSqlChanges"> }
  | { kind: "filesystem"; storage: Pick<StorageClient, "getFileSystemWatermark"> }
) & {
  id(): string | undefined;
  changed(revision: string): void;
  denied(error: Error): void;
};

const checkFileSystemChanges = async (
  storage: Pick<StorageClient, "getFileSystemWatermark">,
  ids: string[],
  signal: AbortSignal
): Promise<Record<string, string | Error>> => {
  const results: [string, string | Error][] = [];
  for (const id of ids) {
    signal.throwIfAborted();
    try {
      results.push([id, await storage.getFileSystemWatermark(id, signal)]);
    } catch (error) {
      if (error instanceof Error) results.push([id, error]);
    }
  }
  return Object.fromEntries(results);
};

export class StorageFreshness {
  readonly #watches = new Set<Watch>();
  #timer: ReturnType<typeof setInterval> | undefined;
  #request: AbortController | undefined;

  watch(watch: Watch): () => void {
    this.#watches.add(watch);
    if (globalThis.document) this.#timer ??= setInterval(() => this.check(), 60_000);
    return () => {
      this.#watches.delete(watch);
      if (this.#watches.size) return;
      clearInterval(this.#timer);
      this.#timer = undefined;
      this.#request?.abort();
      this.#request = undefined;
    };
  }

  check(): void {
    if (this.#request || globalThis.document?.visibilityState === "hidden") return;
    const watches = [...this.#watches].flatMap((watch) => {
      const id = watch.id();
      return id ? [{ watch, id }] : [];
    });
    if (!watches.length) return;
    const request = new AbortController();
    this.#request = request;
    void Promise.all([
      this.#check(
        watches.filter(({ watch }) => watch.kind === "sql"),
        request
      ),
      this.#check(
        watches.filter(({ watch }) => watch.kind === "filesystem"),
        request
      ),
    ]).finally(() => {
      if (this.#request === request) this.#request = undefined;
    });
  }

  async #check(watches: { watch: Watch; id: string }[], request: AbortController) {
    const current = (watch: Watch, id: string) =>
      !request.signal.aborted && this.#watches.has(watch) && watch.id() === id;
    try {
      const ids = [...new Set(watches.map(({ id }) => id))];
      for (let offset = 0; offset < ids.length; offset += 128) {
        const batch = ids.slice(offset, offset + 128);
        const selected = watches.filter(({ id }) => batch.includes(id));
        const first = selected.find(({ watch, id }) => current(watch, id));
        if (!first) continue;
        const signal = AbortSignal.any([request.signal, AbortSignal.timeout(15_000)]);
        const { watch } = first;
        const watermarks =
          watch.kind === "sql"
            ? await watch.storage.checkSqlChanges(batch, signal)
            : await checkFileSystemChanges(watch.storage, batch, signal);
        for (const { watch, id } of selected) {
          if (!current(watch, id)) continue;
          const revision = watermarks[id];
          if (revision instanceof Error) {
            if (syncFailure(revision) === "access") watch.denied(revision);
          } else if (typeof revision === "string") watch.changed(revision);
          else if (watch.kind === "sql") watch.denied(new DatabaseOperationError(404));
        }
      }
    } catch (error) {
      if (error instanceof DatabaseOperationError && [401, 403].includes(error.status)) {
        for (const { watch, id } of watches) {
          if (current(watch, id)) watch.denied(error);
        }
      }
    }
  }
}
