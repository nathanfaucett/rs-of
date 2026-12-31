# 02. Export and import the vault key

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [One icon and a portable vault key](../spec.md)

## Outcome

A User exports their key from one browser, imports it in a clean one, and unlocks the same vaults with the same master password once the vault data arrives.

## Scope

**Export**, in Settings while unlocked:

- Ask for the master password and confirm that it opens the record before writing the file.
- Save a JSON file with a format name and the local `UserIdentityRecord`. Decrypt nothing into the file.
- Say that the file needs the current master password, contains no items, and stays valid with that password after a later password change.
- If the profile has only an account identity, explain that signing in restores it.

**Import**, on the first-run setup page beside **Create master password**:

- Choose a file and enter its master password.
- Validate the record, confirm that the password opens it, then write it and unlock.
- Refuse if any identity exists in the profile. Leave existing data unchanged.
- After import with no vaults, explain how to bring items in.

Reuse `validateRecord`, `writeUserIdentity`, and the profile lock. Support the web app and the extension. In the extension, the background worker does the write through its existing message protocol.

Update the Password Manager README and add **key file** to its glossary.

## Acceptance

- [ ] Two clean Chromium profiles: create a vault in A, export, import in B, sync the vault, and open it in B with the original password.
- [ ] The file contains no master password, derived key, unencrypted private key, vault name, or item data.
- [ ] A wrong password, damaged file, unknown format, or changed public key fails with a clear message and writes nothing.
- [ ] A subject other than the local identity is refused.
- [ ] Import is refused when a local or account identity exists, including one created in another tab during import.
- [ ] A file exported before a password change opens with the old password only.
- [ ] An imported key works in the extension. If the extension then signs in, identity sync either converges or stops without overwriting a newer record.
- [ ] Export and import work offline.

## Current evidence

Device sync already sends this encrypted record to a new device ([`application.svelte.ts`](../../../apps/password-manager/src/lib/auth/application.svelte.ts), `syncDirectVault`), but only if that device has no identity yet. There is no file export. Existing export covers items only.
