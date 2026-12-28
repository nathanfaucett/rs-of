/** Deliver a failed result for the next SQL write, with or without native commit. */
export function failNextSave({ database, commit }: { database: string; commit: boolean }) {
  const transaction = IDBDatabase.prototype.transaction;
  IDBDatabase.prototype.transaction = function (...args) {
    const tx = transaction.apply(this, args);
    if (tx.mode !== "readwrite" || this.name !== `ofdb:sql:${database}`) return tx;
    IDBDatabase.prototype.transaction = transaction;
    if (!commit) {
      queueMicrotask(() => tx.abort());
    } else {
      Object.defineProperty(tx, "oncomplete", {
        set() {
          tx.addEventListener("complete", () =>
            tx.onabort?.call(tx, new Event("abort"))
          );
        },
      });
    }
    return tx;
  };
}
