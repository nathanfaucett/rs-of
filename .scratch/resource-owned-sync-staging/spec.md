# Resource-owned synchronization staging

Status: ready-for-agent

## Problem Statement

Storage constructs a shared `.data/sync-staging` directory and passes it into SQL synchronization. This separates transient synchronization work from the Device-configured Replica root, makes Storage choose an owner-internal persistence detail, and leaves an operator with another top-level data directory to understand. A generic untracked-file replication feature would not fix this boundary: copying live SQL or KV files cannot reconcile their histories and must not use timestamps or last-writer replacement.

## Solution

Make each persistence owner manage its own synchronization staging. SQL derives native staging from the opened Resource Replica and keeps it under the same Device-configured root. KV retains its owner-managed history exchange. Filesystems retain `offs`-managed Content Revision staging inside each filesystem Replica. Remove Storage's global staging directory and every caller-supplied Resource staging path. Do not add untracked-file synchronization for SQL, KV, or filesystem Resources.

## User Stories

1. As an operator, I want all SQL synchronization files to remain under the configured Replica root, so that one volume setting controls where Resource synchronization writes.
2. As an operator, I want no shared `.data/sync-staging` directory, so that transient SQL work is not presented as another Storage data root.
3. As an operator, I want an unavailable Replica root to stop synchronization, so that Storage never spills staged history into a service directory, temporary directory, or another volume.
4. As an operator, I want transient staging to be distinguishable from durable Resource contents, so that I do not mistake an interrupted session for another Replica.
5. As an operator, I want staging cleaned after completed, failed, and interrupted sessions, so that retries do not accumulate abandoned files.
6. As an operator, I want restart cleanup to affect only the owning Resource, so that recovery cannot remove another Resource's live or staged data.
7. As a User, I want SQL Replicas on two Devices to converge through SQL history, so that concurrent offline edits survive without raw-file replacement.
8. As a User, I want KV Replicas to converge through KV history, so that generations, nested values, and Tombstones retain their current semantics.
9. As a User, I want filesystem Replicas to converge through `offs` metadata and Content Revisions, so that paths and file contents are not synchronized as an additional generic file tree.
10. As a User, I want SQL, KV, and filesystem Resources to remain separate types, so that no Resource is inferred from a file extension, catalog capability, or directory layout.
11. As a User, I want one Resource's failed or large synchronization attempt not to block or overwrite another Resource, so that namespaces remain isolated.
12. As a User, I want deselection, deletion, and reselection to fence old staging work, so that an interrupted session cannot publish into a later Replica at the same canonical path.
13. As a User, I want first upload, compare publication, and uncertain-publication recovery to retain their exact destination and receipt checks, so that the staging change does not weaken write safety.
14. As an Application developer, I want the SQL `Database` facade to select its native staging, so that I do not supply a server path when requesting synchronization.
15. As an Application developer, I want browser SQL synchronization to keep bounded memory staging, so that browser Applications never configure or discover native disk paths.
16. As an Application developer, I want Password Manager to keep synchronizing only by its local database name and verified session, so that no server staging or Replica path enters the SDK contract.
17. As a maintainer, I want Storage adapters to supply authorization and transport only, so that `ofdb-sql`, `ofdb-kv`, and `offs` remain the owners of persistence, staging, reconciliation, and cleanup.
18. As a maintainer, I want obsolete staging arguments, configuration, setup recognition, and tests deleted, so that there is one synchronization path rather than a legacy fallback.

## Implementation Decisions

- Keep SQL databases, KV stores, and filesystems as distinct, kind-specific Resources. Synchronize each through its owner's history protocol. Do not represent SQL or KV Replica files as `offs` File Entries, and do not replicate the parent Replica root as a filesystem.
- Do not add a generic untracked-file API for this outcome. Untracked files would provide neither SQL/KV history reconciliation nor filesystem Content Revision semantics. Timestamps, modification order, file size, filename, and last-writer replacement must never decide Resource convergence.
- Treat staging as transient owner-internal work, not Resource content. It receives no Resource identity, catalog entry, Selection, Residency, or independent synchronization. A stage is never an alternate live Replica location.
- Move native SQL staging selection behind the `ofdb-sql` `Database` facade. High-level native exchange, read-only delivery, first-upload receive, and compare-publication operations no longer accept a staging directory. Storage and Device synchronization adapters stop constructing or forwarding staging paths.
- For a persisted native SQL Resource, derive staging from the opened Replica handle and its canonical Device-local location. Keep it in a private area belonging to that exact Resource under the configured Replica root. Validate the configured root and every derived component using the existing path and symlink protections.
- Preserve bounded memory staging for in-memory and browser SQL. Do not expose a native path through a portable API or make browser synchronization depend on native staging facilities.
- Give each SQL attempt unique transient naming and keep concurrent Resources isolated. Existing per-Resource session serialization and authorization checks remain in force. A failed stage creation or write fails that session without another location or staging implementation as fallback.
- Preserve SQL first-upload and compare-publication guarantees. Candidate construction stays separate from the live destination until the existing destination, revision, authorization, and exact receipt checks pass. The staging relocation must not change publication receipts or their recovery semantics.
- Keep KV exchange inside `ofdb-kv`; it does not need a SQL staging directory or a new external file spool. Keep filesystem staging inside `offs`; native Content Revisions continue to use revision-addressed temporary siblings and atomic publication within the owning filesystem Replica.
- Cleanup is owned by the persistence facade that created the stage. Successful completion removes transient work. Failure and cancellation remove it when possible and report unresolved cleanup without converting the failure into success. Reopening an owning store may clean only stale stages proven to belong to that store.
- Preserve retirement fencing independently of stage names and paths. Deselection, deletion, revocation when learned, and reselection must prevent stale work from publishing. Reuse of a canonical Resource path does not revive an earlier stage or publication attempt.
- Delete the global staging-directory construction, runtime fields and parameters, first-run recognition of that directory, and obsolete tests and documentation. Replace them with the owner-managed contract; do not leave a parallel legacy path.
- Compatibility decision: fresh server and Replica stores only. No migrations, persisted-format versions, sync-wire versions, aliases, dual reads, fallback paths, legacy warnings, or old-directory cleanup logic. New code does not read, adopt, or reopen the former global staging area. Existing browser IndexedDB vaults are not changed or erased.
- Do not expose staging or Replica disk paths through HTTP, generated clients, SDK state, catalog metadata, or synchronization messages. No HTTP or synchronization wire contract change is required. The native Rust SQL facade contract changes directly, without a compatibility overload.

