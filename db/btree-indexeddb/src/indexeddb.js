/**
 * Browser IndexedDB boundary imported by Rust through `platform.rs`/wasm-bindgen.
 * Rust owns staged writes; native transactions exist only for individual reads
 * and commits. Physical version 1 uses out-of-line keys and no indexes: `meta`
 * holds format/kind/revision strings, `tables` maps names to true, and `records`
 * maps [table name, binary key] pairs to bytes. Revisions cross the boundary as
 * canonical decimal u64 strings to avoid JavaScript number precision loss.
 *
 * Promises settle on transaction completion/abort, not individual write success.
 * Dropping a Rust future or ignoring a Promise does not cancel issued work; this
 * module exposes no cancellation API. Storage failures become OfdbStorageError
 * errors, except the literal 'ofdb-revision-conflict' consumed by Rust as Conflict.
 * @module
 */

/**
 * @typedef {Object} ConnectionState
 * @property {string} kind Expected logical store kind, supplied by Rust.
 * @property {boolean} closed Whether this handle has been marked unavailable.
 * @property {string} [reason] Diagnostic for version changes or unexpected closure.
 */

/** @typedef {[name: string, present: boolean]} TableChange */
/** @typedef {[table: string, key: Uint8Array, value: Uint8Array|null]} RecordChange */
const stores = ["meta", "tables", "records"];
const format = "ofdb-byte-storage-1";
/** @type {WeakMap<IDBDatabase, ConnectionState>} */
const connections = new WeakMap();

/**
 * Creates an error that storageError preserves without wrapping again.
 * @param {string} message Actionable storage diagnostic.
 * @returns {Error} Error named OfdbStorageError.
 */
function failure(message) {
  const error = new Error(message);
  error.name = "OfdbStorageError";
  return error;
}

/**
 * Normalizes browser failures while preserving our errors and conflict sentinel.
 * @param {*} error Thrown value or native request/transaction error.
 * @param {string} operation Operation name included in the diagnostic.
 * @returns {Error|'ofdb-revision-conflict'} Failure passed to the Rust boundary.
 */
function storageError(error, operation) {
  if (error === "ofdb-revision-conflict" || error?.name === "OfdbStorageError") return error;
  const hints = {
    SecurityError: "allow storage access for this origin",
    NotAllowedError: "allow storage access for this origin",
    QuotaExceededError: "free origin storage or request persistent storage",
    AbortError: "transaction aborted; no changes were committed",
    VersionError: "unsupported physical version; use a compatible database",
    InvalidStateError: "connection unavailable; explicitly open a new handle",
    UnknownError: "browser storage unavailable; check browser storage settings",
  };
  const name = Object.hasOwn(hints, error?.name) ? error.name : "StorageError";
  return failure(
    `IndexedDB ${operation}: ${name}; ${hints[name] || "check browser storage availability"}`
  );
}

/**
 * Opens or creates a physical version-1 database and validates its schema/metadata.
 * Blocked opens fail immediately; a five-second deadline also bounds queued opens
 * and validation. A late connection after failure is closed, never returned.
 * Version changes close the handle; unexpected closure marks it unavailable.
 * Neither event triggers implicit reopening or migration.
 * @param {string} name Physical database name, already namespaced by Rust.
 * @param {string} kind Logical store kind to initialize or match exactly.
 * @returns {Promise<IDBDatabase>} Registered handle after read transaction completion;
 * rejects with a normalized storage error on opening or validation failure.
 */
