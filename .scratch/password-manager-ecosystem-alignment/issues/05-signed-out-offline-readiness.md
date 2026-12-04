# 05: Show offline readiness without sign-in

Status: ready-for-agent

Work status: open

Parent: [M2 spec](../spec.md)

**What to build:** A signed-out vault user can see whether offline use is ready, see a registration failure, and get a reconnect notice only after going offline. Move service-worker registration and readiness state to the headless Svelte package and reuse its online state. Keep the service worker cache policy, notifications, dialogs, CSS, and SDK glue in the app.

**Blocked by:** None (can start immediately).

## Acceptance checks

- [ ] A signed-out user sees offline readiness notices and registration errors. An initially online page does not announce “Back online”; an offline-to-online transition does.
- [ ] A browser with the production build and installed service worker can reload offline and reopen a local vault without sign-in. Use a browser assertion, not a build-output check alone. Keep `test:offline` as the entry point for offline checks.
- [ ] The shared helper does not depend on vault crypto, SDK glue, or app UI. Extract generic idle timing only if it is independent of the vault and SDK. Keep the lock decision in the app.
- [ ] Run the headless package checks and the app checks for offline behavior.

## Qualification limits

The headless package already has online state. The proposed offline behavior has not been tested.
