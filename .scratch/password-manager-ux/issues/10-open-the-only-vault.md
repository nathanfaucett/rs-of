# 10: Open the only vault after unlock

Status: ready-for-agent

Work status: open

Blocked by: 02

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User with one vault goes from the master password directly to the items or to the page they asked for.

## Acceptance checks

- [ ] Unlock opens the vault when exactly one vault is available.
- [ ] Two or more vaults still show the list.
- [ ] Account restore, a password conflict, and a waiting invite still show their information.
- [ ] Switch vault still lists vaults and creates new ones.
- [ ] The web app and extension have the same behavior.

## Scope and evidence

While account restore runs, more vaults can appear. Do not open a vault until the list is final.

## Comments