export function open(name, kind) {
  return new Promise((resolve, reject) => {
    let request;
    let db;
    let refused = false;
    /**
     * Rejects opening, clears its deadline, and closes any acquired connection.
     * @param {*} error Opening or validation failure.
     * @returns {void}
     */
    const fail = (error) => {
      refused = true;
      clearTimeout(timer);
      if (db) close(db);
      reject(error);
    };
    // Also bounds requests queued behind another context's blocked deletion,
    // where this open request never receives its own blocked event.
    const timer = setTimeout(
      () =>
        fail(
          failure(
            "IndexedDB open timed out after 5000 ms; close other tabs/workers and retry explicitly"
          )
        ),
      5000
    );
    try {
      request = indexedDB.open(name, 1);
    } catch (error) {
      fail(error);
      return;
    }
    request.onblocked = () =>
      fail(failure("IndexedDB upgrade blocked; close other tabs/workers and retry explicitly"));
    request.onerror = () => fail(request.error);
    request.onupgradeneeded = (event) => {
      if (refused || event.oldVersion !== 0) {
        request.transaction.abort();
        return;
      }
      for (const store of stores) request.result.createObjectStore(store);
      const meta = request.transaction.objectStore("meta");
      meta.put(format, "format");
      meta.put(kind, "kind");
      meta.put("0", "revision");
      meta.put("0", "logical_revision");
      meta.put("0", "local_revision");
    };
    request.onsuccess = () => {
      db = request.result;
      if (refused) {
        db.close();
        return;
      }
      const state = { kind, closed: false };
      connections.set(db, state);
      db.onversionchange = () => {
        state.reason =
          "IndexedDB connection closed by version change; discard staged work and explicitly open a compatible database";
        close(db);
      };
      db.onclose = () => {
        state.reason =
          "IndexedDB connection unexpectedly closed; check storage availability and explicitly reopen";
        state.closed = true;
      };
      try {
        if (
          db.version !== 1 ||
          db.objectStoreNames.length !== stores.length ||
          stores.some((name) => !db.objectStoreNames.contains(name))
        )
          throw failure("Unsupported IndexedDB physical schema; use a compatible database");
        const tx = db.transaction(stores);
        for (const name of stores) {
          const store = tx.objectStore(name);
          if (store.keyPath !== null || store.autoIncrement || store.indexNames.length)
            throw failure("Unsupported IndexedDB object-store schema; use a compatible database");
        }
        const [marker, revision, storedKind] = metadata(tx.objectStore("meta"));
        tx.onabort = () => fail(tx.error);
        tx.oncomplete = () => {
          if (refused) return;
          try {
            ensureOpen(db);
            valid(marker.result, revision.result, storedKind.result, kind);
            clearTimeout(timer);
            resolve(db);
          } catch (error) {
            fail(error);
          }
        };
      } catch (error) {
        fail(error);
      }
    };
  }).catch((error) => {
    throw storageError(error, "open");
  });
}

/**
 * Marks a handle unavailable and requests native closure. Already-issued
 * transactions may still complete; closing does not abort or cancel them.
 * @param {IDBDatabase} db Connection, normally obtained from open.
 * @returns {void}
 */
export function close(db) {
  const state = connections.get(db);
  if (state) state.closed = true;
  db.close();
}

/**
 * Checks tracked lifecycle state without probing browser storage availability.
 * @param {IDBDatabase} db Connection obtained from open.
 * @returns {void}
 * @throws {Error} OfdbStorageError if unregistered or marked closed.
 */
export function ensureOpen(db) {
  const state = connections.get(db);
  if (!state || state.closed)
    throw failure(state?.reason || "IndexedDB connection closed; explicitly reopen");
}

/**
 * Settles an operation only on a terminal native transaction event. The result
 * callback runs after completion, when request results are available but no new
 * requests can be queued. A result callback must handle its own exceptions.
 * @template T
 * @param {IDBTransaction} tx Transaction whose terminal handlers are installed.
 * @param {function(T): void} resolve Promise resolver.
 * @param {function(*): void} reject Promise rejecter, optionally mapping errors.
 * @param {function(): T} result Computes the successful boundary value.
 * @returns {void}
 */
function observe(tx, resolve, reject, result) {
  tx.oncomplete = () => resolve(result());
  tx.onabort = () => reject(tx.error || failure("IndexedDB transaction aborted"));
  // Errors bubble to the transaction and abort by default. Only abort/complete
  // is terminal: request success is never treated as persistence completion.
}

