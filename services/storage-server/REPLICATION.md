# Native Storage replication lifecycle

This document describes low-level native replication behavior, not qualification of every deployment or convergence case. Storage-owned SQL, KV, and filesystem Selection are implemented. Focused runtime coverage exercises connected-peer SQL/KV replication, local filesystem namespace isolation/deselection/Residency boundaries, and Storage-authorized connected-peer filesystem metadata exchange. Broader filesystem synchronization, offline convergence, and complete revocation are not qualified. Target ownership and current limits are in [Storage design](../storage-service/docs/design.md).

## Low-level runtime mechanisms

Storage has no periodic full-database reconciliation scan. Policy changes, catalog/open events, and peer-inventory changes rebuild admission.

Each admitted peer and selected Resource has its own worker. A SQL or KV exchange uses only that Resource’s catalog, local copy, and history. The sync owner handles initial reconciliation, committed-change coalescing, writes arriving during a pass, and retries. Transport failure retries within that worker without reloading the whole selected-resource inventory.

A per-peer, kind, and Resource ID session gate serializes incoming and outgoing database sessions. Simultaneous initiation yields to the lower endpoint ID. Incoming work queues rather than being rejected merely because outbound work is active.

Each selected filesystem has a metadata worker. Filesystem content and Residency reads use separate authorized paths. Metadata completion alone does not prove that all content is present locally.

## Restart and delivery

Startup loads persisted Selections and the Resource catalogs after trusted policy and approved peer inventory are available. Each admitted live Resource starts with a fresh inventory exchange. Owner history identifies missing batches and retains earlier commits across an interruption. Local commit notifications and filesystem wakeups can be lost on shutdown. Startup recovers the work from owner history. Cancellation or a lost response leaves reconciliation pending until a fresh exchange succeeds or current policy removes admission.

A persisted Resource Tombstone schedules a separate delivery to each authorized peer. The peer applies the Tombstone before it acknowledges delivery. Storage records completion in the Node control store for the exact local endpoint, peer endpoint, namespace, Resource kind, and Resource ID. Startup skips deliveries with a receipt. If the acknowledgement or receipt is lost, Storage retries the idempotent Tombstone. Receipts use a new key in the existing control store. The wire protocol and existing persisted records require no migration.

## Policy fencing and execution checks

A policy invalidation fences accepted streams and outbound work before a new admission plan is published. Stale plans cannot reopen admission. Removed-peer and canceled jobs are joined; feed closure stops the supervisor.

Handshake admission, endpoint allowlisting, and queued bytes do not authorize later mutation. Transport, frame, send, receive, and apply paths recheck current trusted policy at their execution boundaries. An admitted operation may finish; learned denial blocks later operations.

The Device API does not expose Resource Selection. Storage owns SQL, KV, and filesystem Selection. The Management app shows desired Selection separately from Resource access, local Residency, and Replica readiness, which is not reported. Device revocation stops later authorized work when learned, but does not transfer Resource ownership or remotely erase copies.

## Host requirements and limits

Install trusted policy-change notifications before starting background replication, and propagate startup errors. A remote HTTP policy client without durable invalidation notifications is insufficient. Do not replace this requirement with a dummy subscription or polling timer.

The host must also maintain the approved endpoint inventory. Inventory changes trigger admission rebuilds, initial catch-up for new peers, and cancellation for removed peers. Local catalog creation/deletion and selected-copy events trigger the required local work, including cleanup with no available peers.

The standalone HTTP-only Storage runtime does not provide native DATA background replication. Its request-time authorization is a separate path. One composed process does not require one physical database file.
