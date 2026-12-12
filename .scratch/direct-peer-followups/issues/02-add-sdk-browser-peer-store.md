# 02: Add SDK browser peer store

**What to build:** The application SDK exposes a ready browser peer store so applications stop writing local peer persistence themselves. The store returns a device identity, a persistent approvals list, and device settings (signaling URL and Room ID) backed by origin-local storage. The identity is a nonextractable Ed25519 signing key created once per origin; simultaneous first launches converge on one key. Approvals keep the existing semantics: duplicate adds and removals are idempotent, invalid and local keys are rejected, and a removal that cannot be saved fails closed for that key in the current runtime and asks for a retry. Removals fan out to live tabs immediately through an origin-local broadcast channel, even when the durable write fails. The store exposes watch functions for approvals and settings and shares one instance between a Settings UI and a sync coordinator. Applications keep labels, consent, and application policy. No application changes in this ticket.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] The SDK public interface returns a working peer store with identity, approvals, and settings from origin-local storage
- [x] Identity survives reopen and concurrent first launches converge on one nonextractable key
- [x] Add/remove are duplicate-safe; invalid and local keys are rejected
- [x] A failed removal persists fail-closed behavior for that key in the current runtime and reports that removal must be retried
- [x] A removal in one tab stops use of that key in other live tabs immediately
- [x] Settings and approvals expose watch functions emitting the current state plus updates
- [x] SDK-level tests cover all of the above; the applications are unchanged
