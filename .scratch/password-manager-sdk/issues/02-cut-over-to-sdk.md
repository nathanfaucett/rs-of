# 02: Replace Password Manager auth and sync with the public SDK

Status: ready-for-agent

Work status: implementation complete; reconnect browser qualification open

**What to build:** A User can sign in and sync a named encrypted vault through `@ofsdk/sdk`. Delete the app's OIDC factory, Node discovery, session controller, and sync controller as part of the same cutover. Reuse the existing OIDC and named SQL sync modules. Do not ship a parallel path, a temporary public token bridge, or a version selector.

**Blocked by:** None (can start immediately).

**Scope override:** This ticket supersedes the parent spec's old-remote-key compatibility and mixed-version requirements. Use the unchanged local database name `password-manager-v1` as the sole exact Storage key in the current verified User/Application namespace. No aliases, fallback lookup, backfill, or data migration. A Resource registered only under the retired key remains untouched and is not discovered by this flow. Do not delete vault data or change the local database name.

- [x] Shared SDK discovery distinguishes setup required from an unavailable or invalid Node without gating offline vault access. Dynamic registration, configured fixed Client sign-in, callback, and reload work. The app keeps configuration, navigation, consent, and token-free Svelte signals.
- [x] The SDK attaches the app-owned SQL database by name with its validation and merge rules. It owns authorized lookup, transport, first-commit wake-up, retries, reconnect, and cancellation. No route schedules sync, and the app receives no credentials, OAuth login state, or remote Resource IDs through this interface.
- [x] Same-login renewal retains sync. Sign-out and replacement, including same-User replacement and cross-tab changes, retire old work before cleanup. Failed credential cleanup is visible and cannot silently resume upload after reload. Detach does not sign out or close the app's database handle.
- [x] Delete direct Storage source imports, source aliases, obsolete alias/controller tests, and unused low-level dependencies. Clean builds and browser preparation use public workspace exports.
- [ ] SDK checks cover session and cancellation failures. Real-backend browser checks cover offline access, create or backup restore after an empty start, reconnect, and fresh-browser restore. The vault view updates and Storage receives ciphertext only.

## Comments

The SDK/OIDC tests and 27 seeded Chromium tests passed; the focused first-upload/fresh-browser restore flow passed again after review fixes. The E2E code has reconnect and foreground triggers, and sync unit tests cover retry on `online`; a real-backend reconnect scenario was not run. The normal-Installation suite had two Create/Join timeouts waiting for `/setup/node`.
