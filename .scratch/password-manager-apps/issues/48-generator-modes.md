# 48. Generate passphrases and usernames

Status: ready-for-agent

Blocked by: [02](02-match-and-generate-in-rust.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User generates a passphrase or username as well as a password.

## Acceptance checks

- [ ] The passphrase has word count, separator, capital, and number options and uses a licensed word list.
- [ ] The username has random-word and plus-address modes.
- [ ] Draws are uniform. The UI shows an estimated strength.
- [ ] The generator page and item editor use the modes. The extension keeps its password fill setting.

## Scope and non-goals

Non-goal: email alias services.

## Current evidence

The generator makes random passwords only.
