# 02: Recover Room restart

**Status:** ready-for-agent
**Work status:** resolved

**Blocked by:** None

Implement the Room restart contract in the parent recovery specification. Define and enforce one durable commit point for the binding and code, recover derived state on reload, and coordinate concurrent tabs and in-flight sync. Preserve local data and state accurate outcomes to the user. Update current documentation and record persisted-data and protocol effects.

## Acceptance

- [x] All Room restart acceptance checks in the recovery specification pass.
- [x] Logger history ticket 08 can be verified on both sides of the commit point.
- [x] Focused tests and applicable browser and real Device synchronization tests pass.

## Comments

Validation on 2026-12-16: Logger unit tests 77 passed, lint and svelte-check clean, and the real-Node sync suite passed 6 tests in about 13 minutes. One first run failed only because the test used the default Portless port and the active proxy used 1357; instead of changing the app, I reran with PORTLESS_PORT=1357.

Resolved for the interaction and coordination contract. One IndexedDB transaction commits the binding and its code; a failure before it keeps the old binding, and a failure after it keeps the new code and recovers on reload. Storage and direct exchanges share one cross-tab boundary, a failed writer wakes reconciliation, and the first Room claim stores its code so other tabs can show it.

Proven by the device suite: two tabs cannot commit conflicting transitions, a stale confirmation cannot replace a committed Room, a restart waits for a real exchange boundary and syncs only in the new Room, commit failure differs from settings-repair failure, and the committed code survives a peer-store failure.

Qualification limits, recorded not hidden:

- Cross-tab isolation stops exchanges at the commit boundary; it does not stop a peer that is mid-write outside that boundary.

The missing signed-in Storage restart coverage is now part of the real-Node sync suite. One test holds a real in-flight Storage exchange open in a second tab, completes the Room claim, restarts into a new Room, and checks that both tabs read the new code, Storage reports local-only after wakeups, and no new Storage exchange starts.
