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

## Browser SQL prerequisite (partial)

The opt-in `chain-webrtc` WASM build can now register a validated SQL replica
without registering the raw SQL route for that ID. It uses the ticket 03
attachment and publication wire protocol, but browser sessions always stage
and validate. IndexedDB compares the local revision and writes the history and
receipt in one transaction. The Chain journal uses a separate local metadata
key from the Storage journal. No migration is required. An IndexedDB write
already issued at the time of revocation can finish. Publication is guarded per
destination, not atomic across both peers.

The isolated Chromium SQL probe uses two browser contexts, IndexedDB, WebRTC,
and signed signaling through the real rendezvous router. It checks one-sided
admission denial, validation rejection without publication, cancellation of a
pending operation after reload, pristine restore, independent-history merge,
and offline inserts and deletion. The probe restarts rendezvous between
attempts to avoid waiting for its attempt TTL. It uses test SQL rows, not vault
records, and does not replace Password Manager production-build acceptance.

Run the probe with a WASM stack size that matches the SQL package build:

```sh
RUSTFLAGS='-C link-arg=-zstack-size=16777216' wasm-pack build db/wasm --target web --dev --out-dir ../../.tmp/webrtc-wasm -- --locked --features chain-webrtc
cargo build --locked -p of-chain-sdk --features native --bin chain-rendezvous
CHAIN_TEST_VALIDATED=1 node net/chain-sdk/tests/webrtc-sql/run.mjs <playwright-index.mjs> <chromium-binary> .tmp/webrtc-wasm '' target/debug/chain-rendezvous
```

Still open: Password Manager pairing and status controls, the single
coordinator's direct attachment, application-policy and locked-vault
acceptance, relay and broader browser qualification, and backup linking.
Neither the default SQL WASM build nor Password Manager enables direct sync.