## Testing Decisions

- **Primary seam: Storage's existing public native and WebSocket synchronization runtime with real persistence and Device-configured roots.** Extend the existing native replication and WebSocket synchronization tests rather than adding a staging-specific service interface. Run SQL, KV, and filesystem workflows between authorized endpoints with different roots. Verify convergence after offline edits, restart, first upload, pull, compare publication, and reconnect through the same public entry points used in production.
- At that seam, pause or interrupt real sessions and verify that transient writes occur only beneath the owning Device root, no global staging directory is created, and no other Resource or shared Node control store receives Resource staging or contents. Do not assert private stage filenames, Redb tables, or internal method calls.
- Exercise two User/Application namespaces and concurrent sessions for different Resources. Verify that one failed attempt does not modify or clean another Resource's data. Verify unavailable roots, disk/write failures, cancellation, and restart produce explicit failures with no fallback writes.
- Reuse existing deselection, deletion, reselection, revocation, and stale-publication scenarios. Interrupt work before apply or publication and prove that old work cannot affect a later authorized Replica. Preserve accepted writes that the existing owner contract says may already have committed.
- **Owner contract seam: the public `ofdb-sql` `Database` synchronization API.** Update existing history-session tests to call the path-free API. Cover bounded staging, interrupted first upload, compare-publication recovery, cleanup after drop and reopen, and two open databases with different roots. Browser and in-memory tests continue to prove bounded memory behavior without native paths.
- Run the existing `ofdb-kv` public history tests and `offs` public synchronization and staged-content tests as regression seams. They should demonstrate that no additional file-copy synchronization is needed; do not add tests for a new untracked-file abstraction.
- **Product regression: the existing real-backend Password Manager browser flow.** Verify offline use, named first upload, subsequent ciphertext updates, restart, reconnect, and restore and unlock in a fresh browser. Assert that the Application neither receives nor configures a server staging path and that Storage receives ciphertext only.
- Run focused Rust owner and Storage tests, applicable feature-powerset and Clippy checks, and the affected real-backend browser checks. No OpenAPI regeneration is needed unless implementation unexpectedly changes a public HTTP contract; such a change requires an explicit contract review rather than silent inclusion.

## Out of Scope

- A generic untracked-file feature, timestamp-based file synchronization, raw Redb file copying, or last-writer-wins file replacement.
- Mounting or synchronizing the whole Device Replica root through `offs`.
- Metadata-only SQL or KV Replicas, SQL/KV Passthrough Residency, or merging SQL and KV Resource identities.
- New Resource types, new reconciliation algorithms, sync-wire changes, durable replay, transparent multihop delivery, or a new sync scheduler.
- Migrating, importing, cleaning, or deleting old server stores; changing or deleting browser vault data.
- Password Manager vault-format, encryption, authentication, or SDK redesign beyond proving this change does not regress its existing public flow.
- Storage inventory UI changes and general redesign of service control-state persistence.

## Further Notes

- Advances [M2: Single-Node encrypted synchronization](../../docs/goal.md#m2--single-node-encrypted-synchronization) and [M3: Two-Device offline use and administration](../../docs/goal.md#m3--two-device-offline-use-and-administration).
- Current source evidence: Storage passes one service-data staging directory to native and WebSocket SQL history operations. Native SQL creates temporary record files there for dedicated Replicas. KV exchange does not consume that directory. `offs` already stages filesystem Content Revisions inside the owning filesystem Replica and publishes them by revision-addressed rename.
- The observed global directory is therefore an SQL staging-placement problem, not evidence that SQL, KV, and filesystems need another file synchronization layer. This specification records target behavior; no implementation or qualification is claimed.
