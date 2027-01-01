# Native Storage replication lifecycle

A Node replicates SQL, KV, and filesystem Resources with the other Nodes of its [Node group](../device-service/GLOSSARY.md). Membership and [Sync Rules](../data-node/README.md#what-a-node-gets) decide what two Nodes exchange. The runtime checks the current group before exchange and uses owner history to recover pending work after restart.

## Low-level runtime mechanisms

Storage has no periodic full-database reconciliation scan. Group changes, catalog/open events, and peer-inventory changes rebuild admission.

Each admitted peer and Resource has its own worker. A SQL or KV exchange uses only that Resource’s catalog, local copy, and history. The sync owner handles initial reconciliation, committed-change coalescing, writes arriving during a pass, and retries. Transport failure retries within that worker without reloading the whole Resource inventory.

For each admitted peer, Resource, and session role, Storage keeps a change checkpoint in memory. An established round compares only the rows that changed since the last completed pass, and a round with no pending work reads no row documents. A session that reaches its wire budget resumes from a range cursor. A restart, a reopened local copy, or a group change discards checkpoints, and the next round compares the full Resource.

Only local client commits wake SQL outbound work. Rows applied by sync and local metadata writes do not, so Storage does not forward a received change to a further peer.

A per-peer, kind, and Resource ID session gate serializes incoming and outgoing database sessions. Simultaneous initiation yields to the lower endpoint ID. Incoming work queues rather than being rejected merely because outbound work is active.

Each admitted filesystem has a metadata worker. A Full Residency request fetches missing revisions through authorized peers, checks their content, and rechecks access before saving the mode. If a fetch fails, the prior rule stays in effect. A retry can reuse verified bytes from the earlier attempt.

## Restart and delivery

Startup loads the group and the Resource catalogs. Each admitted live Resource starts with a fresh inventory exchange. Owner history identifies missing batches and retains earlier commits across an interruption. Local commit notifications and filesystem wakeups can be lost on shutdown. Startup recovers the work from owner history. Cancellation or a lost response leaves reconciliation pending until a fresh exchange succeeds or the current group removes admission.

A persisted Resource Tombstone schedules a separate delivery to each authorized peer. The peer applies the Tombstone before it acknowledges delivery. Storage records completion in the Node control store for the exact local endpoint, peer endpoint, namespace, Resource kind, and Resource ID. Startup skips deliveries with a receipt. If the acknowledgement or receipt is lost, Storage retries the idempotent Tombstone.

## Policy fencing and execution checks

A group change fences accepted streams and outbound work before a new admission plan is published. Stale plans cannot reopen admission. Removed-peer and canceled jobs are joined; feed closure stops the supervisor.

Only a committed change of the Node group fences replication. Commits to the control database do not.

Handshake admission, endpoint allowlisting, and queued bytes do not authorize later mutation. Transport, frame, send, receive, and apply paths recheck the current group at their execution boundaries. An admitted operation may finish; learned denial blocks later operations.

A learned removal or rule change stops exchanges that are no longer allowed, including one in progress.

## Limits

The group supplies the peers and every policy change. Inventory changes trigger admission rebuilds, initial catch-up for new peers, and cancellation for removed peers.

The standalone HTTP-only Storage runtime does not provide native DATA background replication. Its request-time authorization is a separate path. One composed process does not require one physical database file.
