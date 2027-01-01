# 21: Use plain words in messages

Status: ready-for-agent

Work status: open

Blocked by: 15, 16, 17, 18, 19

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User can read every setting, status, and error without internal terms, and each error gives a next step.

## Acceptance checks

- [ ] User-facing text in Password Manager has no Room, Storage, Node, Resource, User subject, or identity key.
- [ ] A wrong master password says so and asks the User to try again. If damage is possible, a second sentence covers it.
- [ ] The same thing has the same name in the web app, popup, README, and shared settings.
- [ ] Browser tests use the new text.

## Scope and evidence

Do this last so that the other tickets settle the layout. Pairing text belongs to device-groups; agree on the words with that work. Domain terms stay in code.

## Comments
