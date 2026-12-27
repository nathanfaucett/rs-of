import { DatabaseOperationError, type StorageClient } from "@ofsdk/storage-client";
import { syncFailure } from "./sync-retry.js";

type Watch = (
  | { kind: "sql"; storage: Pick<StorageClient, "checkSqlChanges"> }
  | { kind: "filesystem"; storage: Pick<StorageClient, "getFileSystemWatermark"> }
) & {
  id(): string | undefined;
  changed(revision: string): void;
  denied(error: Error): void;
};

type WatchedResource = { watch: Watch; id: string };

function requestSignal(request: AbortController): AbortSignal {
  return AbortSignal.any([request.signal, AbortSignal.timeout(15_000)]);
}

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
    const current = ({ watch, id }: WatchedResource) =>
      !request.signal.aborted && this.#watches.has(watch) && watch.id() === id;
    void Promise.all([
      this.#checkSql(
        watches.filter(({ watch }) => watch.kind === "sql"),
        request,
        current
      ),
      this.#checkFileSystems(
        watches.filter(({ watch }) => watch.kind === "filesystem"),
        request,
        current
      ),
    ]).finally(() => {
      if (this.#request === request) this.#request = undefined;
    });
  }

  async #checkSql(
    watches: WatchedResource[],
    request: AbortController,
    current: (resource: WatchedResource) => boolean
  ) {
    try {
      const ids = [...new Set(watches.map(({ id }) => id))];
      for (let offset = 0; offset < ids.length; offset += 128) {
        const batch = ids.slice(offset, offset + 128);
        const selected = watches.filter(({ id }) => batch.includes(id));
        const first = selected.find(current);
        if (first?.watch.kind !== "sql") continue;
        const watermarks = await first.watch.storage.checkSqlChanges(batch, requestSignal(request));
        for (const resource of selected) {
          if (!current(resource)) continue;
          const { watch, id } = resource;
          const revision = watermarks[id];
          if (typeof revision === "string") watch.changed(revision);
          else watch.denied(new DatabaseOperationError(404));
        }
      }
    } catch (error) {
      if (error instanceof Error && syncFailure(error) === "access") {
        for (const resource of watches) {
          if (current(resource)) resource.watch.denied(error);
        }
      }
    }
  }

  async #checkFileSystems(
    watches: WatchedResource[],
    request: AbortController,
    current: (resource: WatchedResource) => boolean
  ) {
    const byId = new Map<string, WatchedResource[]>();
    for (const resource of watches) {
      const selected = byId.get(resource.id);
      if (selected) selected.push(resource);
      else byId.set(resource.id, [resource]);
    }
    for (const [id, selected] of byId) {
      if (request.signal.aborted) return;
      const first = selected.find(current);
      if (first?.watch.kind !== "filesystem") continue;
      let revision: string;
      try {
        revision = await first.watch.storage.getFileSystemWatermark(id, requestSignal(request));
      } catch (error) {
        if (error instanceof Error && syncFailure(error) === "access") {
          for (const resource of selected) {
            if (current(resource)) resource.watch.denied(error);
          }
        }
        continue;
      }
      for (const resource of selected) {
        if (current(resource)) resource.watch.changed(revision);
      }
    }
  }
}
