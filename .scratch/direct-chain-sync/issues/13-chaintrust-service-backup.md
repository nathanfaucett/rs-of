# 13: Add optional Service Node ChainTrust backup and restore

**What to build:** Let a User explicitly back up and restore their own ChainTrust through existing authenticated Storage access while keeping direct admission local and independent of the Service Node.

**Blocked by:** 01 — Extract the Password Manager synchronization coordinator; 04 — Persist ChainTrust and synchronize native Peers over Iroh.

**Status:** ready-for-agent

- [x] Service Node backup is disabled by default and requires explicit User sign-in, consent, and an available Storage session.
- [x] A backup contains one client's own Chain UUID, Endpoint public identity, independent ACL, and authenticated revision, never an aggregated Chain ACL.
- [x] Endpoint private keys, vault master passwords, Account Encryption Keys, decrypted private keys, and plaintext vault records are excluded from backup payloads.
- [x] Backups use authenticated encryption and authenticated revisions, and unauthorized modification is detected before local trust state changes.
- [x] Restore applies only the restoring client's own state and never merges ACL backups from different clients or selects a newest server timestamp as authority.
- [x] Available replay checks reject obsolete backups, while documentation states that a Service Node can withhold newer state.
- [x] Restoring with a new Endpoint key requires fresh approval from every desired Peer before direct synchronization resumes.
- [x] Direct sessions and local ACL decisions continue when Storage is offline, and backup failure never becomes direct-sync failure or triggers fallback.
- [ ] Acceptance covers opt-in backup, restart, independent restore, tampering, replay where detectable, withheld updates, and new-key reapproval.

## Evidence and limits

- Native tests cover the sealed field allowlist, restart with a retained checkpoint, tampering and client substitution, detectable replay, withholding without a current floor, and real loopback Iroh SQL denial until the restored key is approved. No Service Node runs in those tests.
- Application SDK contract tests cover explicit consent and sign-in, opaque upload and download, offline failure, and retirement on account change. The real Storage SQL route verifies write, replacement, read, and cross-User denial with a test IdP identity fixture.
- Password Manager UI and browser ChainTrust binding are deferred to 08. Real-backend Chromium acceptance was not run; 01 records the pre-existing IdP keyring panic. The combined acceptance item remains open.
- Local native trust is v2 with no migration. Backup starts at v1; existing direct wire protocols and Storage HTTP contracts are unchanged.

### Acceptance follow-up

- The Storage SQL owner-route test passed for opaque backup write, replacement, read, and cross-User denial using the existing IdP fixture. The Application SDK suite passed separately. Issue 01's Chromium scenario does not exercise ChainTrust backup. Combined ChainTrust acceptance remains open.
