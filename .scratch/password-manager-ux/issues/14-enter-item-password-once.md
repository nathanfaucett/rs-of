# 14: Enter an item password once

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User creates or changes a login with one password field and checks it with Show.

## Acceptance checks

- [ ] The editor has no confirmation field for an item password.
- [ ] Generate fills the field and shows the value.
- [ ] A changed password still goes to the history.
- [ ] Master password and export password fields still need confirmation.

## Scope and evidence

Delete the confirmation state and its save check. Do not only hide the field.

## Comments
