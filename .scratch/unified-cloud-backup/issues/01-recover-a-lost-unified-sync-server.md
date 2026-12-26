# 01: Recover a lost Unified Sync Server

**What to build:** Give operators one cold backup and restore procedure for a Unified Node with local Resource storage. Use existing private cloud tools. See the [spec](../spec.md).

**Blocked by:** [01: Accurate Logger cloud status](../../logger-sync-status/issues/01-accurate-logger-cloud-status.md)

**Status:** ready-for-agent

- [ ] Capture Node control and key state, configuration, the configured Replica root, and retained SQL, KV, filesystem metadata and file content as one set while all writers are stopped. Record the cutoff, build, origins, paths, and permissions.
- [ ] Verify the copied set before accepting it. An incomplete copy fails verification and a failed new copy preserves a prior recovery point.
- [ ] After Logger reports Synced, use an external Replica root and restore only from the backup on a clean replacement. With the old authority stopped, verify sign-in, vault unlock and read, a Logger image read, and KV data through public interfaces.
- [ ] Verify an earlier recovery point after a later deletion. Document that files and edits pending at capture can be missing. Check the cutoff before reconnecting live peers.
