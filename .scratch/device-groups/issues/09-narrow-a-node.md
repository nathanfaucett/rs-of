# 09: Delete data when a Node is narrowed

Status: ready-for-agent

Work status: implemented for Resources; the accounts and keys check waits for 08

Blocked by: 05

Spec: [One way to handle devices](../spec.md)

## What to build

When an administrator limits a Node, it frees the data outside the new rule without losing the only copy.

## Acceptance checks

- [x] The Node deletes a Resource only after another trusted Node confirms that it holds the same history and, for filesystems, the same content.
- [x] If no Node confirms, the copy stays and the UI shows a warning. Deletion completes later when one does.
- [x] A write that arrives during the check is not lost. A restart resumes the work.
- [x] A Passthrough copy does not count as holding content.
- [ ] A newly narrowed Node also deletes accounts and keys, if it had them. At least one Node keeps everything.

## Scope and evidence

Deletion affects local copies only and creates no Tombstone.

## Comments

### From 05

- A narrower rule stops sync and keeps the data on both Nodes. The Resource also stays in the Node's own inventory, so the Node can still name what lies outside its rule.
- The code that retires a local copy is kept for this ticket and has no production caller now: `reconcile_selected_copies`, `reconcile_kv_selected_copies` and `remove_unselected_projected_resources` in `storage-service`, with `local_copy.rs`. Use it or delete it. The names still say "selected".
- `hold_content` in `data-node` keeps trying to fetch missing File System content for a Resource that a rule now excludes, with a delay of up to 30 seconds. Stop it when the copy is retired.
- Two Nodes with a rule never exchange with each other. Only a full Node can confirm that it holds a copy.

### Work done

Branch `feat/free-narrowed-data`. The guide to the protocol is in `services/data-node/README.md`, "How a Node frees a copy".

- The narrowed Node sends its exact history to a full Node over the authenticated Node connection. The full Node confirms only if its history contains all of it, both Nodes have the same group revision, and the rule still excludes the Resource. For a File System it also reads and hashes all content again.
- The narrowed Node then takes exclusive access to the store, compares the history with the confirmed one, checks the group again under the group lock, and records the decision on disk. Only then does it remove files.
- A stop before the record leaves the complete copy. A stop after it lets the next start finish the removal without another Node.
- The code named in "From 05" is renamed or deleted. Content fetches run only for Resources inside the rule.
- `Device.holdsDataOutsideRule` in the Device API drives the warning on the Devices page. It is absent until the Node reports for its current rule.

### Evidence

- Real Nodes: `services/data-node/tests/device_service/narrowing.rs`. Browser: `apps/management/tests/devices.spec.ts`. Exact comparison of the confirmed history: the `retire_copy` tests in `storage-service`.
- Mutations: without the history comparison, the `storage-service` tests for SQL and File Systems fail, but the test with concurrent writes on real Nodes still passes. It does not hit that short window. With any content state accepted, the Passthrough test fails.
- At least one Node keeps everything: the Node of the services cannot get a rule and cannot be removed. Tests in `device_service/main.rs` check both.
- Open: accounts and keys. Nodes do not hold them before 08. See "From 09" in 08.

### Limits

- Names of SQL databases and KV stores do not sync. If the full Node does not know the name of a live copy, the copy stays.
- Data that never synced before the rule was narrowed stays with its warning. Widen the rule to sync it.
- The warning state is in memory. After a restart it is unknown until the Node reports again.
- A full Node cannot prove that a narrowed Node really deleted a copy. It shows what the Node reports.
- Grant rows stay on the narrowed Node.
