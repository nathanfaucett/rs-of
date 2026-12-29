# 04. Stream multi-frame heads discovery and resumable SQL sync

Status: ready-for-agent

Blocked by: #01, #02, #03

Spec: [Reliable, bounded, delta-first SQL synchronization](../spec.md)

## What to build

Replace SQL sync v9 in one clean cutover with a streaming, multi-frame protocol that discovers differences through table/range Merkle digests and compact Automerge heads, pins read-only snapshots per page, enforces write-time row limits, resumes large Databases across bounded range cursors, and delivers async abort frames reliably.

## Acceptance checks

- [ ] Replace the SQL sync wire protocol cleanly with no v9 compatibility shim. Enforce one shared frame-sizing encoder limit (accounting for outer transport framing overhead) and support multi-frame continuations for selection, discovery summaries, bundled row deltas, chunked row snapshots ($> 1\text{ MiB}$), and snapshot recovery while preserving atomic batch apply.
- [ ] Enforce explicit maximum row value and per-row retained-history limits at local SQL `INSERT` and `UPDATE` admission, returning `ErrorKind::LimitExceeded` before commit so admitted local writes never create an unsyncable Replica.
- [ ] Intern table IDs per frame/range (eliminating repeated table name strings per row). Compare table-level and bounded range Merkle digests first, then persisted per-row `(heads, metadata)` summaries without reconstructing Automerge documents; for differing rows, negotiate missing deltas from Automerge `heads` (`get_changes(&shared_heads)` / bounded head discovery) so wire inventory size stays independent of total lifetime commits on a row.
- [ ] Separate active in-memory stage/decode working-set budgets from cumulative disk-staged (`O_TMPFILE`) or paged session volume, releasing memory budget as batches flush or commit. Add `(Resource, peer, scope)` resumable range cursors so Databases $> 64\text{ MiB}$ and $> 500,000$ cumulative edits cold-restore and converge across sessions within bounded memory.
- [ ] Pin one read-only storage snapshot across discovery and outbound export for each bounded page (releasing before network waits between pages), lazily create stage files only when records arrive (0 `O_TMPFILE` creations on idle rounds), batch `SharedSyncStage` writes instead of committing 1 Redb transaction per record, pipeline full-duplex send/receive where supported, and `.await` bounded async `SyncMessage::Abort` sends instead of `.now_or_never()`.

## Scope and evidence

`db/sql-history`, `db/sql`, and `db/sql-engine-automerge` own these changes. Reject legacy peers explicitly. Current sync v9 repeats table names on every key, enumerates every historical change hash in `discover()` (hitting a 64 MiB wall around ~280k–400k total edits), buffers all `Outbound` snapshots/changes in RAM while opening 1 transaction per changed row, charges `~3x` monotonic `ReceiveBudget` (blocking restore above ~21 MiB), eagerly opens 22 `O_TMPFILE`s per idle bidirectional session, commits 1 Redb transaction per `SharedSyncStage` record, and drops `.now_or_never()` `Abort` frames on async/WASM transports. Staged `HistoryRecord` validation and adapter wiring are covered in tickets 05 and 06.
