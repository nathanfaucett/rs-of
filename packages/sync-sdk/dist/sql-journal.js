const journal = "publication";
function open(name) {
    return new Promise((resolve, reject) => {
        const request = indexedDB.open(`of:sql:sync:${name}`, 1);
        request.onupgradeneeded = () => {
            if (!request.result.objectStoreNames.contains(journal))
                request.result.createObjectStore(journal);
        };
        request.onerror = () => reject(request.error);
        request.onsuccess = () => resolve(request.result);
    });
}
export async function publicationJournal(name, mode, request) {
    const db = await open(name);
    try {
        return await new Promise((resolve, reject) => {
            const tx = db.transaction(journal, mode, { durability: "strict" });
            const result = request(tx.objectStore(journal));
            tx.oncomplete = () => resolve(result.result);
            tx.onabort = () => reject(tx.error);
        });
    }
    finally {
        db.close();
    }
}
//# sourceMappingURL=sql-journal.js.map