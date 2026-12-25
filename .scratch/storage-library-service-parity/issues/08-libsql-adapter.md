# 08: libSQL query and storage adapter

**What to build:** An optional libSQL-compatible SQL adapter can serve explicit queries and transactions when it proves the public SQL contract, format policy, and recovery behavior. See the [spec](../spec.md).

**Blocked by:** 02: PostgreSQL SQL query parity.

**Status:** ready-for-agent

- [ ] Real local and network libSQL acceptance passes public SQL transaction, schema, migration, deadline, and structured error tests.
- [ ] Lost commit outcomes, stale transactions, and serialization conflicts have explicit public behavior.
- [ ] Persisted formats and wire protocols state clean reset or migration behavior and reject incompatible forms without fallback.
- [ ] The adapter does not claim offline CRDT history unless it implements the complete SQL history contract.
- [ ] Unsupported libSQL features and remote protocol differences fail explicitly.
