# Native Storage replication lifecycle

Storage owns native replication of SQL, KV, and filesystem Resources. In Unified, the [Node group](../device-service/GLOSSARY.md) decides which peers exchange data: a full member gets every Resource, and a Node with a Sync Rule gets none until Sync Rules filter Resources. Selection does not control this exchange. The low-level runtime also accepts a Selection policy; the text below calls the admitted Resources selected in both cases. The runtime checks current policy before exchange and uses owner history to recover pending work after restart.

## Low-level runtime mechanisms

Storage has no periodic full-database reconciliation scan. Policy changes, catalog/open events, and peer-inventory changes rebuild admission.

Each admitted peer and selected Resource has its own worker. A SQL or KV exchange uses only that Resource’s catalog, local copy, and history. The sync owner handles initial reconciliation, committed-change coalescing, writes arriving during a pass, and retries. Transport failure retries within that worker without reloading the whole selected-resource inventory.

For each admitted peer, Resource, and session role, Storage keeps a change checkpoint in memory. An established round compares only the rows that changed since the last completed pass, and a round with no pending work reads no row documents. A session that reaches its wire budget resumes from a range cursor. A restart, a reopened local copy, or a policy or Selection change discards checkpoints, and the next round compares the full Resource.

Only local client commits wake SQL outbound work. Rows applied by sync and local metadata writes do not, so Storage does not forward a received change to a further peer.

A per-peer, kind, and Resource ID session gate serializes incoming and outgoing database sessions. Simultaneous initiation yields to the lower endpoint ID. Incoming work queues rather than being rejected merely because outbound work is active.

Each selected filesystem has a metadata worker. A Full Residency request fetches missing revisions through authorized peers, checks their content, and rechecks access before saving the mode. If a fetch fails, the prior rule stays in effect. A retry can reuse verified bytes from the earlier attempt.

## Restart and delivery

Startup loads persisted Selections and the Resource catalogs after trusted policy and approved peer inventory are available. Each admitted live Resource starts with a fresh inventory exchange. Owner history identifies missing batches and retains earlier commits across an interruption. Local commit notifications and filesystem wakeups can be lost on shutdown. Startup recovers the work from owner history. Cancellation or a lost response leaves reconciliation pending until a fresh exchange succeeds or current policy removes admission.

A persisted Resource Tombstone schedules a separate delivery to each authorized peer. The peer applies the Tombstone before it acknowledges delivery. Storage records completion in the Node control store for the exact local endpoint, peer endpoint, namespace, Resource kind, and Resource ID. Startup skips deliveries with a receipt. If the acknowledgement or receipt is lost, Storage retries the idempotent Tombstone. Receipts use a new key in the existing control store. The wire protocol and existing persisted records require no migration.

## Policy fencing and execution checks

A policy invalidation fences accepted streams and outbound work before a new admission plan is published. Stale plans cannot reopen admission. Removed-peer and canceled jobs are joined; feed closure stops the supervisor.

In a Node, only a committed change of the Node group fences replication. Commits to the control database do not. A host without a Node group tells which tables of its control database can change policy; tables for authorization codes, consents, and refresh tokens do not.

Handshake admission, endpoint allowlisting, and queued bytes do not authorize later mutation. Transport, frame, send, receive, and apply paths recheck current trusted policy at their execution boundaries. An admitted operation may finish; learned denial blocks later operations.

The Device API does not expose Resource Selection. Storage owns SQL, KV, and filesystem Selection. Management shows readiness for the Node that serves the Selection request. A remote Node has unknown readiness. An unchanged local state through a successful exchange can report synchronized. A Full filesystem also requires locally readable current file revisions. Passthrough requires a reachable provider. A learned removal cancels exchanges with the removed Node, including one in progress.

## Host requirements and limits

Install trusted policy-change notifications before starting background replication, and propagate startup errors. A remote HTTP policy client without durable invalidation notifications is insufficient. Do not replace this requirement with a dummy subscription or polling timer.

The host must also maintain the approved endpoint inventory. Inventory changes trigger admission rebuilds, initial catch-up for new peers, and cancellation for removed peers. Local catalog creation/deletion and selected-copy events trigger the required local work, including cleanup with no available peers.

The standalone HTTP-only Storage runtime does not provide native DATA background replication. Its request-time authorization is a separate path. One composed process does not require one physical database file.
