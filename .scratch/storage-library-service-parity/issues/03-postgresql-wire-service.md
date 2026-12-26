# 03: PostgreSQL wire service

**What to build:** Existing PostgreSQL clients can connect to a supported ofdb SQL service subset while the public SQL contract, unsupported features, and explicit transaction outcomes remain visible. See the [spec](../spec.md).

**Blocked by:** 02: PostgreSQL SQL query parity.

**Status:** ready-for-agent

- [x] A real PostgreSQL client can connect and execute the documented supported statement and transaction subset.
- [x] Unsupported statements, types, migrations, and server features fail explicitly rather than producing silent compatibility behavior.
- [x] PostgreSQL wire serving maps to the public SQL client and structured error contract.
- [x] The service does not imply CRDT history, offline synchronization, or PostgreSQL extension compatibility outside the documented subset.
- [x] Protocol, connection, decode, and request limits are enforced before public SQL execution where practical.
