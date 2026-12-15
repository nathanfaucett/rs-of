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
