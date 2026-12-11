# 03: Add direct vault sync to Password Manager

**What to build:** Let two mutually approved Password Manager devices sync an encrypted vault through the new SDK without signing in, including validated restore into a clean profile and offline merge. See the [SDK spec](../spec.md).

**Blocked by:** [SDK 01 — Add and remove devices in Settings](01-add-remove-devices.md) and [SDK 02 — Open a WebRTC transport between approved Peers](02-open-webrtc-transport.md).

**Status:** ready-for-agent

**Work status:** open

- [ ] One application coordinator owns both direct and signed-in Storage sync. Direct sync attaches the existing vault handle with its validator and one durable sync scope. Direct sync works while the vault is locked; the transport sees only encrypted vault history.
- [ ] Initial restore, independent-history merge, and interrupted publication use the validated SQL workflow and real publication recovery. No raw history shortcut or second recovery journal in the SDK.
- [ ] Production Chromium covers pairing to first sync, clean-profile restore, offline edits, and reconnect against the real room service. The existing real Storage browser case still passes.
- [ ] No automatic fallback or transfer between direct and Storage modes. Do not silently rebind a previously bound vault.