/**
 * Queues metadata reads in format/kind/revision order while the transaction is
 * active. Returns format/revision/kind order, making revision the final request
 * whose success handler can safely read all three results and queue writes.
 * @param {IDBObjectStore} meta Metadata store in an active transaction.
 * @returns {[IDBRequest<*>, IDBRequest<*>, IDBRequest<*>]} Format, revision, kind requests.
 */
function metadata(meta) {
  const marker = meta.get("format");
  const kind = meta.get("kind");
  return [marker, meta.get("revision"), kind];
}

/**
 * Validates the format marker, exact store kind, and canonical decimal u64 revision.
 * @param {*} marker Stored format marker.
 * @param {*} revision Stored revision; must be a decimal string without leading zeros.
 * @param {*} kind Stored logical store kind.
 * @param {string} expectedKind Kind registered for this connection.
 * @returns {void}
 * @throws {Error} OfdbStorageError for incompatible or out-of-range metadata.
 */
function valid(marker, revision, kind, expectedKind) {
  if (kind !== expectedKind)
    throw failure("Unsupported IndexedDB store kind; use a compatible database");
  if (marker !== format || typeof revision !== "string" || !/^(0|[1-9][0-9]*)$/.test(revision))
    throw failure("Unsupported IndexedDB metadata format");
  if (BigInt(revision) > 18446744073709551615n) throw failure("IndexedDB revision out of range");
}

/** Inspect the commit revision while the readonly transaction excludes writers. */
export function inspectRevision(db, inspect) {
  return new Promise((resolve, reject) => {
    ensureOpen(db);
    const tx = db.transaction("meta", "readonly");
    const [marker, revision, kind] = metadata(tx.objectStore("meta"));
    observe(tx, resolve, reject, () => undefined);
    revision.onsuccess = () => {
      try {
        valid(marker.result, revision.result, kind.result, connections.get(db).kind);
        inspect(revision.result);
      } catch (error) {
        reject(error);
      }
    };
  }).catch((error) => {
    throw storageError(error, "inspect revision");
  });
}

/**
 * Inspect a logical commit revision while the readonly transaction excludes writers.
 * With localOnly, commits that applied another replica's changes are not counted.
 */
export function inspectLogicalRevision(db, inspect, localOnly) {
  return new Promise((resolve, reject) => {
    ensureOpen(db);
    const tx = db.transaction("meta", "readonly");
    const meta = tx.objectStore("meta");
    const [marker, revision, kind] = metadata(meta);
    const logical = meta.get(localOnly ? "local_revision" : "logical_revision");
    observe(tx, resolve, reject, () => undefined);
    logical.onsuccess = () => {
      try {
        valid(marker.result, revision.result, kind.result, connections.get(db).kind);
        const value = logical.result === undefined ? "0" : logical.result;
        if (typeof value !== "string" || !/^(0|[1-9][0-9]*)$/.test(value))
          throw failure("Unsupported IndexedDB metadata format");
        if (BigInt(value) > 18446744073709551615n) throw failure("IndexedDB revision out of range");
        inspect(value);
      } catch (error) {
        reject(error);
      }
    };
  }).catch((error) => {
    throw storageError(error, "inspect logical revision");
  });
}

export function watchCommitHints(name, listener) {
  try {
    const channel = new BroadcastChannel(name);
    channel.onmessage = listener;
    return channel;
  } catch {
    // A fresh revision read remains available if delivery is unavailable.
    return null;
  }
}

export function postCommitHint(channel) {
  try {
    channel?.postMessage(null);
  } catch {
    // Delivery is advisory. It cannot change a durable commit outcome.
  }
}

export function closeCommitHints(channel) {
  channel?.close();
}

function wakeSqlReaders(db) {
  if (connections.get(db).kind !== "sql") return;
  // Delivery is advisory. A channel failure must not change the commit outcome.
  try {
    const channel = new BroadcastChannel(db.name);
    try {
      channel.postMessage(null);
    } finally {
      channel.close();
    }
  } catch {
    // Readers can still check the revision when they resume.
  }
}

