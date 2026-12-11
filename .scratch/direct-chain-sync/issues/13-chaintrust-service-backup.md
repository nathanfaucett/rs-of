# 13: Add optional Service Node ChainTrust backup and restore

**What to build:** Let a User explicitly back up and restore their own ChainTrust through existing authenticated Storage access while keeping direct admission local and independent of the Service Node.

**Blocked by:** 01 — Extract the Password Manager synchronization coordinator; 04 — Persist ChainTrust and synchronize native Peers over Iroh.

**Status:** ready-for-agent

**Work status:** resolved

- [x] Service Node backup is disabled by default and requires explicit User sign-in, consent, and an available Storage session.
- [x] A backup contains one client's own Chain UUID, Endpoint public identity, independent ACL, and authenticated revision, never an aggregated Chain ACL.
- [x] Endpoint private keys, vault master passwords, Account Encryption Keys, decrypted private keys, and plaintext vault records are excluded from backup payloads.
- [x] Backups use authenticated encryption and authenticated revisions, and unauthorized modification is detected before local trust state changes.
- [x] Restore applies only the restoring client's own state and never merges ACL backups from different clients or selects a newest server timestamp as authority.
- [x] Available replay checks reject obsolete backups, while documentation states that a Service Node can withhold newer state.
- [x] Restoring with a new Endpoint key requires fresh approval from every desired Peer before direct synchronization resumes.
- [x] Direct sessions and local ACL decisions continue when Storage is offline, and backup failure never becomes direct-sync failure or triggers fallback.
- [x] Acceptance covers opt-in backup, restart, independent restore, tampering, replay where detectable, withheld updates, and new-key reapproval.

## Evidence and limits

- Native tests cover the sealed field allowlist, restart with a retained checkpoint, tampering and client substitution, detectable replay, withholding without a current floor, and real loopback Iroh SQL denial until the restored key is approved. No Service Node runs in those tests.
- Application SDK contract tests cover explicit consent and sign-in, opaque upload and download, offline failure, and retirement on account change. The real Storage SQL route verifies write, replacement, read, and cross-User denial with a test IdP identity fixture.
- The Password Manager uses 08's origin-local protected trust. Its signed-in recovery UI keeps only a public receipt outside Storage. The user supplies a separate recovery phrase. This preserves the local browser trust format and introduces a browser-only backup envelope.
- Local native trust is v2 with no migration. Backup starts at v1; existing direct wire protocols and Storage HTTP contracts are unchanged.

### Browser acceptance

- Chromium against fresh unified Node, real IdP and Storage, and real rendezvous: signed-out gating, explicit consent, upload, missing revision and wrong Endpoint receipt rejection, clean-profile restore, reload, denial before reapproval, and successful direct exchange after the other Peer approves the new key. The integrated IdP fix at `83800d1d` was present.
- Chromium contract tests verify exact-revision replay rejection and cryptographic binding, plus retained browser ACL, cancellation before restore, no overwrite, and fresh Endpoint on actual WASM/IndexedDB. Native tests demonstrate the withholding limit without a retained floor. A browser Service Node can withhold the selected revision; retaining an older receipt still allows the user to select it.
- Browser acceptance uses Chromium and host-local ICE. Other browsers, extensions, WAN, and relay behavior were not qualified here.
- The separate encrypted-vault-history Chromium regression reached sign-in but failed while polling Storage SQL for the first vault upload (HTTP 400). A run on the integration basis timed out, so this is not classified as pre-existing here. No vault-history acceptance is claimed by this check.

## Comments

Review-fix `1f83f75b`: `real-node-final.log` records a passing Chromium
consent/upload/restore and new-key reapproval test against a real Node.
`da82fd0a` and `real-storage-final.log` supersede the separate encrypted-
history regression failure above with a passing run. Backup-only sign-in does
not attach the vault. The receipt selects one browser revision and is not a
native checkpoint or a vault backup.
