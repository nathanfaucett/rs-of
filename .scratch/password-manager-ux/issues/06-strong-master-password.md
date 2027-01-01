# 06: Require a strong master password

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A new User gets feedback on a weak master password and can generate a passphrase that is possible to remember. The same rule applies to a password change.

## Acceptance checks

- [x] Setup and password change refuse fewer than 12 characters or a weak result, and explain how to improve it.
- [x] The check runs locally and works offline.
- [x] Generate gives six words and shows them. The User must still save them.
- [x] An existing shorter password unlocks the app and can be replaced.
- [x] The web app and extension apply the same rule.

## Scope and evidence

The app accepted `password`. Reuse an established strength library and the SDK word list. Check bundle size and offline loading.

## Comments

- The rule is in the vault session, so the web page and the extension worker use the same check. It needs 12 characters and the top `@zxcvbn-ts` score (4 of 4). The page shows the reason and the suggestion on the field.
- **Generate passphrase** fills only the first field and shows the words. The User must enter them again to confirm.
- The strength library loads on demand: 1.68 MB, 0.86 MB gzip. The service worker caches it, so setup works offline. The extension has it in the popup and in the worker, which is now 2.48 MB.
- The shared `Input` and `Textarea` ignored a value that the app wrote after the User typed. Fixed in `packages/ui`, with a regression test.
- Passed: Password Manager lint, check, unit, offline and extension suites; UI lint, check and test; Logger lint, check, unit, offline and history suites. Another worktree held port 4173, so the offline suites ran on port 4273.
- Not run: `test:sync`, `test:share`, `test:devices`, and native builds. The change form was not tested in the extension popup.
- Limit: a profile can no longer change its master password to match an account that still has a weak one. Use a clean browser profile, or change the account password first.
