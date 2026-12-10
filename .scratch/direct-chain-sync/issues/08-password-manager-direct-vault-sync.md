# 08: Add direct encrypted-vault sync to Password Manager

**What to build:** Let two isolated Password Manager clients pair while signed out and synchronize only encrypted vault history through the selected real browser transport and the application's single synchronization coordinator.

**Blocked by:** 01 — Extract the Password Manager synchronization coordinator; 03 — Support validated direct SQL restore and independent-history merge; 06 — Qualify the Iroh WASM browser candidate; 07 — Implement the WebRTC browser fallback, only when required.

**Status:** ready-for-agent

- [ ] A User can create or import a pairing invitation, inspect the Chain and Peer identity, and approve the other client without an account.
- [ ] Two clients synchronize only when each local ACL actively contains the other public key; one-sided approval exposes no vault metadata or history.
- [ ] A missing vault is restored and independently created vault histories merge through the existing vault record policy and validation.
- [ ] Offline edits and deletions on both clients converge after reconnection without designating a permanent primary.
- [ ] Ciphertext synchronization continues while clients are locked, and master passwords, Account Encryption Keys, decrypted private keys, plaintext records, and Endpoint private keys never enter the Chain or rendezvous payloads.
- [ ] Password Manager exposes only its versioned encrypted-vault SQL protocol, not generic SQL, KV, filesystem, or arbitrary Resource attachment.
- [ ] Status distinguishes local-only, waiting for mutual approval, connecting, syncing, synced, and stopped states without revealing the remote ACL.
- [ ] Local revocation stops later work on both sides, retains already received local history, and offers no remote-erasure claim.
- [ ] Existing Storage sign-in remains explicit and never becomes an automatic fallback for direct denial or transport failure.
- [ ] Production-build acceptance uses two isolated browser profiles and no IdP, Management, Device, or Storage processes; only rendezvous and any required relay run.
