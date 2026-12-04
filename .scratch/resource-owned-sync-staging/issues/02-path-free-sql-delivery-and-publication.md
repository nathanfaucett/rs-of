# 02: Path-free SQL delivery and publication

**What to build:** Every high-level native SQL synchronization operation selects staging through the opened `Database`. WebSocket delivery and publication use the same owner-managed boundary, Storage's global staging directory disappears, and Password Manager continues named encrypted synchronization.

**Blocked by:** 01: Path-free native SQL history exchange.

**Status:** ready-for-agent

- [ ] Read-only history delivery, revisioned pull, first-upload receive, and compare publication no longer accept caller-selected staging directories. All Storage and Device synchronization adapters stop constructing or forwarding Resource staging paths.
- [ ] The global staging-directory construction, runtime fields and parameters, and first-run recognition are deleted. The affected workflows create no shared staging directory and have no alternate legacy path.
- [ ] First upload still requires an unused exact destination. Compare publication still checks the original destination, expected remote revision, candidate revision, operation identity, and current authorization before commit.
- [ ] Lost receipts, duplicate operations, destination changes, cancellation, and uncertain-publication resolution retain their current durable outcomes. A staging relocation neither replays nor cancels an accepted write implicitly.
- [ ] Browser SQL keeps bounded memory staging. No staging or Replica path appears in HTTP, generated clients, SDK state, catalog metadata, or synchronization messages.
- [ ] The real-backend Password Manager flow passes offline creation and editing, named first upload, later ciphertext updates, reconnect, restart, and restore and unlock in a fresh browser. Storage receives ciphertext, and the Application supplies no server path.
- [ ] Focused SQL owner and WebSocket runtime tests cover delivery, publication, recovery, cancellation, and different Device roots. Run the affected real-backend browser checks and record any qualification limit.
- [ ] No migration, compatibility overload, persisted-format version, sync-wire version, alias, fallback, legacy warning, or old-directory cleanup logic is added.

Advances M2: Single-Node encrypted synchronization.
