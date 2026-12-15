# 01: Storage catalog gains the grant store and the Resource identity index

Status: ready-for-agent
Work status: resolved

**What to build:** the Storage catalog can persist Resource Member grants and resolve the owner scope of a Resource from its `(kind, Resource ID)` pair. A grant row carries the Application, the Resource kind and ID, the member subject, the role (read-only or read-write), the opaque wrapped-key blob, and its creation state. One grant row exists per member per Resource; revoking a grant deletes the row. The identity index maps each `(kind, Resource ID)` to exactly one `(owner subject, Application)` scope. Nothing user-visible changes yet: this ticket only makes the data layer ready. Owner-scope isolation, tombstone absorption, and the current catalog behavior stay exactly as they are.

**Blocked by:** None (can start immediately)

- [x] Grants persist, load, and delete in the Storage catalog beside the SQL and KV catalogs, with one row per member per Resource.
- [x] The catalog resolves `(kind, Resource ID)` to the owner scope through a new identity index, and denies when the pair is unknown.
- [x] Existing namespace isolation and tombstone tests still pass unchanged, proving the owner path is untouched.
- [x] The wrapped-key blob is stored and returned as opaque bytes; the catalog validates length and encoding only, never content.
- [x] Catalog test modules assert grant persistence, grant deletion, index resolution, and that two independent registrations of the same Resource still resolve one owner scope.
- [x] No migration, no version field, and no legacy alias is added; the new table starts empty.

## Closeout

Catalog run: 45 passed. Covers grant persistence and removal, opaque bytes, owner-index resolution after independent registrations, and namespace and tombstone behavior. No migration or fallback.
