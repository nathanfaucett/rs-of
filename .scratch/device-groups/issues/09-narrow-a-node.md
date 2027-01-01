# 09: Delete data when a Node is narrowed

Status: ready-for-agent

Work status: open

Blocked by: 05

Spec: [One way to handle devices](../spec.md)

## What to build

When an administrator limits a Node, it frees the data outside the new rule without losing the only copy.

## Acceptance checks

- [ ] The Node deletes a Resource only after another trusted Node confirms that it holds the same history and, for filesystems, the same content.
- [ ] If no Node confirms, the copy stays and the UI shows a warning. Deletion completes later when one does.
- [ ] A write that arrives during the check is not lost. A restart resumes the work.
- [ ] A Passthrough copy does not count as holding content.
- [ ] A newly narrowed Node also deletes accounts and keys, if it had them. At least one Node keeps everything.

## Scope and evidence

Deletion affects local copies only and creates no Tombstone.

## Comments

### From 05

- A narrower rule stops sync and keeps the data on both Nodes. The Resource also stays in the Node's own inventory, so the Node can still name what lies outside its rule.
- The code that retires a local copy is kept for this ticket and has no production caller now: `reconcile_selected_copies`, `reconcile_kv_selected_copies` and `remove_unselected_projected_resources` in `storage-service`, with `local_copy.rs`. Use it or delete it. The names still say "selected".
- `hold_content` in `data-node` keeps trying to fetch missing File System content for a Resource that a rule now excludes, with a delay of up to 30 seconds. Stop it when the copy is retired.
- Two Nodes with a rule never exchange with each other. Only a full Node can confirm that it holds a copy.
