# 03 — Document Rust components through real callers

Status: ready-for-agent
Work status: open

**Blocked by** None

**What to build** — Developers can run a useful example or consumer test from every Rust component README.

Follow the [M1 specification](../spec.md) for scope, exclusions and verification. Keep product behavior unchanged.

## Current evidence and limits

The inventory found gaps across database engines, service owners and native hosts. The Tauri fetch plugin has only a title. Recheck against the implementation checkout.

## Acceptance checks

- [ ] Inventory all Cargo manifests across database, filesystem, networking, services and app hosts. Add missing guides and revise existing ones, including CLI tools, WASM crates and fixtures.
- [ ] Show public facade use, required features and target constraints. Show an actual integration and test for each internal crate. Keep authorization in the service layer.
- [ ] Run doctests, CLI examples and focused consumer checks under the stated features. Verify service instructions with real processes. Record platform gaps per crate.
- [ ] Complete the specification’s example and API checks for this scope. Record results and remaining limits.

## Comments
