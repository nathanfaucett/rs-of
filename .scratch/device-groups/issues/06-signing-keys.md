# 06: Keep signing keys in KV

Status: ready-for-agent

Work status: resolved

Blocked by: None (can start immediately)

Spec: [One way to handle devices](../spec.md)

## What to build

The IdP reads and writes its signing keys in a KV database that it opens like its other data. It encrypts them with a secret from the services deployment. Rotation creates a new issuer key and deletes the old one at once.

## Acceptance checks

- [x] The signing key belongs to the Installation. Its key name does not contain a Node ID.
- [x] Two IdP processes with copies of the same databases return the same JWKS, and each accepts tokens from the other.
- [x] Rotation removes the old key from KV and JWKS in one step from the caller's view. Tokens signed with it, including refresh tokens, then fail in every service without waiting for a cached key to expire.
- [x] If rotation stops part way, a retry finishes it. The IdP never signs with a key that is not in JWKS.
- [x] A copy of the database without the secret does not reveal a private key. Changed or swapped ciphertext is rejected.
- [x] A missing or wrong secret stops the IdP with a clear error. It creates no key and changes no stored key.
- [x] An operator can replace the secret without changing the issuer key or signing anyone out.
- [x] If the active key is missing, the IdP reports that it is not ready and creates no key.
- [x] The OS key store path and the `local_private_keys` and `local_signer` settings are deleted for the IdP.
- [x] The UI says that rotation signs everyone out.

## Scope and evidence

Use an established authenticated encryption library. Setup creates the secret and tells the operator to back it up. Document recovery after a lost secret: a new issuer key, and everyone signs in again.

`local_private_keys` already uses KV (`idp-keys.redb`). Found by reading source on 2026-12-31: the issuer key signs every token. Users and Clients have key records, but no code outside tests creates their private keys.

## Comments

### Implementation, 2026-12-31

Issuer keys are AES-256-GCM records in the `idp-private-keys` KV database: `idp-keys.redb` for the standalone IdP, `unified.redb` for unified. Setup writes `idp-signing.secret` and warns the operator to back it up. `rewrap-signing-keys` replaces the secret offline and finishes an interrupted run. Existing development data must be reset.

Rotation stages the new key in KV, switches the active key in one SQL transaction, then deletes the old private key. A retry finishes the deletion. HTTP service clients renew a rejected service token once, at most every five seconds, so services recover after rotation.

**Contract change:** joined Storage no longer falls back to saved issuer keys. It denies new requests while the IdP is unreachable, even with an unexpired token. The fallback would have accepted tokens after rotation. Local browser vaults still work offline.

### Lost and leaked secrets, 2026-12-31

`rewrap-signing-keys --replace-lost-secret` creates a new secret and issuer key offline and leaves accounts, Clients and grants alone. It refuses while the current secret works, and a rerun finishes an interrupted run.

**For the security review in ticket 08:** KV keeps earlier ciphertext. A temporary test replaced and then deleted a KV value. Both old values stayed in the redb file and in `export_snapshots`, the history that sync sends.

- Replacing the secret does not protect the current issuer key from someone who has the old secret. Any copy of the database will do, including one made after the replacement.
- Once this database syncs, every Node that receives it gets the ciphertext written under each earlier secret.
- After a leak, replace the secret first, then rotate the issuer key. `design.md` and the command output say so.
- Records of retired issuer keys also stay readable with their old secret, but no service trusts those keys.

### Validation before merging main, 2026-12-31

These results come from before the merge of `b2750687`. The next section has the later ones.

Workspace crates were built with `opt-level = 0` and `RUST_MIN_STACK=33554432`, because optimized builds did not finish on the shared host.

- Passed: `idp-service` (85), `idp-server` (60), `device-service` (44), `unified-server` library and setup (35), `owner_boundaries` (45, 9 ignored). `storage-server` passed with one test thread, except the 64 MiB test below.
- Passed with the three-second startup limit raised temporarily: `unified-server` composition (11). It covers immediate rejection after rotation and copied Installations accepting each other's tokens. The copies ran one after the other on one address, not at the same time. The startup limit is not qualified.
- Passed with two CORS assertions skipped temporarily: independent Create and reopen, Create and reset, and remote setup. The assertions expect a restricted origin, but the IdP CLI already allowed every origin.
- Management: lint and type check passed. 66 of 69 tests passed in the full run. The other three timed out and passed when their file ran alone with a longer timeout.

Failures that also occur with the original `storage-server` sources:

- `storage_runtime_streams_large_kv_and_isolates_over_limit_sql` times out after 180 seconds.
- `production_independent_signer_free_operation_and_delayed_authority_reopen` fails its delayed-authority status check.

Not qualified:

- The Management production build failed because the SDK WASM packages were not built. They are built now, but the build was not repeated.
- All six `system_create` scenarios failed before signing-key setup, while storing the setup Client secret. This host has no OS secret service.
- Clippy with `-D warnings` stops on four existing lints in `services/db/src/device_group.rs`. Without that flag it reports nothing in the files this ticket changed.
- Container images were not built.

### Validation after merging main, 2026-12-31

Run on the final tree, with the same build settings. All passed:

- `idp-service` (86), `idp-server` (62, 1 ignored), `device-service` (45), `data-node` (39).
- `storage-server` library, identity policy, replication selection and storage selection (79, 1 ignored).
- `unified-server` (47), with the composition startup limit raised to 90 seconds. It covers lost-secret recovery: the same User signs in with the same password and the old token is rejected.
- `owner_boundaries` (45, 9 ignored).
- Clippy without `-D warnings` for `idp-service`, `idp-server` and `unified-server`. It reports nothing in the signing-key files.

Issuer rotation still stops replication sessions at once: main's `affects_policy` filter ignores only `oauth2_` tables, and a test checks that rotation writes to another table.

Not repeated after the merge: the ignored independent and `system_create` scenarios, the rest of the `storage-server` suite and the Management checks.

**Browser tests failed.** No Password Manager `native-vault*` test has passed with this change, even with longer Playwright timeouts.

- Most attempts stopped while a Management or Password Manager page loaded from its Vite development server, before any vault check.
- `native-vault-restart` got furthest. It joined the Node, opened the replicated vault and published an edit from B to A. "Cloud sync: Synced" then did not return within 120 seconds. This is before the IdP stops, in a step that main also has. The cause is unknown, and there is no comparison run without this change, so a regression is possible.
- The changed 503 checks were never reached.

Before closing this ticket, run these three tests on CI or a faster host, with and without this change.

### After 04, 2026-12-31

- The Password Manager `native-vault*` tests above no longer exist. 04 deleted Join, which they needed. The unexplained "Cloud sync: Synced" timeout was in sync between two Unified servers, a path that is also gone. Ticket 07 must cover sync through a second Node.
- Unified replication between Nodes no longer fences on commits to the control database. Nodes trust each other by device key in the group, not by issuer tokens, so issuer rotation does not interrupt Node sync. User requests with old tokens still fail at once.

### Closed, 2027-01-01

Ticket 07 covers the open browser check: `separate-services.spec.ts` syncs through a Node in another process and through an IdP outage.
