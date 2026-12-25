# 02: PostgreSQL SQL query parity

**What to build:** A service caller can use PostgreSQL as a SQL query backend without changing public SQL transaction, statement, migration, deadline, or error behavior. See the [spec](../spec.md).

**Blocked by:** 01: SQL public contract conformance.

**Status:** ready-for-agent

- [ ] PostgreSQL query operations pass public SQL transaction, statement, migration, and structured error tests.
- [ ] Serializable transactions, serialization conflicts, unsupported PostgreSQL types, failed commits, and deadline expiry have explicit public outcomes.
- [ ] The adapter does not claim CRDT history or offline synchronization behavior.
- [ ] Real PostgreSQL acceptance covers explicit SQL text and typed statement paths.
- [ ] A lost commit response remains unknown and does not classify rollback from a transport error.
