# 03 — Document Rust components through real callers

Status: ready-for-agent
Work status: resolved

**Blocked by** None

**What to build** — Developers can run a useful example or consumer test from every Rust component README.

Follow the [M1 specification](../spec.md) for scope, exclusions and verification. Keep product behavior unchanged.

## Current evidence and limits

The inventory found gaps across database engines, service owners and native hosts. The Tauri fetch plugin has only a title. Recheck against the implementation checkout.

## Acceptance checks

- [x] Inventory all Cargo manifests across database, filesystem, networking, services and app hosts. Add missing guides and revise existing ones, including CLI tools, WASM crates and fixtures.
- [x] Show public facade use, required features and target constraints. Show an actual integration and test for each internal crate. Keep authorization in the service layer.
- [x] Run doctests, CLI examples and focused consumer checks under the stated features. Verify service instructions with real processes. Record platform gaps per crate.
- [x] Complete the specification’s example and API checks for this scope. Record results and remaining limits.

## Comments

### Rust README implementation

- Inventoried 65 tracked Cargo manifests. The root package, subsystem indexes, and root README belong to ticket 02. Updated all 64 component READMEs and the shared database test fixture guide. The inventory includes four native app manifests and both separate database WASM workspaces.
- First checks use repository commands and actual consumers where available. The SQL test helper has no registered behavior tests. The Tauri fetch plugin has guest bindings and no app registration in this checkout.
- Linux x86-64 with the repository stable Rust toolchain. The two AutoFill provider tests and the one iOS Rust boundary test passed. These tests do not exercise a mobile operating system.
- KV and SQL WASM cargo checks passed with the `sync` feature on `wasm32-unknown-unknown`. Independent File System and Iroh WASM cargo checks also passed. A combined File System and Iroh check failed in the IndexedDB range filter. A cargo check does not exercise the browser or generate package bindings.
- The Password Manager native host passed the Linux cargo check. Window startup, Android, and the iOS extension remain unqualified by these checks.
- A real signaling process on loopback accepted two WebSocket peers, reported the roster, and delivered an addressed message.
- The native filesystem example wrote and read content in a temporary directory and exited successfully. All four WASM packages generated browser bindings with their documented pnpm commands.
- Six Chromium KV binding tests passed with the ESM package. Tests covered rejected writes, IndexedDB commits across tabs and workers, and concurrent reads.
- Three Chromium schema initialization tests passed on an alternate loopback port because the default port was in use.
- Four Chromium Iroh endpoint tests passed. They cover local message delivery, initialization, and close behavior.
- Both in-memory CLI examples produced the documented JSON. The SQL and KV facade examples also passed. These checks used reduced dependency build optimization.
- The three SQL CLI integration tests passed, including loopback TLS with the fixture CA. The focused local KV CLI test passed.
- The broader KV CLI suite passed four tests and failed two TLS tests. The tests resolve the CA and client paths through ../../test-fixtures from db/kv-client-cli. The tracked fixtures are in db/test-fixtures. The README uses the passing local CLI test. Runtime and test sources are outside this ticket.
- A focused native Cargo run passed 255 tests across 11 crates, including the File System public API check, the Iroh direct stream, and real signaling processes. Cargo completed the doctest phase for those crates. It found no doctests.
- The Management desktop check stops at Cargo workspace discovery. Its manifest inherits workspace settings, but the root omits the package from its members.
- The staged whitespace check and relative link path check passed. Workspace metadata confirms package, test target, example, and feature names for the first checks.
- The Unified composition and remaining Cargo commands were still compiling or waiting for the build lock when stopped. Their acceptance stays open.
- Per-document command coverage and logs are in `.tmp/documentation-rust/` in the implementation worktree. Remaining examples, browser behavior, service deployment and platform qualification stay open.

### Final results

- Ran the documented Rust commands, including the ignored FUSE mount tests, the Redis CLI test, ten PostgreSQL tests against PostgreSQL 17, four libSQL tests against sqld, and the signaling server with and without credentials. All pass.
- The PostgreSQL wire example queried a table that did not exist. It now creates one.
- `tests/system/unified-join.mjs --transfer` expected a 1.6 MB KV value to stay pending. KV sync now streams it, so the scenario expects it to synchronize.
- Limits: iOS and macOS were not checked. CI does not check the two Rust examples in guides.
- Two documented commands passed but ran no tests. The database command now enables the features it needs. The FUSE guide cited a Storage mount test that was removed on 2026-12-06; the command and its results are gone, and the guide states the gap.
