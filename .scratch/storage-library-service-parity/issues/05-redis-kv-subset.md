# 05: Redis-compatible KV subset

**What to build:** Existing Redis clients can use a documented ofdb KV command subset while expiry, transactions, tombstones, generations, and structured errors remain consistent with the public KV contract. See the [spec](../spec.md).

**Blocked by:** 04: KV public contract conformance.

**Status:** ready-for-agent

- [ ] A real Redis client passes public tests for the documented GET, SET, DELETE, scan, expiry, and transaction subset.
- [ ] Unsupported Redis commands and unsupported KV data types fail explicitly without partial compatibility claims.
- [ ] Redis protocol behavior maps to public KV generations and tombstones instead of introducing a second data model.
- [ ] Redis-specific clustering, Lua, eviction, and replication behavior is either excluded or separately documented.
- [ ] Frame, connection, decoded value, expiry, and request limits are enforced at the service seam.
