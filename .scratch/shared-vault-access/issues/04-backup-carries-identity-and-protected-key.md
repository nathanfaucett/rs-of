# 04: Encrypted backup carries the identity and the protected vault key

Status: ready-for-agent

**What to build:** an encrypted backup of a vault carries the exporting User's identity record and their protected key row together with the encrypted rows and the public metadata. A restore on a clean browser profile needs only the password used to make the backup: the profile adopts the identity when it has no vaults yet, creates the local database, writes the rows, and unlocks. Restore still refuses to overwrite an existing vault, and a tampered protected key row or identity record is refused without any write. Backups in the old format are refused with a clear message; no migration exists.

**Blocked by:** 02 (Vault key and protected key rows replace the account-key envelope)

- [ ] An export from an unlocked vault contains the identity record, the exporting User's protected key row, the encrypted rows, and the public metadata.
- [ ] An import on a clean profile with the export password restores the vault and unlocks it; secrets, folders, and lock settings are readable.
- [ ] A tampered protected key row or identity record is refused without any write to the profile.
- [ ] An import that would overwrite an existing vault is still refused.
- [ ] An old-format backup is refused with a clear message and no data change.
- [ ] The backup browser test suite covers the full round trip, the tamper cases, and the overwrite refusal.

## Notes

The restore UI keeps its current entry point and wording. Only the format and the key material inside it change.
