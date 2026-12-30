# 03. Move web and extension to `vault-core`

Status: ready-for-agent

Blocked by: [02](02-vault-core-and-final-format.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let web and extension Users keep all current behavior on the new core and format. Add the daily-use item features that belong in the shared model.

## Acceptance checks

- [ ] Web and extension call `vault-core` through one WASM package. The replaced TypeScript for cryptography, format, matching, and generation is deleted.
- [ ] All existing web, offline, extension, sync, and share suites pass on the new format.
- [ ] The app refuses an old development vault with a clear message and does not change it. The README explains the encrypted export path.
- [ ] The generator makes passphrases and usernames in addition to passwords.
- [ ] An item can require the master password again before it shows, copies, or fills a secret. Import and export keep the Bitwarden reprompt value.
- [ ] An item can be archived. Archived items do not appear in the default list or in autofill.
- [ ] Import accepts CSV from Chrome, Firefox, and Safari, and the 1Password export format. Each import validates the whole file before it writes.
- [ ] Lock and session expiry erase WASM key memory. A test confirms that a locked session cannot decrypt.
- [ ] The WASM size and the unlock time are recorded for ticket 25.

## Scope and non-goals

Owns the browser binding and the UI for these item features. Non-goal: a change to the SQL facade or sync.

## Current evidence

The Bitwarden importer now rejects password reprompts and archived items.
