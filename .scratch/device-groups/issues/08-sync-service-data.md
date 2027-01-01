# 08: Sync accounts and keys

Status: ready-for-agent

Work status: open

Blocked by: 05, 06, and 07

Spec: [One way to handle devices](../spec.md)

## What to build

An operator can move the services to another Node after a failure. Users keep their accounts, passwords, and logins.

## Acceptance checks

- [ ] A Node without a rule receives the identity, Management, and keys databases. The services contain no sync code.
- [ ] With Node A stopped and the services pointed to Node B, a User signs in, and tokens issued before the move still work.
- [ ] Revoking one refresh token leaves the User's other logins alone. A used or revoked record never becomes valid again through sync.
- [ ] A Node with a rule never receives accounts or keys. A test checks its files and the frames sent to it.
- [ ] Before the services move to a Node, the operator can see whether it has missed recent changes, such as a key rotation.
- [ ] Nodes store and sync only encrypted signing keys. A test checks that a Node's files and sync frames contain no readable private key.
- [ ] Removing a Node signs nobody out. The UI says what the removed Node still has.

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
