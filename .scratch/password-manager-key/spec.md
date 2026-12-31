# One Password Manager icon and a portable vault key

Status: ready-for-agent

Work status: open

Milestone: [Additional resource and client support](../../docs/goal.md#m4--additional-resource-and-client-support)

## Problem

**Icon.** The app shows three different marks. The favicon and web icon are a lock. The setup page and sidebar brand show a safe. The extension's toolbar icon is an ID card.

**Key.** The master password opens a key, but the User cannot take that key to another browser. Setting the same password in a second browser does not help: setup creates a random salt and a new random key pair, so vaults from the first browser do not open. If the browser loses its site data, the key is gone.

## How the key works today

1. The master password and a stored random salt derive a wrapping key (PBKDF2).
2. The wrapping key decrypts the private key in the User identity record.
3. The private key opens each protected vault key, which opens the items.

The identity record already holds the private key in encrypted form. Exporting that record is enough. See [`user-identity.ts`](../../apps/password-manager/src/lib/user-identity.ts).

## Solution

- Use one lock everywhere the app identifies itself.
- Export the local identity record as a **key file**. Import it during first-run setup. The file is useless without the master password.

A key file restores the key, not the items. Items still arrive through device sync, Storage, or a [Bitwarden import](../../apps/password-manager/README.md#bitwarden-transfer). The UI must say so.

## Decisions

- **Encrypted file only.** No raw key, recovery phrase, or password hint. Anyone with the file can guess passwords offline, so the export screen warns the User to keep it private.
- **Local identity only.** Signing in already restores an account identity. Importing an old copy of that synced record could conflict with a newer password change.
- **Import only when no identity exists.** Replacing an identity would lock out its vaults.
- **Password changes keep the key pair.** An older key file still works with the password it was exported under. The UI must say this, because changing the password does not revoke an exported file.
- **No migration or format versions.** The file carries a format name. Import refuses anything else.

## Out of scope

Replacing or merging identities, account identity export, a full vault backup format, and password reset.

## Work

1. [Use one lock icon](issues/01-one-lock-icon.md)
2. [Export and import the vault key](issues/02-export-import-key.md)

The tickets are independent.
