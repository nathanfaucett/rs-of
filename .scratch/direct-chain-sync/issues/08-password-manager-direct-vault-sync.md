# 08: Add direct encrypted-vault sync to Password Manager

**What to build:** Let two isolated Password Manager clients pair while signed out and synchronize only encrypted vault history through the selected real browser transport and the application's single synchronization coordinator.

**Blocked by:** 01 — Extract the Password Manager synchronization coordinator; 03 — Support validated direct SQL restore and independent-history merge; 06 — Qualify the Iroh WASM browser candidate; 07 — Implement the WebRTC browser fallback, only when required.

**Status:** ready-for-agent

**Work status:** resolved

- [x] A User can create or import a pairing invitation, inspect the Chain and Peer identity, and approve the other client without an account.
- [x] Two clients synchronize only when each local ACL actively contains the other public key; one-sided approval exposes no vault metadata or history.
- [x] A missing vault is restored and independently created vault histories merge through the existing vault record policy and validation.
- [x] Offline edits and deletions on both clients converge after reconnection without designating a permanent primary.
- [x] Ciphertext synchronization continues while clients are locked, and master passwords, Account Encryption Keys, decrypted private keys, plaintext records, and Endpoint private keys never enter the Chain or rendezvous payloads.
- [x] Password Manager exposes only its versioned encrypted-vault SQL protocol, not generic SQL, KV, filesystem, or arbitrary Resource attachment.
- [x] Status distinguishes local-only, waiting for mutual approval, connecting, syncing, synced, and stopped states without revealing the remote ACL.
- [x] Local revocation stops later work on both sides, retains already received local history, and offers no remote-erasure claim.
- [x] Existing Storage sign-in remains explicit and never becomes an automatic fallback for direct denial or transport failure.
- [x] Production-build acceptance uses two isolated browser profiles and no IdP, Management, Device, or Storage processes; only rendezvous and any required relay run.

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

## Product qualification

The opt-in app adds signed-out invitation creation/import, Chain and Peer
inspection, explicit approval, and local revocation. Direct and Storage use the
same worker slot and vault record policy. No vault format, Storage contract, or
existing retained data migration is required. Direct invitation and attachment
versions are independent of the Storage contract. Endpoint trust persists in
browser-local storage; the user must explicitly reselect direct mode after reload.

The production static build passes two Chromium tests with two isolated browser
contexts and the existing rendezvous router, without owner service processes.
They cover locked restore, unlock and decrypt, independent vault history merge,
offline edits and Trash convergence, synthetic secret absence from observed
signaling and DataChannel sends, and local revocation with retained data. The
SQL prerequisite probe separately covers one-sided admission denial and retry
of guarded publication after reload. The product test checks immediate local
revocation, not a full additional rendezvous retry window after revocation.

Limits: host-local direct ICE, foreground browser tabs, one pair per active
worker, no relay configuration, no backup link, no remote erasure, and no
qualification of other browsers or the extension. Default builds stay off.

## Comments

Review-fix `1f83f75b`: `direct-final.log` records four passing production-build
Chromium cases, including binding to the first Chain after revoke/reload and
retry after a revocation write failure. `da82fd0a` waits for the Storage
attachment in the clean-profile fixture; `real-storage-final.log` records the
passing real-Node encrypted-history regression. The binding covers one
Chain/protocol or one Storage base/issuer/subject/Application; unknown pre-
binding history stays local. No fallback, catalog bridge, or vault format
migration.
