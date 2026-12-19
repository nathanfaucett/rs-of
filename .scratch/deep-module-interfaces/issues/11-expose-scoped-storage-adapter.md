# 11: Expose one scoped Storage adapter through the application SDK

**What to build:** ApplicationSdk exposes a scoped Storage adapter that directly owns token exchange, session generation checks, cancellation, and connection adoption. Adding a Storage operation no longer requires a second handwritten forwarding method.

**Blocked by:** 10 — Unify Storage Resource catalog contracts.

**Status:** ready-for-agent

**Work status:** implemented; browser and application qualification incomplete

**Scope:** Move current lifecycle behavior into the scoped adapter, expose it through ApplicationSdk, delete the duplicated method pick-list and forwarding implementations, and migrate application callers and tests.

**Non-goals:** Do not change explicit SQL token capabilities, Resource authorization, sign-in, sign-out, or grant workflows. Do not remove lifecycle checks with the forwarding code.

**Current evidence or qualification limits:** The current SDK forwarding layer provides real epoch and cancellation protection but repeats every Storage signature. Existing SDK lifecycle and socket-adoption tests define the required behavior.

- [x] One scoped Storage adapter owns the current session generation, cancellation, token exchange, and connection adoption behavior.
- [x] ApplicationSdk exposes that adapter without a parallel handwritten method mirror.
- [x] Sign-out, replacement login, disposal, and caller cancellation reject obsolete work at the same admission and completion points.
- [x] Socket adoption closes obsolete or rejected connections exactly once and does not expose credential-bearing transport details.
- [x] Application callers migrate to the unified client surface with no duplicate compatibility layer.
- [ ] SDK unit, browser, and affected application tests pass after rebuilding workspace dependencies.

## Qualification limits

SDK and Storage client unit tests, the Storage collection tests, and focused builds, checks, and lint passed. The SDK browser suite had intermittent direct-peer disconnects. Password Manager's invite test failed before reaching Storage; the same failure reproduced on the integration base. The full workspace prepare timed out while compiling WASM. No HTTP, wire, or persisted format changed.
