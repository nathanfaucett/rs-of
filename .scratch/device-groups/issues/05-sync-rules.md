# 05: Replace Selection with Sync Rules

Status: ready-for-agent

Work status: open

Blocked by: 04

Spec: [One way to handle devices](../spec.md)

## What to build

A new Node gets everything by default. An administrator can limit it to chosen Applications, chosen Users, or both, when adding it or later.

## Acceptance checks

- [ ] Without a rule, a second Node receives every Resource, including one created after it joined.
- [ ] With a rule, it receives only matching Resources. If the rule names Applications and Users, a Resource matches both.
- [ ] Both Nodes check the rule before they send and apply. A changed rule takes effect on live exchanges.
- [ ] Nodes do not accept group changes from a Node that has a rule.
- [ ] The three Selection tables, the `/selections` API, its clients, and its UI are deleted.

## Scope and evidence

Data outside a narrower rule stays on disk until 09. Residency does not change.

## Comments

### From 04

- The Device service stores and syncs rules, but nothing applies them. A Node with a rule learns the group and gets no Resources. Remove that block, and the warning in `SyncRuleFields.svelte`, when rules apply.
- A Node with a rule must read the group from full members and never send group changes.
- Rule IDs are only checked for form, count and duplicates. A rule can name an Application or User that does not exist.
- Unified replicates to full members without Selection. `LocalReplicationAuthorizer` still has the Selection mode, `StorageRuntime::set_policy_changes` and `idp_service::ofdb::is_token_state` for it. Only Storage tests use them now. Delete them with Selection, together with `management.replication.*` scopes.
- A connection hint that a joined Node learns is only the address of the Node that invited it. With three Nodes the group has a star shape until each `network.json` lists the others.
