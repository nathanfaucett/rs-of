# 05: Compose Device history and retire cross-context persistence access

**What to build:** Installation security synchronizes Device records through a Device-owned adapter and composes the complete Device security context through IdP, Management, and Device capabilities. The legacy raw-database security protocol is deleted.

**Blocked by:** 03 — Compose IdP history through an owner adapter; 04 — Move Management policy history behind its owner adapter.

**Status:** ready-for-agent

**Work status:** blocked on process qualification

**Scope:** Add the Device public-history adapter and approval port, compose combined Management and Device histories, remove remaining cross-context database handles and the superseded protocol, and update process composition and tests.

**Non-goals:** Do not change Device approval, revocation, Resource Selection, Resource Grants, or the security synchronization wire protocol. Do not claim complete offline convergence or immediate global revocation.

**Current evidence or qualification limits:** Device owns public history and endpoint admission. Local Iroh peer tests exercise the owner adapters, version 1 history exchange, and denial after learned restriction or revocation. The unified-server runtime does not register this protocol; its current callers are test fixtures. Persisted formats and wire framing are unchanged. Browser, native deployment, WAN, complete revocation, and offline convergence are not qualified.

- [x] Device owns its public Device projection and history validation behind its adapter.
- [x] Installation security composes combined Management and Device histories without raw cross-context database handles.
- [x] Endpoint approval and learned revocation are checked through a narrow Device port at the existing admission points.
- [x] The legacy cross-context security protocol and obsolete dependencies are deleted with no compatibility implementation.
- [x] Public history and denial behavior remain compatible at the current wire seam.
- [x] Focused security suites pass at the in-process Installation security seam; existing Unified composition process tests pass.
- [ ] Production startup registers Installation security and an owner-process test exercises exchange and denial through that registration.

## Comments

- Passed focused Device and Unified library tests, Device history and contract tests, Unified CLI setup process tests, and strict Clippy for both crates. Local peer tests qualify the protocol composition in-process, not production startup.
- The duplicate `Ipv4Addr` import is fixed. `cargo test --locked -p unified-server --features test-fixtures --test composition -- --test-threads=1` passed all 9 tests. This suite does not exercise production registration of Installation security.
- Startup did not register the protocol before the owner-adapter refactor either. The refactor preserves behavior; new runtime wiring is separate qualification work. It must preserve Device binding, approval, revocation, and cancellation, and demonstrate them through the production startup path.
