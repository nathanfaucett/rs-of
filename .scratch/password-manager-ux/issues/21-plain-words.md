# 21: Use plain words in messages

Status: ready-for-agent

Work status: open

Blocked by: 15, 16, 17, 18, 19

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User can read every setting, status, and error without internal terms, and each error gives a next step.

## Acceptance checks

- [ ] User-facing text in Password Manager has no Room, Storage, Node, Resource, User subject, or identity key.
- [x] A wrong master password says so and asks the User to try again. If damage is possible, a second sentence covers it.
- [ ] The same thing has the same name in the web app, popup, README, and shared settings.
- [x] Browser tests use the new text.

## Scope and evidence

Do this last so that the other tickets settle the layout. Pairing text belongs to device-groups; agree on the words with that work. Domain terms stay in code.

## Comments

Names: Sync and devices, Sync Server (short: server), Sync Server URL, account, sharing ID, invite, Device sync, Server sync, Password generator. `src/lib/shared/messages.ts` turns server and sync errors into User text. SDK and storage client error classes stay the contract.

Open, for the device-groups work: the first and third checks stay open because of the pairing text. The shared device settings still say Room, signaling server, sync chain, invitation, and "Direct sync complete". The app's pairing notice still says "Room vault" and "Existing Storage sync stays active". Logger's own text still says Node.

Passed with the integration branch merged: lint, type check, unit tests, and the offline, extension, share, and sync suites; Logger devices and sync; SDK browser tests. Passed before the merge only: extension sync, native vault, Logger offline. Devices suite: 14 passed, 1 failed. "one invitation needs one local approval and survives reopening" does not find "Device is blocked here". It also fails 4 of 4 times on the integration branch `a06d7e555` without this change.
