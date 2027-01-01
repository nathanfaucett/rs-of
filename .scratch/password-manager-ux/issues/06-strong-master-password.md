# 06: Require a strong master password

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A new User gets feedback on a weak master password and can generate a passphrase that is possible to remember. The same rule applies to a password change.

## Acceptance checks

- [ ] Setup and password change refuse fewer than 12 characters or a weak result, and explain how to improve it.
- [ ] The check runs locally and works offline.
- [ ] Generate gives six words and shows them. The User must still save them.
- [ ] An existing shorter password unlocks the app and can be replaced.
- [ ] The web app and extension apply the same rule.

## Scope and evidence

The app accepted `password`. Reuse an established strength library and the SDK word list. Check bundle size and offline loading.

## Comments
