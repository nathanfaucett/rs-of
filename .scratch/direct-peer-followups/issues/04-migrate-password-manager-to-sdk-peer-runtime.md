# 04: Migrate Password Manager to the SDK peer runtime

**What to build:** Password Manager composes the new SDK peer store and direct-sync session instead of carrying peer runtime logic. The application's local peer persistence, device identity storage, cross-tab revocation fan-out, device settings store, direct-sync coordinator, and room reconnection logic are deleted and replaced by the SDK pieces. The application imports the signaling client nowhere; room access flows through the SDK. What remains application code: user-assigned device labels, consent and fingerprint confirmation UI, vault binding policy (one durable sync scope, pristine check, no rebinding, no fallback or transfer between direct sync and signed-in Storage), the vault validator, QR generation and scanning, and Svelte state bindings. The user-visible workflow is unchanged: Settings → Devices pairing, removal, offline removal, direct vault sync while locked, clean-profile restore, and offline merge all behave exactly as today. Unreleased project rules apply: delete the replaced glue, keep no parallel legacy paths.

**Blocked by:** [02 — Add SDK browser peer store](02-add-sdk-browser-peer-store.md), [03 — Add SDK direct-sync session manager](03-add-sdk-direct-sync-session-manager.md)

**Status:** ready-for-agent

**Work status:** resolved

- [x] The application's peer persistence, identity storage, revocation fan-out, settings store, and direct-sync coordinator are deleted, not wrapped
- [x] The application no longer imports the signaling client; room access flows through the SDK
- [x] Vault binding policy, validation, labels, consent UI, QR UI, and Svelte bindings remain application code
- [x] Mode separation is preserved: no fallback or automatic rebinding between direct sync and signed-in Storage
- [x] Removals stop live tabs immediately even when the durable write fails
- [x] The existing Password Manager devices acceptance passes unchanged: pairing, locked-vault restore, offline merge, mode isolation, and removal
- [x] No stale documentation references the deleted application glue

## Comments

- 2026-12-11: The Settings preview keeps presence hints, so the SDK gained `watchPeerPresence` (Room join through the SDK, no caller Room handle) and re-exports `parseSignalingUrl`; the application no longer imports the signaling client. The devices acceptance injects its removal-failure into the peer store database `ofsdk-peer-store` instead of the deleted application database. The direct-sync session keeps one attempt per approved Peer, so `Sync vault` reports a requested sync and restarts only a session without a Room.
