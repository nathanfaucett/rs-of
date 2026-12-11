# 04: Migrate Password Manager to the SDK peer runtime

**What to build:** Password Manager composes the new SDK peer store and direct-sync session instead of carrying peer runtime logic. The application's local peer persistence, device identity storage, cross-tab revocation fan-out, device settings store, direct-sync coordinator, and room reconnection logic are deleted and replaced by the SDK pieces. The application imports the signaling client nowhere; room access flows through the SDK. What remains application code: user-assigned device labels, consent and fingerprint confirmation UI, vault binding policy (one durable sync scope, pristine check, no rebinding, no fallback or transfer between direct sync and signed-in Storage), the vault validator, QR generation and scanning, and Svelte state bindings. The user-visible workflow is unchanged: Settings → Devices pairing, removal, offline removal, direct vault sync while locked, clean-profile restore, and offline merge all behave exactly as today. Unreleased project rules apply: delete the replaced glue, keep no parallel legacy paths.

**Blocked by:** [02 — Add SDK browser peer store](02-add-sdk-browser-peer-store.md), [03 — Add SDK direct-sync session manager](03-add-sdk-direct-sync-session-manager.md)

**Status:** ready-for-agent

- [ ] The application's peer persistence, identity storage, revocation fan-out, settings store, and direct-sync coordinator are deleted, not wrapped
- [ ] The application no longer imports the signaling client; room access flows through the SDK
- [ ] Vault binding policy, validation, labels, consent UI, QR UI, and Svelte bindings remain application code
- [ ] Mode separation is preserved: no fallback or automatic rebinding between direct sync and signed-in Storage
- [ ] Removals stop live tabs immediately even when the durable write fails
- [ ] The existing Password Manager devices acceptance passes unchanged: pairing, locked-vault restore, offline merge, mode isolation, and removal
- [ ] No stale documentation references the deleted application glue
