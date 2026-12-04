# 03: Resource-scoped cleanup and retirement fencing

**What to build:** SQL staging is cleaned and recovered only by its owning Resource. Interrupted work cannot publish after cancellation, deselection, deletion, or reselection, and one namespace cannot affect another.

**Blocked by:** 02: Path-free SQL delivery and publication.

**Status:** ready-for-agent

- [ ] Successful SQL sessions remove their transient stages. Failure and cancellation remove them when possible; unresolved cleanup is reported without turning the session into a success or moving work elsewhere.
- [ ] Reopening an owning SQL store cleans only stale stages proven to belong to that store. It does not remove live contents, another Resource's active stage, publication receipts, or unrelated files.
- [ ] Deselection, deletion, learned revocation, and reselection fence existing staging and publication work before a canonical Resource path can be reused. An old handle or delayed attempt cannot write into the later Replica.
- [ ] Interrupted first upload and compare publication recover only against their original destination and exact operation receipt. An unrelated stale stage or recovery record neither selects nor blocks the current destination.
- [ ] Two User/Application namespaces can synchronize concurrently. A failed, canceled, or restarted attempt in one does not modify, clean, or expose data belonging to the other.
- [ ] Existing per-Resource authorization and execution checks remain effective at apply and publication boundaries. Writes already accepted under the current owner contract survive; later unauthorized work stops when denial is learned.
- [ ] Public SQL owner and real Storage runtime tests inject interruption before apply and publication, restart, path reuse, and concurrent namespace activity. Assertions use retained data, accepted writes, and operator-visible cleanup rather than internal implementation calls.
- [ ] No generation-based live location, migration, version selector, legacy cleanup path, fallback, or compatibility handling is introduced.

Advances M2: Single-Node encrypted synchronization and M3: Two-Device offline use and administration.
