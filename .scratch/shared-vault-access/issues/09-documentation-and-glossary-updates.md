# 09: Documentation and glossary updates

Status: ready-for-agent

**What to build:** the password-manager documentation describes the shipped behavior. The README's vault-format section describes the new key hierarchy, the protected key row, and the identity record, and removes every claim about the account-key envelope, the authentication proof, and the per-vault keypair. The synchronization section describes per-database attachments, per-database Room binding, and the member join and revocation behavior. The reset script section matches the per-vault database layout. The application bootstrap description states that an owned vault attaches by creation key and a shared vault attaches by Resource ID. The glossary additions for this context — User identity keypair, protected vault key, and invite state — go into the application vocabulary, and the shared-glossary additions stay in the shared Storage Resource plan's documentation ticket so the two plans do not write the same terms twice.

**Blocked by:** 08 (Real-backend two-actor share acceptance)

- [ ] The README vault-format section describes the identity record, the vault key, the protected key row, and the unlock chain, with the old envelope claims removed.
- [ ] The README synchronization section describes per-database attachments, per-database Room binding, join, and revocation.
- [ ] The README reset section matches the per-vault database layout.
- [ ] The bootstrap guidance states the attach modes: creation key for an owned vault, Resource ID for a shared vault.
- [ ] The password-manager vocabulary gains User identity keypair, protected vault key, and invite state, limited to domain definitions.
- [ ] No stable document links to scratch or temporary directories, and no hand-maintained status table is added.

## Blocker resolved (2026-12-15)

The Storage Resource grant contract change is on the `shared-vault-access` integration branch.
The contract carries the four grant states (`pending`, `keyed`, `ready`, `claimed`) and a member
`publicKey` field, with separate member-key and wrapped-key routes: the owner creates a pending
grant, the member submits its public key, the owner wraps the vault key, and the member claims.

## Qualification limits

The README and glossary describe the implemented key hierarchy, per-database Storage attachments, startup binding modes, and local reset. They distinguish the current profile-level Room behavior from the per-database Room target. Full sharing qualification still depends on ticket 08.
