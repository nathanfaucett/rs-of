# 05. Resolve File System hierarchy conflicts and bound metadata I/O

Status: ready-for-agent

Work status: resolved

Blocked by: [02. Stream bounded KV continuations and enforce transport backpressure](02-bounded-continuations-and-transport-backpressure.md), [03. Cut discovery replay, unblock writers, and compact physical history](03-discovery-summaries-read-snapshots-and-compaction.md), [04. Unify durable commit signals and browser KV selective sync](04-unified-commit-signals-and-browser-kv-sync.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Reliable, bounded KV synchronization](../spec.md)

## What to build

Ensure concurrent offline File System directory/file edits and interrupted multi-path directory renames always converge to a deterministic, navigable directory tree with no unlisted orphan files or children under regular files, and eliminate whole-Replica `scan_all()` calls in `FileSystem::list` and redundant full-file hashing during metadata apply.

## Acceptance checks

- [ ] Offline deletion of empty directory `logs` on one Replica and offline creation of `logs/day.txt` on another Replica converge after metadata sync to an identical, navigable tree on both Replicas where `list("")`, `entry("logs")`, `list("logs")`, and `read("logs/day.txt")` agree.
- [ ] Offline write of regular file `docs` on one Replica and offline write of `docs/readme.md` on another Replica (under either Generation timestamp order) converge deterministically on both Replicas with zero children stranded under a `FileKind::File` parent and concurrent edits kept recoverable under the documented conflict rule.
- [ ] Interrupting a multi-entry directory `rename` across metadata batches never exposes corrupt bindings or loses entries, converges cleanly on retry, preserves permanent retirement markers, and rejects conflicting `(file_id, revision)` digest aliases before commit.
- [ ] `FileSystem::list` with 10× unrelated paths outside the target directory reads only the bounded directory prefix and targeted retirement markers (no `scan_all()`), routine metadata apply skips rehashing already-verified immutable local `(file_id, revision, content_digest)` files while preserving byte verification on first publication and explicit integrity checks, and tests record separate counts for metadata visits, KV physical reads, content reads, and wire bytes.

## Scope and evidence

Owns `fs/file-system` (`ordered.rs`, `file_system.rs`, `content_changes.rs`) and `packages/file-system`. No migrations, no versions, out with the old in with the new: implement the conflict rules directly at the File System owner boundary with no versioned metadata shims or legacy paths. Non-goals: folder ACLs, multi-tab concurrent root writers, or redesigning revision-bound file byte transfer RPCs.

A focused two-Replica probe reproduced the unlisted orphan after concurrent `delete("logs")` and `write("logs/day.txt")`. Parent-file vs. child-create and interrupted multi-batch `rename` remain unverified in existing tests. `FileSystem::list` currently calls `visible_metadata` (`scan_all()`), and metadata validation hashes full retained files when `(file_id, revision)` is absent from the key's prior value.
