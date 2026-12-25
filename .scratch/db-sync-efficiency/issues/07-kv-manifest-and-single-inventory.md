# 07: Add KV head-digest manifests, single inventory pass, and scoped validation

**What to build:** Bidirectional KV synchronization skips change-hash lists for unchanged keys using a head-digest manifest, exchanges missing-key inventories once per session instead of four times, uses hash-only inventory reads, and validates incoming batches against touched keys only. See the [spec](../spec.md).

**Blocked by:** 06: Make KV change and snapshot import single-pass.

**Status:** ready-for-agent
**Work status:** resolved

- [x] KV history protocol version is bumped cleanly (with no legacy adapter) to exchange a compact `(logical key, generation, head digest)` manifest first and skip change-hash inventories for matching documents.
- [x] Bidirectional sessions exchange missing-key inventories once per session instead of repeating full inventories in both directions.
- [x] `KvStore` exposes a hash-only inventory query that avoids `read_document` decoding and dependency vector allocation; `send_direction` reuses loaded histories/heads within a batch, avoids rebuilding `BTreeSet` per item, and packs inventory frames analytically without decrement-by-one size loops.
- [x] Recovery verification reuses applied head containment instead of re-reading full `KvHistory` per required item.
- [x] Candidate validation in `apply_batch` reads only previous values for keys touched by the incoming batch instead of calling `scan_all`.
- [x] Protocol tests assert zero change-hash traffic for unchanged keys on reconnect, single inventory exchange per session, touched-key-only validation reads, snapshot recovery, and rejection of old protocol versions; KV design docs reflect the new protocol version.
