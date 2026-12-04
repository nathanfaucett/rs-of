# 03: Give each filesystem Resource its own offs Replica

Status: ready-for-agent

**What to build:** Each filesystem Resource is an independent `offs` directory tree at the configured Device root in Unified and standalone. An Application can use several filesystem Resources for the same User without sharing content or identity between them.

**Blocked by:** 01: Store SQL Replicas at the Device-configured root.

- [x] Each filesystem Resource has a canonical local Replica directory. Nested folders are File Entries within that Resource, not separate Resources. Do not put the Replica root or live SQL/KV files under `offs` sync.
- [ ] Authorized Devices with different roots sync nested metadata and content and reopen after restart. Verify two filesystem Resources in one User/Application namespace stay independent and that an unselected Device gets no Replica.
- [ ] Catalog reads do not provision a Replica. Denied requests, invalid paths, and unavailable roots fail without creating content elsewhere. Preserve Full and Passthrough behavior through the existing owner contract.
- [x] Delete shared-host filesystem Replica opens and old standalone content and generation paths. Keep catalog metadata separate. Verify deselection, deletion, and reselection cannot let a stale handle publish to a new Replica at the canonical path.
- [ ] Fresh stores only. Leave incompatible stores untouched. No migration, version selector, fallback, or sync protocol change.

Advances M3: Two-Device offline use and administration. Reuse the existing filesystem owner and native replication tests.

## Comments

Work status: in progress. Storage owner and focused native filesystem tests passed. The broader suite stopped on a Management policy fixture error and a stack overflow. Persistent volume identity is not qualified.
