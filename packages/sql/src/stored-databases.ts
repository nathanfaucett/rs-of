import { SqlError } from "./error.js";

const DATABASE_PREFIX = "ofdb:sql:";
const PUBLICATION_PREFIX = "of:sql:publication:";
const JOURNAL_PREFIX = "of:sql:sync:";

async function indexedNames(): Promise<string[]> {
  const databases = await indexedDB.databases();
  return databases.flatMap(({ name }) => (typeof name === "string" ? [name] : []));
}

function settled<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function databaseNames(names: readonly string[]): string[] {
  return names.flatMap((name) =>
    name.startsWith(DATABASE_PREFIX) ? [name.slice(DATABASE_PREFIX.length)] : []
  );
}

/** Every stored database of this origin, without the temporary ones that synchronization makes. */
export async function listDatabases(): Promise<string[]> {
  return databaseNames(await indexedNames()).filter((name) => !name.startsWith(PUBLICATION_PREFIX));
}

async function hasPendingPublication(journalName: string): Promise<boolean> {
  const opening = indexedDB.open(journalName);
  // This read must not create a journal that another tab removed.
  opening.onupgradeneeded = () => opening.transaction?.abort();
  const journal = await settled(opening);
  try {
    if (!journal.objectStoreNames.contains("publication"))
      throw new SqlError("unsupported", "The synchronization journal is not recognized");
    const store = journal.transaction("publication").objectStore("publication");
    return (await settled(store.count())) > 0;
  } finally {
    journal.close();
  }
}

function belongsTo(candidate: string, name: string): boolean {
  if (!candidate.startsWith(PUBLICATION_PREFIX)) return false;
  const key = candidate.slice(PUBLICATION_PREFIX.length);
  try {
    const parts: unknown = JSON.parse(key.slice(0, key.lastIndexOf(":")));
    return Array.isArray(parts) && parts.length === 3 && parts[0] === name;
  } catch {
    return false;
  }
}

function deleteIndexed(name: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.deleteDatabase(name);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(request.error);
    request.onblocked = () =>
      reject(new SqlError("rejected", "The database is still open. Close it in every tab."));
  });
}

export async function deleteDatabase(name: string): Promise<void> {
  const names = await indexedNames();
  const journal = `${JOURNAL_PREFIX}${name}`;
  const synchronized = names.includes(journal);
  if (synchronized && (await hasPendingPublication(journal)))
    throw new SqlError("rejected", "The database has a pending synchronization publication");
  if (synchronized) await deleteIndexed(journal);
  for (const candidate of databaseNames(names))
    if (belongsTo(candidate, name)) await deleteIndexed(`${DATABASE_PREFIX}${candidate}`);
  await deleteIndexed(`${DATABASE_PREFIX}${name}`);
}
