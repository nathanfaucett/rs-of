# 14: Complete multi-peer security behavior and support documentation

**What to build:** Close the direct Chain feature with explicit multi-peer semantics, final security checks, current domain documentation, and qualification records that distinguish implemented behavior from tested support.

**Blocked by:** 08 — Add direct encrypted-vault sync to Password Manager; 11 — Qualify browser KV direct sync; 12 — Qualify browser filesystem direct sync; 13 — Add optional Service Node ChainTrust backup and restore.

**Status:** ready-for-agent

- [x] Tests demonstrate that independent ACLs can authorize A–B and B–C while denying a direct A–C session.
- [x] Tests demonstrate that A's CRDT history can nevertheless reach C through B when all three share the same Chain and data stores.
- [x] Separate Chain UUIDs prevent that indirect data path, and documentation tells Users when separate Chains are required.
- [x] One-sided revocation, stale offline ACLs, existing connections, and later learned denial have explicit behavior without global-revocation or remote-erasure claims.
- [x] Final threat review covers malicious rendezvous, malicious relays, replay, key substitution, compromised approved Peers, browser key storage, rollback, metadata exposure, and indirect dissemination.
- [ ] Logs and public errors are checked for private keys, signatures, tokens, vault secrets, plaintext, ciphertext payloads, and detailed remote ACL failures.
- [x] Proposed Chain and ChainTrust vocabulary is reconciled with current Installation, Device, Endpoint, Resource, Replica, and Selection definitions without silently changing current behavior.
- [x] Password Manager documentation explicitly replaces its former prohibition with the accepted single-coordinator direct/Storage model and records that no automatic fallback or catalog bridge exists.
- [x] Current support names the selected browser transport, tested browsers, native platforms, relay paths, filesystem content behavior, and backup limits; unrun platforms remain unqualified.
- [x] Milestone documentation states that direct Chain evidence does not by itself complete the existing Installation-based M3 workflow.
- [ ] Final focused, package, real-browser, native process, and required filesystem checks are run, with every failure and qualification limit recorded.
- [ ] Obsolete experimental direct-sync code and documentation are removed rather than retained as parallel legacy guidance.

## Comments

Independent groundwork uses public Chain SDK sessions over a controlled channel
and checks the resulting SQL rows. It covers pairwise denial, onward history,
separate Chains with separate local stores, and later denial after one-sided
revocation. The SDK contract describes existing-session behavior. This does not
qualify a transport, platform, or product workflow. Final qualification remains pending.

### Integrated defensive review (`baf9f0cf`)

- **Rendezvous and relay trust:** Rendezvous provides setup hints, not approval.
  It can withhold presence or signaling. It sees Chain and public Endpoint IDs,
  IPs, timing, signed request bodies, and advertised addresses or SDP (including
  short-lived ICE credentials). Iroh and TURN relays can disrupt delivery and
  observe routing metadata, timing and size; they do not terminate the peer
  session encryption. No anonymity, availability, or traffic-analysis guarantee.
- **Replay and key substitution:** Separate signed signaling domains, expiring
  one-use challenges, fresh admission nonces and channel binding constrain old
  messages and substituted keys. WebRTC binds admission to the offer and answer
  DTLS fingerprints and ICE credentials; native Iroh uses the TLS exporter.
  Admission precedes attachment. Compare invitation keys out of band; these
  checks cannot fix approval of the wrong key. This is source and existing-test
  evidence, not a live malicious relay or rendezvous test.
- **Approved Peers and dissemination:** An approved Peer can retain and share
  received history. ACLs gate sessions, not the origin or onward delivery of
  history. Separate both namespace and stores for isolated groups. Revocation
  gates later local work, not a commit already issued or data already delivered.
- **Local keys and rollback:** The browser protects trust in IndexedDB with a
  non-extractable origin key and a Web Lock, not against same-origin code or
  browser-profile rollback. Native recovery needs a retained revision floor;
  browser recovery needs the intended exact receipt. A Service Node can withhold
  or delete that revision. Old receipts or missing floors cannot detect all
  rollback. New Endpoint approval is independent of restore.
- **Public errors and logs:** Reviewed explicit logging in the Chain SDK,
  browser trust/transport, vault worker and backup paths, and public admission
  and rendezvous error mappings. No explicit emission of private keys,
  signatures, tokens, vault secrets, plaintext or ciphertext payloads was found
  in those sinks. Admission returns generic denial; direct wait status does not
  identify which remote ACL check failed. Backup UI reports generic failures.
  Direct UI can display local exception messages. This does not cover dependency
  debug logs, browser consoles under all failures, proxies, or deployment logs.
  Signed bodies and opaque payloads must not be logged by those operators. The
  end-to-end log check remains open.

