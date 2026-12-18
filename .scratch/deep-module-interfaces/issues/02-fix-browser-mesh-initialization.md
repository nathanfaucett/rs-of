# 02: Fix browser mesh initialization

**What to build:** A browser caller can construct an Endpoint, await readiness, and immediately use its mesh interface. Mesh operations use the initialized server, and close and failed initialization have explicit behavior.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** open

**Scope:** Correct Endpoint and Mesh initialization, preserve the public asynchronous readiness model where practical, and add a public-interface regression using real browser WASM.

**Non-goals:** Do not change the native networking interface, pairing protocol, mesh protocol, relay policy, or WAN support claims.

**Current evidence or qualification limits:** Static source review shows Mesh captures the server before asynchronous initialization assigns it. The package is private and has no known in-repo consumers. The defect was not runtime-reproduced during review.

- [ ] The documented construct-await-ready mesh flow works through the public Endpoint interface.
- [ ] Mesh listener registration and a mesh operation use the initialized server rather than an earlier undefined value.
- [ ] Close and failed initialization cannot leave an apparently ready usable Mesh.
- [ ] A real browser WASM regression test covers construction and close without claiming WAN qualification.
- [ ] The networking package passes its build, lint, type check, and new regression test.
