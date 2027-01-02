# 08: Sync accounts and keys

Status: ready-for-agent

Work status: resolved

Blocked by: 05, 06, and 07

Spec: [One way to handle devices](../spec.md)

## What to build

An operator can move the services to another Node after a failure. Users keep their accounts, passwords, and logins.

## Acceptance checks

- [x] A Node without a rule receives the identity, Management, and keys databases. The services contain no sync code.
- [x] With Node A stopped and the services pointed to Node B, a User signs in, and tokens issued before the move still work.
- [x] Revoking one refresh token leaves the User's other logins alone. A used or revoked record never becomes valid again through sync.
- [x] A Node with a rule never receives accounts or keys. A test checks its files and the frames sent to it.
- [x] Before the services move to a Node, the operator can see whether it has missed recent changes, such as a key rotation.
- [x] Nodes store and sync only encrypted signing keys. A test checks that a Node's files and sync frames contain no readable private key.
- [x] Removing a Node signs nobody out. The UI says what the removed Node still has.

## Scope and evidence

Needs a security review before merging. The new host for the services needs the services secret; include this in the failover steps. 04 deleted the public-data sync in `installation_security.rs`. Replace the invariants in the IdP security document in the same change.

## Comments

### From 04

- `IdpHistory` and `ManagementHistory` have no runtime user now. Use them for this ticket or delete them. The `idp_security_sync` and `management_security_sync` actions are also unused.
- The UI does not yet say what a removed Node keeps of accounts and keys, because Nodes do not hold them. It says that the Node keeps its data.
- `idp-service` setup still registers the unused `management.device.lookup` scope.

### From 05

- Storage has no Device client any more. Setup still registers the OAuth client "Storage to Device" (`SetupRelationship::StorageManagement`), and the Device API still accepts the service scope `management.device.list`. Nothing uses either of them.
- Group data goes only from full members. A Node with a rule sends an empty group history, and the exchange of identity data can use the same check: `Data::Service` in `Group::permits`.

### From 09

A narrowed Node frees Resources only. 09 leaves the accounts and keys part of its acceptance check open, because Nodes do not hold that data before this ticket. This ticket must add, in `data-node/src/copy_release.rs`:

- A claim subject for each service database and key store. A claim names a `ReplicaResource` now. The full Node must check the new subject with the same rule as the exchange: `Data::Service` in `Group::permits`. The data is outside the rule of every Node that has a rule. `NodeGroup::permit_release` and `copies_outside_rule` must include it.
- The path from the subject to the database. Use the same evidence (`Rows` and `RowHistory` for SQL, `Heads` for KV), then `Database::exclusive_history` of `ofdb-sql` or `ofdb-kv` to compare the revision and retire the database in one step.
- A durable decision before the removal, as `LocalCopyPolicy` has for Resources, so that a restart completes the removal. The services must not create an empty database in place of the removed one.
- The service databases in the report of data outside the rule, so that the Devices page keeps its warning until they are gone.
- Two tests with real Nodes: a narrowed Node has no file with accounts or keys, and it keeps them while no full Node confirms.

### Work done

Branch `feat/sync-service-data`. The stable text is in `services/idp-service/docs/local-security.md` ("Sync between Nodes") and `services/data-node/README.md`.

- `data-node/src/account_stores.rs` opens the three stores. `account_sync.rs` compares and exchanges them, one stream for each store. The services did not change for the sync.
- The Node settles conflicts after each exchange with `Database::settle_conflicts` of `ofdb-sql`. The rule for each column belongs to the IdP and Management (`ofdb::settle`). Both Nodes make the identical change, so a settlement cannot conflict.
- The listener refuses the account stores of a joined Node until they were equal to those of another Node once. Without this, the IdP would create a second, empty Installation there.
- `copy_release.rs` claims a `LocalCopy`: a Resource or an account store. The retired marker of the engine is the durable decision.
- `Device.hasCurrentAccounts` and `data-node status ROOT` show missed changes.
- Unified keeps identity and policy in their own namespaces of `unified.redb`. Old development data must be reset.
- `idp-keys.redb` has one layout with and without a Node.
- Issuer keys have random IDs. Before, two Nodes that rotated at the same time made the same ID for two different keys.
- Deleted: `IdpHistory`, `ManagementHistory`, the two sync actions, the `ManagementSecurity` resource, both `management.device.*` scopes, the OAuth Client "Storage to Device", and the Device setting `storage_audience`.
- `NodeGroup::reconcile` and `CopyRelease::check` are split into smaller functions. The permission check still runs first and again immediately before the confirmation.

