// Browser storage shims: OPFS access and exclusive ownership locks, written against the
// raw navigator APIs so they behave identically in Window and Dedicated Worker contexts.
export function storageRoot() {
  return navigator.storage.getDirectory();
}

export async function removeTree(dir, name) {
  await dir.removeEntry(name, { recursive: true });
}

export async function moveRevision(file, revision) {
  await file.move(revision);
}

export async function reapContent(root, retained) {
  const live = new Set(retained);
  const uuid = /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/;
  for await (const [id, directory] of root.entries()) {
    if (directory.kind !== "directory" || !uuid.test(id)) continue;
    let empty = true;
    for await (const [name, entry] of directory.entries()) {
      if (
        entry.kind === "file" &&
        (name.endsWith(".tmp") || (uuid.test(name) && !live.has(`${id}/${name}`)))
      ) {
        try {
          await directory.removeEntry(name);
        } catch (error) {
          // A dropped stage can finish its own cleanup during reopen.
          if (error.name !== "NotFoundError") throw error;
        }
      } else {
        empty = false;
      }
    }
    if (empty) await root.removeEntry(id);
  }
}

export function deleteDatabase(name) {
  indexedDB.deleteDatabase(name);
}

export function acquireLock(name) {
  return new Promise((resolve, reject) => {
    navigator.locks
      .request(name, { mode: "exclusive", ifAvailable: true }, (lock) => {
        if (!lock) {
          reject(new Error("filesystem root is owned by another context"));
          return;
        }
        return new Promise((release) => {
          resolve(release);
        });
      })
      .catch(reject);
  });
}
