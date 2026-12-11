# 03: Add direct vault sync to Password Manager

**What to build:** Let two mutually approved Password Manager devices sync an encrypted vault through the new SDK without signing in, including validated restore into a clean profile and offline merge. See the [SDK spec](../spec.md).

**Blocked by:** [SDK 01 — Add and remove devices in Settings](01-add-remove-devices.md) and [SDK 02 — Open a WebRTC transport between approved Peers](02-open-webrtc-transport.md).

**Status:** ready-for-agent

**Work status:** blocked on signed-in Storage regression

- [x] One application coordinator owns both direct and signed-in Storage sync. Direct sync attaches the existing vault handle with its validator and one durable sync scope. Direct sync works while the vault is locked; the transport sees only encrypted vault history.
- [x] Initial restore, independent-history merge, and interrupted publication use the validated SQL workflow and real publication recovery. No raw history shortcut or second recovery journal in the SDK.
- [x] Production Chromium covers pairing to first sync, clean-profile restore, offline edits, and reconnect against the real room service.
- [ ] The existing real Storage browser case still passes.
- [x] No automatic fallback or transfer between direct and Storage modes. Do not silently rebind a previously bound vault.

## Comments

- Eight Password Manager cases passed in production Chromium against the real signaling server. The SQL Chromium case verified recovery after a lost publication receipt and reopen, independently for each destination.
- The real Storage browser regression is blocked before sign-in. Installation creation panics in the unchanged `PrivateKeyKeyringRepo::load` when it encounters local private-key storage. Restore and merge through signed-in Storage are not qualified by these direct-sync tests.
