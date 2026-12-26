# 01: Accurate Logger cloud status

**What to build:** Show one cloud status for Logger records and images. Reuse the current controls and SDK callbacks. Local editing remains available. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Show Synced only after both attachments complete for the active sign-in. Report pending work or a record or image error in the existing status surface.
- [ ] Cover setup failure, sign-out, and account or mode replacement. Retired callbacks cannot change current status.
- [ ] Against a real Node, delay or interrupt image delivery after records arrive. Verify pending or error status, then verify the recovered image opens and status becomes Synced. Check Password Manager if the shared control changes.
