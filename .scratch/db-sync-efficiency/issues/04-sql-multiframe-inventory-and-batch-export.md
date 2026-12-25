# 04: Add multi-frame SQL inventories, batched change export, and metadata-aware deltas

**What to build:** Large SQL databases exchange complete row-change inventories across multiple frames without truncating past 1 MiB, export multiple missing changes per Logical Row with one document reconstruction, and send incremental deltas even when a row carries unchanged nonempty metadata. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [x] SQL `Inventory` messages span multiple bounded 1 MiB frames instead of silently dropping remaining rows and forcing full snapshot fallbacks.
- [x] `RowReconciler` exposes batched change export so `build_outbound` opens one read transaction per batch and reconstructs each modified row document at most once regardless of how many missing changes it exports.
- [x] Metadata digests are compared separately from document history so rows with unchanged nonempty metadata still transfer incremental changes; changed metadata continues to transfer safely without dropping deletions or drop events.
- [x] Outbound batch chunking avoids repeated `serialized_size` probes and slice cloning per frame.
- [x] The SQL sync wire protocol version is bumped cleanly with no legacy compatibility adapter, and current protocol docs match the new version.
- [x] Tests cover inventories exceeding 1 MiB, multi-change single-row export reconstruction counts, unchanged nonempty metadata delta transfer, changed metadata/deletion convergence, and rejection of old protocol versions.