### Evidence

- Check 1, 7: `device_service/accounts.rs` with real Nodes, and the Unified join in `unified-server/src/node_runtime_tests.rs`.
- Check 2, 3: `tests/services_on_a_node.rs`. The first Node is deleted. Earlier access and refresh tokens work on the second one, and a used and a revoked refresh token stay invalid.
- Check 3, both Nodes changed while apart: `nodes_settle_changes_that_both_made_while_they_were_apart` in `device_service/accounts.rs`.
- Check 3: `idp-service/src/ofdb/concurrent_changes_tests.rs` has the changes at the same time: tokens, codes, blocked and deleted Users, passwords, names, email addresses, Clients, key records. `management-service/src/service.rs` has two first setups and a removed role. `db/sql/tests/settle_conflicts.rs` tests the merge.
- Check 4: a member with a rule asks for the accounts by hand and gets no byte. The same request from a full member works. `account_sync_tests.rs` records the frames.
- Check 5: the missed rotation in `device_service/accounts.rs`, and the Devices page in `apps/management/tests/devices.spec.ts`.
- Check 6: `account_sync_tests.rs` checks frames and received records. Frames can be compressed, so the records are the stronger evidence. `device_service/accounts.rs` checks the files.

### Trust decisions for the review

1. A full Node is trusted with every account and permission, for reading and writing. History is not signed.
2. Only the Node group decides who is full. A service certificate gives no access to sync, and a Node key gives no access to a service store.
3. The deployment secret is the only protection of the issuer key on a Node.
4. Where no safe winner exists, the result denies: two passwords, two Client secrets, two edits of the policy receipt.
5. The operator decides that the old Node is gone. Nothing prevents two active IdPs.
6. A Node reports about itself. A report is information and grants nothing.

### Attacks considered

- A limited or removed Node asks for accounts, or sends some: refused before the first frame, and again before each frame and apply.
- A rule changes during an exchange: the change ends the exchange before it is saved.
- An old database copy comes back to revive a token, a User or a key: the newer history wins.
- A stolen Node disk: no readable key and no deployment secret. Password hashes and personal data are readable.
- A Node replaces key records: the IdP fails closed.
- A User gets the email address of another User through a partition: the address then identifies nobody, unless exactly one User verified it.
- A lying limited Node claims a deletion: it can only keep what it had.

### Limits

- Two IdPs on separated Nodes can each accept one token or code once.
- Changes that did not leave a failed Node are lost, also a revocation or a role removal.
- A role that is given on one Node and removed on the other at the same time can stay.
- The same user name on two Nodes deletes the older new account.
- After two rotations at the same time, tokens of one key stop working.
- Each comparison reads the history of all three stores. No test measures it with many Users.
- A Node that accepts services and gets a rule stops with an error. It frees the stores after the next start.
- Each Node compares once each second, so a fresh change shows as missed for a short time.
- The settlement follows the exchange. For a short time both Nodes can hold the same unsettled conflict and compare as equal. The services refuse such a record.
- The first Node of a group is the one with the lowest member ID. The IDs come from the clocks of the Nodes. If the first Node had a wrong clock, it accepts services only after its first equal comparison.

### Validation

Passed on this branch, with only the affected targets:

- `cargo test -p data-node` (all targets).
- `cargo test` for `unified-server`, `idp-server`, `idp-service`, `management-service`, `management-server`, `of-model`, `device-server`, `storage-server`, `of-db`, `ofdb-kv` and `ofdb-sql`. Later test-only edits ran again alone.
- `cargo test --test services_on_a_node` and `--test owner_boundaries` (7 tests in the second one are ignored).
- Clippy with `-D warnings` for the changed crates and these two root tests, and `cargo fmt --all -- --check`.
- Management: type check, lint and `tests/devices.spec.ts`. `pnpm openapi` generated the contracts.

`pnpm check:docs` has one error: the example in `packages/net/README.md` needs the WASM build of `@ofsdk/net`, which was not built here. This branch does not change that file.

Not run, left to CI: the full Rust, browser, sync and application suites, `system_create`, CRAP and coverage.

### Security review

The exchange rule, the release of accounts, the conflict rules and the encrypted keys passed the review. The review changed this:

- A Node remembers that it received all accounts. Before, it forgot this when the failed Node was removed, and then it refused the services.
- A removed first Node stays the first Node of its group. Before, a Node that never received accounts could count as the first one and serve empty stores.
- The setup and the reset of separate services expected the Clients from before this ticket. New Installations did not become ready, and a reset failed.
