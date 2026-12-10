# 13: Add optional Service Node ChainTrust backup and restore

**What to build:** Let a User explicitly back up and restore their own ChainTrust through existing authenticated Storage access while keeping direct admission local and independent of the Service Node.

**Blocked by:** 01 — Extract the Password Manager synchronization coordinator; 04 — Persist ChainTrust and synchronize native Peers over Iroh.

**Status:** ready-for-agent

- [ ] Service Node backup is disabled by default and requires explicit User sign-in, consent, and an available Storage session.
- [ ] A backup contains one client's own Chain UUID, Endpoint public identity, independent ACL, and authenticated revision, never an aggregated Chain ACL.
- [ ] Endpoint private keys, vault master passwords, Account Encryption Keys, decrypted private keys, and plaintext vault records are excluded from backup payloads.
- [ ] Backups use authenticated encryption and authenticated revisions, and unauthorized modification is detected before local trust state changes.
- [ ] Restore applies only the restoring client's own state and never merges ACL backups from different clients or selects a newest server timestamp as authority.
- [ ] Available replay checks reject obsolete backups, while documentation states that a Service Node can withhold newer state.
- [ ] Restoring with a new Endpoint key requires fresh approval from every desired Peer before direct synchronization resumes.
- [ ] Direct sessions and local ACL decisions continue when Storage is offline, and backup failure never becomes direct-sync failure or triggers fallback.
- [ ] Acceptance covers opt-in backup, restart, independent restore, tampering, replay where detectable, withheld updates, and new-key reapproval.
