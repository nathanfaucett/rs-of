const database = 'of-chain-trust';
const store = 'local-trust';

function openDatabase() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(database, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(store);
    request.onerror = () => reject(request.error);
    request.onsuccess = () => resolve(request.result);
  });
}

function transaction(db, mode, operation) {
  return new Promise((resolve, reject) => {
    const tx = db.transaction(store, mode);
    const request = operation(tx.objectStore(store));
    tx.oncomplete = () => resolve(request.result);
    tx.onabort = () => reject(tx.error);
  });
}

function parameters(scope, field, iv) {
  return { name: 'AES-GCM', iv, additionalData: new TextEncoder().encode(JSON.stringify([scope, field])) };
}

async function seal(key, scope, field, bytes) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  return { iv, ciphertext: await crypto.subtle.encrypt(parameters(scope, field, iv), key, bytes) };
}

async function unseal(key, scope, field, sealed, limit) {
  if (!(sealed?.iv instanceof Uint8Array) || sealed.iv.length !== 12
    || !(sealed.ciphertext instanceof ArrayBuffer) || sealed.ciphertext.byteLength > limit + 16) {
    throw new Error('invalid Chain trust record');
  }
  return new Uint8Array(await crypto.subtle.decrypt(parameters(scope, field, sealed.iv), key, sealed.ciphertext));
}

class LocalTrust {
  #db;
  #name;
  #scope;
  #record;
  #release;

  constructor(db, name, scope, record, release) {
    this.#db = db;
    this.#name = name;
    this.#scope = scope;
    this.#record = record;
    this.#release = release;
  }

  async seed() { return unseal(this.#record.key, this.#scope, 'seed', this.#record.seed, 32); }
  async acl() { return unseal(this.#record.key, this.#scope, 'acl', this.#record.acl, 256 * 32); }

  async saveAcl(bytes) {
    if (bytes.length > 256 * 32) throw new Error('Chain trust ACL limit exceeded');
    const acl = await seal(this.#record.key, this.#scope, 'acl', bytes);
    const record = { ...this.#record, acl };
    await transaction(this.#db, 'readwrite', records => records.put(record, this.#name));
    this.#record = record;
  }

  close() {
    this.#db.close();
    this.#release();
  }
}

export function connectTrust(name, chain, protocol, mode, approvals, signal) {
  return new Promise((resolve, reject) => {
    // A second live handle would retain stale approvals after a revoke.
    navigator.locks.request(`${database}:${name}`, { ifAvailable: true }, async lock => {
      if (!lock) throw new Error('Chain trust is open in another handle');
      const db = await openDatabase();
      try {
        const scope = ['of-chain/browser-trust/1', name, chain, protocol];
        const existing = await transaction(db, 'readonly', records => records.getAll(name, 1));
        let [record] = existing;
        if (mode === 'create' || (mode === 'open-or-create' && existing.length === 0)) {
          if (existing.length !== 0) throw new Error('Chain trust already exists');
          const key = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
          const bytes = crypto.getRandomValues(new Uint8Array(32));
          try {
            const seed = await seal(key, scope, 'seed', bytes);
            const acl = await seal(key, scope, 'acl', approvals ?? new Uint8Array());
            signal?.throwIfAborted();
            record = { key, seed, acl };
            await transaction(db, 'readwrite', records => records.add(record, name));
          } finally { bytes.fill(0); }
        } else if (existing.length === 0) {
          throw new Error('Chain trust does not exist');
        }
        await new Promise(release => resolve(new LocalTrust(db, name, scope, record, release)));
      } finally { db.close(); }
    }).catch(reject);
  });
}