function asBytes(value) {
  if (value instanceof Uint8Array) return value;
  if (ArrayBuffer.isView(value)) {
    return new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
  }
  if (value instanceof ArrayBuffer) return new Uint8Array(value);
  return null;
}

function sameRecordValue(existing, desired) {
  if (desired === null) return existing === undefined;
  const current = asBytes(existing);
  const next = asBytes(desired);
  if (current === null || next === null || current.byteLength !== next.byteLength) {
    return false;
  }
  for (let i = 0; i < current.byteLength; i++) {
    if (current[i] !== next[i]) return false;
  }
  return true;
}

/**
 * Atomically checks net changes and applies Rust's staged delta if the stored revision
 * matches expected, incrementing the revision only when a table or record actually changes.
 * Reads are queued together in the single readwrite transaction; dependent writes are
 * queued synchronously in the final read's success event, never after an await.
 * Table removal only deletes the name: Rust must supply deletions for its records.
 * Once invoked, ignoring the Promise does not cancel the transaction.
 * @param {IDBDatabase} db Open, registered connection.
 * @param {string} expected Base revision as a canonical decimal u64 string.
 * @param {TableChange[]} tables Table-name additions (true) and removals (false).
 * @param {RecordChange[]} records Byte upserts or deletions (null value).
 * @param {boolean} emitTableInvalidations Whether net table changes are returned.
 * @param {boolean} [emitLogical=true] Whether logical invalidations, logical_revision, and reader wakeups run.
 * @param {boolean} [local=true] Whether this commit is a local client write.
 * @returns {Promise<[string[], [string, Uint8Array][], boolean]>} Net changed table names, record
 * keys, and whether the revision advanced, after transaction completion. Rejects with 'ofdb-revision-conflict' on mismatch, or a
 * normalized storage error on failure; an aborted transaction commits none of its changes.
 */
export function commit(
  db,
  expected,
  tables,
  records,
  emitTableInvalidations,
  emitLogical = true,
  local = true
) {
  return new Promise((resolve, reject) => {
    ensureOpen(db);
    const tx = db.transaction(stores, "readwrite");
    let commitFailure;
    let logicalMutated = false;
    let mutated = false;
    const changedTables = [];
    const changedRecords = [];
    observe(
      tx,
      resolve,
      (error) => reject(commitFailure || error),
      () => {
        if (logicalMutated) wakeSqlReaders(db);
        return [changedTables, changedRecords, mutated];
      }
    );
    const meta = tx.objectStore("meta");
    const names = tx.objectStore("tables");
    const bytes = tx.objectStore("records");
    const [marker, revision, kind] = metadata(meta);
    const logical = meta.get("logical_revision");
    const localRevision = meta.get("local_revision");
    const tableReads = tables.map(([name]) => names.get(name));
    const recordReads = records.map(([table, key]) => bytes.get([table, key]));
    const reads = [marker, kind, revision, logical, localRevision, ...tableReads, ...recordReads];
    let pending = reads.length;
    const onRead = () => {
      if (--pending !== 0) return;
      try {
        valid(marker.result, revision.result, kind.result, connections.get(db).kind);
        if (revision.result !== expected) {
          commitFailure = "ofdb-revision-conflict";
          tx.abort();
          return;
        }
        const recordWrites = [];
        for (let i = 0; i < records.length; i++) {
          const [table, key, value, isLogical = true] = records[i];
          if (!sameRecordValue(recordReads[i].result, value)) {
            recordWrites.push([table, key, value]);
            if (emitLogical && isLogical) changedRecords.push([table, key]);
          }
        }
        const tableWrites = [];
        if (emitTableInvalidations || recordWrites.length > 0) {
          for (let i = 0; i < tables.length; i++) {
            const [name, present, isLogical = true] = tables[i];
            if ((tableReads[i].result === true) !== present) {
              tableWrites.push([name, present]);
              if (emitLogical && emitTableInvalidations && isLogical && !present)
                changedTables.push(name);
            }
          }
        }
        if (tableWrites.length === 0 && recordWrites.length === 0) return;
        if (BigInt(expected) === 18446744073709551615n)
          throw failure("IndexedDB revision exhausted");
        for (const [name, present] of tableWrites) {
          if (present) names.put(true, name);
          else names.delete(name);
        }
        for (const [table, key, value] of recordWrites) {
          const id = [table, key];
          if (value === null) bytes.delete(id);
          else bytes.put(value, id);
        }
        meta.put((BigInt(expected) + 1n).toString(), "revision");
        mutated = true;
        if (emitLogical && (changedTables.length > 0 || changedRecords.length > 0)) {
          const next = (stored) => {
            const current = stored === undefined ? "0" : stored;
            if (
              typeof current !== "string" ||
              !/^(0|[1-9][0-9]*)$/.test(current) ||
              BigInt(current) >= 18446744073709551615n
            )
              throw failure("IndexedDB revision out of range");
            return (BigInt(current) + 1n).toString();
          };
          meta.put(next(logical.result), "logical_revision");
          if (local) meta.put(next(localRevision.result), "local_revision");
          logicalMutated = true;
        }
      } catch (error) {
        commitFailure = error;
        tx.abort();
      }
    };
    for (const request of reads) request.onsuccess = onRead;
  }).catch((error) => {
    throw storageError(error, "commit");
  });
}

