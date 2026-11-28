# 04: Merge independent current-format histories

**What to build:** A User with local history and a current keyed Storage Resource can review and approve a merge without choosing or entering an ID. The SDK manages the publication and its outcome. See the [spec](../spec.md).

**Blocked by:** [03: Restore synced data on a fresh browser](03-restore-keyed-resource.md).

Status: ready-for-agent

- [ ] Review uses a pinned read-only snapshot and a private SQL candidate. Decline leaves both live copies unchanged. Application policy validates the source and candidate without exposing master passwords or decrypted records to the SDK.
- [ ] Approval applies only to the exact context and reviewed revisions. Preserve compatible history, encryption envelopes, and Tombstones. Compare-publish the candidate, then save local history and the binding atomically only after the exact verified receipt and local revision check. Leave sync detached.
- [ ] Reload preserves the new pending operation and its candidate. Only the original verified sign-in may retry publication. An authorized fresh sign-in to the same context may resolve the exact operation without replaying it. Receipt absence does not mean cancellation. Do not start another merge while the outcome is unresolved.
- [ ] Use one pending-operation format with no version, migration, or compatibility reader. Do not fall back to ordinary sync after a failed guarded operation.
- [ ] Test approval, decline, changed revisions, lost receipts, resolution, and failed local publication through the public SDK and real-backend browser flow. Inspect both owners and confirm retained encrypted edits and deletions. Do not claim compatibility with old histories.