### Qualification record

- This worktree: `cargo test --locked -p of-chain-sdk --test sql` passed 9 tests
  after the integration merge. This is a controlled-channel contract check.
- Prior targeted evidence: 07 records both SQL offerer roles with direct ICE
  and local UDP TURN on Linux Chromium 158; 11 records KV on Chromium 159 with
  direct and local TURN using out-of-band SDP. 12 records direct local Chromium
  filesystem pulls into IndexedDB/OPFS only. 10 records a real Linux Full/FUSE
  native process run; this is not Installation filesystem qualification.
- Review-fix logs from `1f83f75b` and `da82fd0a`: four production direct vault
  cases, one real Storage encrypted-history case, and one real-Node backup case
  passed. The latest Storage run supersedes the earlier attach-wait failure.
  The logs also record 13 focused app tests, 128 SDK tests (source and emitted
  JS), successful WASM and app builds, and a focused Clippy warning
  (`future_not_send`). App type check still reports five errors in
  `vite.config.ts` and `NewItemMenu.svelte`; workspace format reports existing
  owner-composition differences. The filtered `sql-publication.log` ran zero
  tests and is not evidence. Full current package and platform matrices were
  not run in this worktree.

### Final checks (`0b0b4d7a`)

- **01 — Password Manager:** `vitest run --maxWorkers=2` passed 135 tests in
  17 Chromium files, with two opt-in skips. Both skipped cases passed in
  `VITE_DIRECT_VAULT_SYNC=1 vitest run src/lib/vault/chain-trust-backup.test.ts`
  (3 passed). The first suite launch failed to resolve `@ofsdk/sql` and
  `@ofsdk/sdk`; the rerun used the missing prepared workspace outputs.
- **01 — Real Storage:** `playwright test --config playwright.sync.config.ts`
  passed the encrypted upload, edit, sign-out, clean-profile restore, and
  offline merge case against a fresh unified Node. The opt-in run of the same
  config passed explicit ChainTrust backup and restore under a new Endpoint.
  These runs reused the review worktree's `unified-server`, generated workspace
  outputs, and WASM. The review revision `da82fd0a` and this base differ only
  in Markdown. The app and test source ran from the final-checks worktree.
- **05 — Normal app path:** `DirectSync.svelte` calls `syncCoordinator.startDirect`,
  which calls `Pairing.attach`. After local approval, the offerer starts without
  a positive presence check and the answerer polls for an offer. The loop uses
  timers and checks `navigator.onLine`; it has no local-commit, wake, or focus
  listener. The layout's focus and `pageshow` handlers check vault inactivity;
  the SDK's event-driven SQL scheduler is used for Storage, not this path.
  Explicit **Approve peer and start** is wired. Commit, wake, and focus do not
  trigger a Direct Chain attempt: 05 remains open. The opt-in `vite build` and
  `playwright test --config playwright.direct-sync.config.ts --workers=1`
  passed (4 cases), including offline edits and timer-driven reconnect. That
  does not prove event-driven scheduling.
- **Native Linux:** `cargo test --locked -p of-chain-sdk --test sql` passed 9.
  `cargo test --locked -p of-chain-sdk --features native --test native` passed
  16 by default. Separately ran the ignored SQL and KV restart process tests
  and the real Full/FUSE offline-mutation process test in an isolated, unlocked
  Linux Secret Service session: 3 passed. The ignored
  `rendezvous::discovery_and_recovery_reconcile_sql_over_relay_only` passed with
  a separate local Iroh relay 1.4.1 and direct IP transports disabled. Initial
  native and SQL build attempts timed out; both completed on retry.
- **Still open:** 04 does not yet cover the full send/receive/apply fence on
  existing connections after revocation or deactivation. 09 still needs
  complete pre-exchange attachment rejection (kind, ID, namespace, version),
  active-session fences, and frame/inventory/session/queue bounds plus close
  before retry. The final runs did not repeat the standalone offline or
  extension suites, the browser SQL/KV/filesystem transport matrices, package
  type check, workspace format, broader lint/Clippy, feature powersets, or
  CRAP. End-to-end log and error audit and broad obsolete-code cleanup remain
  open. The rejected Iroh browser probe remains a fixture. These checks do not
  qualify WAN/NAT, other platforms, or Installation M3.

### Ticket 05 follow-up

The app scheduling gap above is closed. See [05](05-chain-rendezvous-presence.md) for the no-presence and cleanup acceptance. The opt-in production build, five Direct Chain Chromium acceptance cases, 55 focused Chromium Vitest cases, and the real-Node Storage Chromium case passed. `svelte-check` still reports the same five errors in unchanged files. No other qualification gap was closed by this change.
