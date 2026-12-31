# 01: Define and test the group protocol

Status: ready-for-agent

Work status: resolved

Blocked by: None (can start immediately)

Spec: [One way to handle devices](../spec.md)

## What to build

One schema file and one set of validity rules for a Device Group, usable from Rust and TypeScript. A caller can add, rename, and remove a device, set its Sync Rule, and ask whether a key is trusted and what it may have.

## Acceptance checks

- [x] Rust and TypeScript use the same schema file and pass the same shared test cases.
- [x] Devices with the same records agree on who is trusted, whatever order they synced in.
- [x] Removal wins over a concurrent rename or rule change. Removing a device does not affect devices it added.
- [x] An exchange that changes a public key or deletes a removal is rejected and changes nothing.
- [x] A removed device can return only with a new ID.

## Scope and evidence

Build on SQL history, its record rules, and staged validation. Do not add a sync mechanism. No transport, pairing, or UI.

## Comments

The SDK and Rust consume the same JSON schema, history policy and fixtures. The SDK SQL history test checks both merge directions, a concurrent rename, a deleted removal and a changed key. The removal row has a constant marker because the SQL history policy requires a nonempty envelope.

The three focused Rust tests passed with the device-group feature alone. The SDK shared cases and SQL history tests passed with the generated SQL WebAssembly module. Both owners reject missing removals before publishing a candidate. Transport integration and enforcement by a running Node are separate tickets.

The merge with the SQL migration work moved the schema into `migrations` in the same JSON file. Both languages run it with the SQL migration runner, and the history policy lists `_ofdb_migrations`. A group database from an earlier build has no migration history and needs a reset.
