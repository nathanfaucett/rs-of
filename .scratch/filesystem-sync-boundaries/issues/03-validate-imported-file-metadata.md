# 03: Validate imported File Entry metadata and peer identity

**What to build:** Enforce filesystem metadata invariants at the sync boundary and isolate persisted decode failures to the affected path. Reject malformed incoming metadata before it becomes visible, preserve atomic import behavior, and keep unrelated paths usable if a malformed value already exists. Require sync-capable browser handles to use a real Ed25519 peer identity instead of a placeholder default, and prove browser-authored metadata works on native Replicas.

**Blocked by:** 02 — Replace metadata gossip with checked incremental sync.

**Status:** ready-for-agent

- [ ] Incoming File Entry values are validated for the filesystem schema and invariants, including File Entry identity, Content Revision, kind, mode, and provider identities, before import commits.
- [ ] A malformed incoming snapshot set is rejected atomically with an error identifying the failing path; no part of that invalid set becomes visible.
- [ ] A malformed value already present in a Replica does not make unrelated directory listing, rename, Residency verification, or revision lookup fail; errors identify only the affected path.
- [ ] Sync-capable browser handles require a valid Ed25519 public-key peer id in the accepted encoding; the placeholder local default cannot be used to construct a synchronizing handle. An explicit local-only construction remains available.
- [ ] Tests author metadata with the browser's hex Ed25519 peer identity, import it through Storage, and prove native Replicas can decode, list, read metadata, and fetch the associated content.
- [ ] Non-key or wrong-encoding provider identities are rejected at the owning boundary rather than failing later during unrelated whole-replica operations.
- [ ] Generic KV import and rollback semantics are not changed to implement filesystem-specific validation.
- [ ] Focused filesystem and storage-server integration tests plus affected browser tests are run, with qualification limits recorded.

**Current evidence:** The review found raw KV documents imported without filesystem schema validation and whole-metadata scans failing on the first undecodable value. Existing Rust fixtures use valid Endpoint strings and Logger uses hex Ed25519 keys, which current iroh parsing accepts, so same-type tests do not cover placeholder or malformed identities. No application other than Logger was traced for this path.
