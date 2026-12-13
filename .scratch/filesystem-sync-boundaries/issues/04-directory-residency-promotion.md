# 04: Support directory Residency promotion through sync

**What to build:** Make the sync facade promote a directory subtree to Full Residency by fetching every descendant File Entry's missing current Content Revision through the authorized provider path before applying the rule. Single-file promotion and Passthrough demotion keep their current behavior. Users can materialize a whole subtree for offline work without manually fetching each file.

**Blocked by:** 02 — Replace metadata gossip with checked incremental sync.

**Status:** ready-for-agent

- [ ] Promoting a directory with locally missing descendant content fetches each missing current revision and then applies Full Residency to the directory rule.
- [ ] Empty directories and directories whose content is already retained promote successfully without a provider request.
- [ ] A missing provider, denied operation, stale revision, failed transfer, or digest mismatch leaves the previous Residency rule unchanged; no partial rule is applied.
- [ ] Content already fetched before a later failure may remain locally retained, but it does not become visible as a different File Entry revision and does not change Residency.
- [ ] Single-file promotion, longest-prefix Residency rules, Passthrough demotion, and reference-aware content eviction behave as before.
- [ ] Tests cover multiple descendants, nested directories, concurrent provider changes between reads, empty directories, and a replica with no reachable provider.
- [ ] Documentation states that promotion is explicit content materialization; it does not add automatic FUSE materialization, Passthrough mounts, or background whole-replica downloads.
- [ ] Focused filesystem integration tests and affected storage-server/FUSE checks are run, with limits recorded.

**Current evidence:** The sync facade currently fetches the exact path before changing its rule, but content lookup rejects directories as non-files, so directory promotion always fails. No production caller was found; Storage sets root Residency directly. This is a latent public-API bug, not a reported production outage.
