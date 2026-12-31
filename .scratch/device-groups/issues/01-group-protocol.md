# 01: Define and test the group protocol

Status: ready-for-agent

Work status: open

Blocked by: None (can start immediately)

Spec: [One way to handle devices](../spec.md)

## What to build

One schema file and one set of validity rules for a Device Group, usable from Rust and TypeScript. A caller can add, rename, and remove a device, set its Sync Rule, and ask whether a key is trusted and what it may have.

## Acceptance checks

- [ ] Rust and TypeScript use the same schema file and pass the same shared test cases.
- [ ] Devices with the same records agree on who is trusted, whatever order they synced in.
- [ ] Removal wins over a concurrent rename or rule change. Removing a device does not affect devices it added.
- [ ] An exchange that changes a public key or deletes a removal is rejected and changes nothing.
- [ ] A removed device can return only with a new ID.

## Scope and evidence

Build on SQL history, its record rules, and staged validation. Do not add a sync mechanism. No transport, pairing, or UI.

## Comments
