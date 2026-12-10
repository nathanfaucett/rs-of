# 01: Extract the Password Manager synchronization coordinator

**What to build:** Give Password Manager one coordinator for its existing local and Storage synchronization lifecycle and status. Preserve the current public workflows while making the coordinator the single place that will later compose direct Chain synchronization.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] Existing local-only, signed-in, sign-out, and offline behavior works through the coordinator without duplicate database attachments or background workers.
- [ ] The coordinator attaches the same persistent SQL Database with the existing vault history policy and validation.
- [ ] Existing local, connecting, syncing, synced, and error states retain their user-visible meaning.
- [ ] Detach, sign-out, vault close, and login replacement complete in a defined order without late attachment or use-after-close races.
- [ ] Signed-in synchronization remains active while a vault is locked, and local vault use remains available while offline.
- [ ] Current Password Manager unit and real-backend Chromium acceptance checks pass without a second synchronization workflow.
- [ ] The coordinator exposes a documented composition point for direct sync without enabling that path or adding fallback behavior in this ticket.
