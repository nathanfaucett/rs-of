# 03: Deliver the SQL-only browser package and remove the combined port

**What to build:** `@ofsdk/sql` builds and loads a SQL-owned WASM port with the complete existing SQL interface. SQL and KV packages then have independent generated artifacts and test ownership, the combined database port is gone, and existing SDK and application workflows continue through the new SQL port.

**Blocked by:** 01: Move tagged values to the shared value owner; 02: Deliver the KV-only browser package.

**Status:** ready-for-agent

Work status: resolved

## Scope and non-goals

Move all SQL browser bindings and SQL-owned qualification to the new port, rewire the SQL package and packed artifact, delete the combined crate, and complete integration validation. Preserve the deep SQL synchronization workflow in the SQL adapter. Do not move reconciliation into the SDK, redesign filesystem internals, create a shared database facade, change supported TypeScript behavior, or add compatibility shims for raw generated modules.

## Dependencies

Ticket 01 must remove SQL's serialization dependency on the KV facade. Ticket 02 must give KV a working independent browser port before the combined crate is deleted. Integrate their changes without restoring the old codec exports or KV-generated imports.

## Acceptance checks

- [ ] A SQL-owned WASM crate exposes the complete SQL database, client, transaction, commit-watch, history, migration-support, transport, replica-peer, staging, publication, and recovery interface, with no KV exports.
- [ ] SQL uses the shared value codec from ticket 01 and does not import the KV facade for tagged serialization.
- [ ] Existing SQL TypeScript CRUD, typed reads, explicit transactions, migrations, schema checks, commit wakeups, handle lifetime, errors, and failed-load retry retain their behavior.
- [ ] Real Chromium tests prove SQL history exchange, direct replica sync, private staging, application validation, pinned revisions, local commit fences, compare-publish receipts, uncertain-publication recovery, and persistent reopen.
- [ ] The SQL artifact retains its tested 16 MiB linear-stack setting and loads in Window and dedicated module Worker realms.
- [ ] The packable SQL root, browser, declarations, and raw package entry points contain only SQL; the offline packed-consumer Vite build and repeated real-browser suite pass without raw KV constructors or synchronization types.
- [ ] The combined `ofdb-wasm` crate, generated module names, obsolete tests, and combined-port documentation are deleted. No aliases, wrapper crates, dual artifacts, migrations, or legacy entry points remain.
- [ ] SQL and KV each build independently with locked dependencies; one Resource's source changes do not require generating the other Resource's artifact.
- [ ] KV behavior delivered by ticket 02 still passes after final integration, and neither package attempts to share handles or a global WASM runtime.
- [ ] SQL persisted IndexedDB data and history wire version 7 remain compatible; KV persisted data and history wire version 3 remain unchanged.
- [ ] SDK SQL attachments and orchestration remain unchanged and pass their existing tests. Password Manager SQL workflows and Logger SQL plus filesystem workflows pass affected checks.
- [ ] Filesystem ownership and behavior remain unchanged; run affected filesystem build or browser checks required by shared build or KV facade changes.
- [ ] Current database, package, build, and qualification documentation names only the resource-owned ports and their actual tested support.
- [ ] Final validation follows the specification and `CONTRIBUTING.md`: curated Rust tests, appropriate Clippy and CRAP checks, frontend preparation, filtered TypeScript build/test/lint/type check, packed SQL consumer, and real-browser dependent tests. Any unrun scenario is recorded as unqualified.

## Current evidence and qualification limits

- Passed: 78 SQL browser tests in each checkout and both packed-consumer runs; 20 KV browser tests; 29 SDK browser tests on retry and 172 SDK unit tests. Frontend preparation, focused lint and type checks, and WASM Clippy passed.
- Failed: Logger device image check and real-node setup for both Logger and Password Manager.
- Timed out: Password Manager Vitest, `just test`, and `just crap`. Full native facade suites and workspace Clippy were not run. These checks remain unqualified.
- Review fixes in `3e102ecd` update WASM cache inputs and packed SQL CI coverage. These results do not qualify broader browser, two-Device, filesystem, or KV Storage workflows.
