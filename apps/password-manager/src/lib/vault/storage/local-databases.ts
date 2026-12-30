import { isVaultDatabaseName } from "./vault-format";

const SQL_PREFIX = "ofdb:sql:";
const JOURNAL_PREFIX = "of:sql:sync:";
const CANDIDATE_PREFIX = `${SQL_PREFIX}of:sql:publication:`;

function indexedDatabaseNames(): Promise<string[]> {
  return indexedDB
    .databases()
    .then((databases) =>
      databases.map(({ name }) => name).filter((name): name is string => typeof name === "string")
    );
}

const IDENTITY_PREFIX = "password-manager-user-identity-";

export function isIdentityDatabaseName(name: string): boolean {
  return name.startsWith(IDENTITY_PREFIX);
}

/** Every local User identity database, without opening it. */
export function localIdentityDatabaseNames(): Promise<string[]> {
  return indexedDatabaseNames().then((names) =>
    names
      .filter((name) => name.startsWith(SQL_PREFIX))
      .map((name) => name.slice(SQL_PREFIX.length))
      .filter(isIdentityDatabaseName)
  );
}

/** Every local vault database, including the primary one. Local names are a local choice. */
export function localVaultDatabaseNames(): Promise<string[]> {
  return indexedDatabaseNames().then((names) =>
    names
      .filter((name) => name.startsWith(SQL_PREFIX))
      .map((name) => name.slice(SQL_PREFIX.length))
      .filter(isVaultDatabaseName)
  );
}

/** Delete a database only when no live client keeps it open in this tab. */
function deleteIndexedDatabase(name: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.deleteDatabase(name);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(request.error);
    request.onblocked = () =>
      reject(new Error(`${name} is still open. Close every Password Manager tab for this origin.`));
  });
}

async function journalPublicationCount(journalName: string): Promise<number> {
  const journal = await new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open(journalName);
    // A journal that does not exist must not be created by this read.
    request.onupgradeneeded = () => request.transaction?.abort();
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  try {
    if (!journal.objectStoreNames.contains("publication")) {
      throw new Error(`${journalName} is not a recognized sync journal.`);
    }
    return await new Promise<number>((resolve, reject) => {
      const count = journal
        .transaction("publication", "readonly")
        .objectStore("publication")
        .count();
      count.onsuccess = () => resolve(count.result);
      count.onerror = () => reject(count.error);
    });
  } finally {
    journal.close();
  }
}

async function pendingSyncRecovery(databaseName: string): Promise<string | undefined> {
  const names = await indexedDatabaseNames();
  const journalName = `${JOURNAL_PREFIX}${databaseName}`;
  if (!names.includes(journalName)) return;
  if ((await journalPublicationCount(journalName)) !== 0) return journalName;
  return;
}

async function mergeCandidateNames(names: string[], databaseName: string): Promise<string[]> {
  const candidates = names.filter((name) => {
    if (!name.startsWith(CANDIDATE_PREFIX)) return false;
    const suffix = name.slice(CANDIDATE_PREFIX.length);
    const separator = suffix.lastIndexOf(":");
    if (separator < 0) return false;
    try {
      const key = JSON.parse(suffix.slice(0, separator));
      return Array.isArray(key) && key.length === 3 && key[0] === databaseName;
    } catch {
      return false;
    }
  });
  return candidates;
}

/**
 * Remove one local vault database with its sync journal and merge candidates.
 * Pending publication recovery blocks the removal, because losing it loses uncertain writes.
 */
export async function deleteLocalVaultDatabase(databaseName: string): Promise<void> {
  const journal = await pendingSyncRecovery(databaseName);
  if (journal) {
    throw new Error(`${journal} has pending sync recovery. Resolve it before deleting the vault.`);
  }
  const names = await indexedDatabaseNames();
  const journalName = `${JOURNAL_PREFIX}${databaseName}`;
  const removals = [
    ...(names.includes(journalName) ? [journalName] : []),
    ...(await mergeCandidateNames(names, databaseName)),
    `${SQL_PREFIX}${databaseName}`,
  ];
  for (const name of new Set(removals)) await deleteIndexedDatabase(name);
}