/** Read a bounded page from one logical table at a fixed commit revision. */
export function rangePage(db, table, lower, upper, lowerOpen, upperOpen, expected) {
  const maxRecords = 128;
  return new Promise((resolve, reject) => {
    ensureOpen(db);
    // Only KV enforces a written-record size contract at this storage boundary.
    const maxBytes = connections.get(db).kind === "kv" ? 16 * 1024 * 1024 : Infinity;
    const tx = db.transaction(["meta", "records"], "readonly");
    const [marker, revision, kind] = metadata(tx.objectStore("meta"));
    const start = lower === undefined ? [table] : [table, lower];
    // Binary keys sort before arrays in IndexedDB.
    const end = upper === undefined ? [table, []] : [table, upper];
    const bounds = IDBKeyRange.bound(start, end, lowerOpen, upperOpen);
    let keys = [];
    let values = [];
    let pageBytes = 0;
    let more = false;
    let readFailure;
    revision.onsuccess = () => {
      try {
        valid(marker.result, revision.result, kind.result, connections.get(db).kind);
        if (expected !== undefined && revision.result !== expected) {
          throw "ofdb-revision-conflict";
        }
        const records = tx.objectStore("records");
        // Without a byte limit, read the page in two requests instead of one per record.
        if (maxBytes === Infinity) {
          const keyRequest = records.getAllKeys(bounds, maxRecords);
          const valueRequest = records.getAll(bounds, maxRecords);
          valueRequest.onsuccess = () => {
            keys = keyRequest.result;
            values = valueRequest.result;
            more = keys.length === maxRecords;
          };
          return;
        }
        const request = records.openCursor(bounds);
        request.onsuccess = () => {
          const cursor = request.result;
          if (!cursor) return;
          // Check the count before materializing the next value.
          if (keys.length === maxRecords) {
            more = true;
            return;
          }
          const key = cursor.key;
          const value = cursor.value;
          const bytes = key[1].byteLength + value.byteLength;
          if (pageBytes + bytes > maxBytes) {
            if (!keys.length) {
              readFailure = failure("IndexedDB range record exceeds the page byte limit");
            }
            more = true;
            return;
          }
          pageBytes += bytes;
          keys.push(key);
          values.push(value);
          cursor.continue();
        };
      } catch (error) {
        readFailure = error;
      }
    };
    observe(tx, resolve, reject, () => {
      if (readFailure) {
        reject(readFailure);
      }
      return [revision.result, keys, values, more];
    });
  }).catch((error) => {
    throw storageError(error, "range");
  });
}
