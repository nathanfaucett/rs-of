# 05: Replace Selection with Sync Rules

Status: ready-for-agent

Work status: resolved

Blocked by: 04

Spec: [One way to handle devices](../spec.md)

## What to build

A new Node gets everything by default. An administrator can limit it to chosen Applications, chosen Users, or both, when adding it or later.

## Acceptance checks

- [x] Without a rule, a second Node receives every Resource, including one created after it joined.
- [x] With a rule, it receives only matching Resources. If the rule names Applications and Users, a Resource matches both.
- [x] Both Nodes check the rule before they send and apply. A changed rule takes effect on live exchanges.
- [x] Nodes do not accept group changes from a Node that has a rule.
- [x] The three Selection tables, the `/selections` API, its clients, and its UI are deleted.

## Scope and evidence

Data outside a narrower rule stays on disk until 09. Residency does not change.

## Comments

`NodeGroup` applies the rules. `shares` asks `Group::permits` for the Application and User of a Resource, and both Nodes must match. Three places use it:

- `inventory` sends only identities inside the rule, so a limited Node does not learn that others exist.
- `admit` drops identities that the peer sends outside the rule.
- `access` guards each handshake, frame, send and apply, in both directions.

A committed rule change fences every live session before it is published. Sessions then start again for the Resources that still match.

A Node with a rule receives the group history and sends an empty one. It also refuses to restore a new Node. Full Nodes ignore group history from a limited Node.

Three faults showed up when the tests restarted a limited Node, and are fixed here:

- A refused File System stream closed the connection that all Resources share.
- Two Nodes with different group histories fenced every session once a second. A Node now compares the staged history with its own first.
- Two Nodes that dial each other at the same time could keep different connections. Only the connection that exchanged the group carries Resources, so one direction stayed blocked. The accepting Node now keeps the connection that exchanged the group.

`LocalReplicationAuthorizer` is deleted, because only the group is left behind it. Handlers use `NodeGroup` directly. `DeviceClient` in `data-node`, the replica readiness tracker, `storage.selection.manage`, the `STORAGE_DEVICE_*` settings except `STORAGE_DEVICE_ENDPOINT_ID`, and the unused `NativeReplication*` models went with Selection.

VALIDATION

### From 04

- The Device service stores and syncs rules, but nothing applies them. A Node with a rule learns the group and gets no Resources. Remove that block, and the warning in `SyncRuleFields.svelte`, when rules apply.
- A Node with a rule must read the group from full members and never send group changes.
- Rule IDs are only checked for form, count and duplicates. A rule can name an Application or User that does not exist.
- Unified replicates to full members without Selection. `LocalReplicationAuthorizer` still has the Selection mode, `StorageRuntime::set_policy_changes` and `idp_service::ofdb::is_token_state` for it. Only Storage tests use them now. Delete them with Selection, together with `management.replication.*` scopes.
- A connection hint that a joined Node learns is only the address of the Node that invited it. With three Nodes the group has a star shape until each `network.json` lists the others.
