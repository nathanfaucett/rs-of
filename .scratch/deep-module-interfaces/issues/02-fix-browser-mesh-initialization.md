# 02: Fix browser mesh initialization

**What to build:** A browser caller can construct an Endpoint, await readiness, and immediately use its mesh interface. Mesh operations use the initialized server, and close and failed initialization have explicit behavior.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** resolved

**Scope:** Correct Endpoint and Mesh initialization, preserve the public asynchronous readiness model where practical, and add a public-interface regression using real browser WASM.

**Non-goals:** Do not change the native networking interface, pairing protocol, mesh protocol, relay policy, or WAN support claims.

**Current evidence or qualification limits:** Local Chromium WASM coverage exercises readiness, listener registration, self-delivery, shutdown, and failed setup. It does not qualify native networking, WAN, multi-Device synchronization, or owner processes. This advances [M4](../../../docs/goal.md#m4--additional-resource-and-client-support).

- [x] The documented construct-await-ready mesh flow works through the public Endpoint interface.
- [x] Mesh listener registration and a mesh operation use the initialized server rather than an earlier undefined value.
- [x] Close and failed initialization cannot leave an apparently ready usable Mesh.
- [x] A real browser WASM regression test covers construction and close without claiming WAN qualification.
- [x] The networking package passes its build, lint, type check, and new regression test.
