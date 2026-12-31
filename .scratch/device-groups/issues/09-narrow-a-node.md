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
