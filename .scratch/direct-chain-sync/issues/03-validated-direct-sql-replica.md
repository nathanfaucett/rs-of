# 03: Support validated direct SQL restore and independent-history merge

**What to build:** Extend the direct SQL slice so a Peer can restore a missing database and merge independently created histories through the existing validated SQL replica workflow without server-only behavior being faked.

**Blocked by:** 02 — Demonstrate mutual-ACL SQL sync through the Chain SDK.

**Status:** ready-for-agent

- [ ] An authorized Peer can introduce a supported database that has no local retained history, and the destination restores it through the validated replica workflow.
- [ ] Two independently created histories merge using the caller-supplied record policy and application validation before local publication.
- [ ] The direct adapter supplies real pinned snapshot revisions and guarded publication outcomes required by the existing SQL facade.
- [ ] Uncertain direct publication can be checked or resolved to a real terminal outcome without synthetic receipts or inferring success from transport completion.
- [ ] Validation failure, a changed destination, a reused operation identity, or an obsolete session publishes nothing.
- [ ] Restart and retry recover pending outcomes and then continue with fresh validated state.
- [ ] An established validated binding can use routine direct SQL history exchange under the same trust assumptions as the current replica workflow.
- [ ] Existing SQL replica, initial-merge, publication-recovery, and Password Manager vault-format tests remain valid through public interfaces.
