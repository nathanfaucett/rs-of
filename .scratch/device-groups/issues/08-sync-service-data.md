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

Needs a security review before merging. The new host for the services needs the services secret; include this in the failover steps. Replace the public-data sync in `installation_security.rs`, which only tests use, and the invariants in the IdP security document in the same change.

## Comments
