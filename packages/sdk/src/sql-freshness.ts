import { DatabaseOperationError, type StorageClient } from "@ofsdk/storage-client";

type Watch = {
  storage: Pick<StorageClient, "checkSqlChanges">;
  id(): string | undefined;
  changed(revision: string): void;
  denied(error: Error): void;
};

export class SqlFreshness {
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
    void this.#check(watches, request);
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
        const watermarks = await first.watch.storage.checkSqlChanges(
          batch,
          AbortSignal.any([request.signal, AbortSignal.timeout(15_000)])
        );
        for (const { watch, id } of selected) {
          if (!current(watch, id)) continue;
          const revision = watermarks[id];
          if (revision === undefined) watch.denied(new DatabaseOperationError(404));
          else watch.changed(revision);
        }
      }
    } catch (error) {
      if (error instanceof DatabaseOperationError && [401, 403].includes(error.status)) {
        for (const { watch, id } of watches) {
          if (current(watch, id)) watch.denied(error);
        }
      }
    } finally {
      if (this.#request === request) this.#request = undefined;
    }
  }
}
