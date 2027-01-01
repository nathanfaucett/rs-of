# 05: Replace Selection with Sync Rules

Status: ready-for-agent

Work status: resolved

Blocked by: 04

Spec: [One way to handle devices](../spec.md)

## What to build

A new Node gets everything by default. An administrator can limit it to chosen Applications, chosen Users, or both, when adding it or later.

## Acceptance checks

- [x] Without a rule, a second Node receives every Resource, including one created after it joined.
- [x] With a rule, it receives only matching Resources. If the rule names Applications and Users, a Resource matches both.
- [x] Both Nodes check the rule before they send and apply. A changed rule takes effect on live exchanges.
- [x] Nodes do not accept group changes from a Node that has a rule.
- [x] The three Selection tables, the `/selections` API, its clients, and its UI are deleted.

## Scope and evidence

Data outside a narrower rule stays on disk until 09. Residency does not change.

## Comments

`NodeGroup` applies the rules. `shares` asks `Group::permits` for the Application and User of a Resource, and both Nodes must match. Three places use it:

- `inventory` sends only identities inside the rule, so a limited Node does not learn that others exist.
- `admit` drops identities that the peer sends outside the rule.
- `access` guards each handshake, frame, send and apply, in both directions.

A committed rule change fences every live session before it is published. Sessions then start again for the Resources that still match.

A Node with a rule receives the group history and sends an empty one. It also refuses to restore a new Node. Full Nodes ignore group history from a limited Node.

Three faults showed up when the tests restarted a limited Node, and are fixed here:

- A refused File System stream closed the connection that all Resources share.
- Two Nodes with different group histories fenced every session once a second. A Node now compares the staged history with its own first.
- Two Nodes that dial each other at the same time could keep different connections. Only the connection that exchanged the group carries Resources, so one direction stayed blocked. The accepting Node now keeps the connection that exchanged the group.

`LocalReplicationAuthorizer` is deleted, because only the group is left behind it. Handlers use `NodeGroup` directly. `DeviceClient` in `data-node`, the replica readiness tracker, `storage.selection.manage`, the `STORAGE_DEVICE_*` settings except `STORAGE_DEVICE_ENDPOINT_ID`, and the unused `NativeReplication*` models went with Selection.

### Validation

Run on 2027-01-01 on Linux, after the last source change.

| Command                                                         | Result                                                                                    |
| --------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| `cargo fmt --all -- --check`                                    | Passed                                                                                    |
| `cargo clippy --workspace --all-targets -- -D warnings`         | Passed                                                                                    |
| `just test-rust`                                                | 1,329 passed, 0 failed, 50 ignored                                                        |
| `pnpm lint`, `pnpm check`, `pnpm check:docs`, `pnpm apps:build` | Passed                                                                                    |
| `pnpm test:packages`                                            | Passed                                                                                    |
| `pnpm test:apps`                                                | Management 64, Password Manager 306 and Pages 3 passed. Two of 110 Logger tests timed out |
| `pnpm --filter @ofsdk/logger run test`                          | 110 passed, two runs in a row on a quiet host                                             |
| `just openapi-check`                                            | Passed, no generated changes                                                              |
| `just test-browser`                                             | SQL 99 (three runs), KV 64, File System 15, SDK 312 and 46, Net 4, shared origin 1 passed |
| `pnpm --filter @ofsdk/management run test:controls`             | 2 passed                                                                                  |
| `pnpm --filter @ofsdk/password-manager run test:sync`           | 3 passed                                                                                  |
| `pnpm --filter @ofsdk/password-manager run test:share`          | 1 passed                                                                                  |
| `just test-extension`                                           | 30 and 1 passed, 1 skipped                                                                |
| `pnpm --filter @ofsdk/logger run test:devices`                  | 13 passed                                                                                 |
| `pnpm --filter @ofsdk/logger run test:sync`                     | 10 passed                                                                                 |

The Logger timeouts came from load: other Rust builds ran at the same time, and each run failed on other tests. This ticket changes no Logger source and no source of its packages.

Two tests failed in an earlier run:

- `stalled_handshake…` used a peer outside the group. `NodeGroup` binds an endpoint that refuses unknown keys, so the connection never opened. The peer is now a member. The old setup had no such check, and its database stream ended at once, so that test did not hold a stalled handshake.
- `an_invitation_works_once…` found a product fault that 04 has too. A dropped pairing offer finished its reply stream before the connection closed, so a Node with a used invitation could read an empty reply and print "Pairing rejected". It failed 10 of 60 runs. `PairingOffer` in `iroh-chain` now closes the connection first. The test then passed 200 of 200 runs, and `an_unanswered_pairing_offer_is_an_error_and_never_an_empty_reply` covers the cause.

`tests/device_service/resources.rs` replaces the deleted Storage tests. No SQL store is blocked by its size any more: a store over the limit of one session (64 MiB) continues in the next session. Only a single row over 4 MiB is refused, at the write.

Not run: CRAP and coverage (CI only), `just test-net-wasm` (needs public relays), container images, and desktop and mobile builds.

Not covered:

- A Node does not send a confirmed Tombstone again after a restart. The deleted test read the stored receipt. Sending it twice has no visible effect.
- A Passthrough Node refuses to serve file content to another Node. Nodes use the same check as Storage, which `filesystem_sync.rs` in `storage-server` covers.

### From 04

- The Device service stores and syncs rules, but nothing applies them. A Node with a rule learns the group and gets no Resources. Remove that block, and the warning in `SyncRuleFields.svelte`, when rules apply.
- A Node with a rule must read the group from full members and never send group changes.
- Rule IDs are only checked for form, count and duplicates. A rule can name an Application or User that does not exist.
- Unified replicates to full members without Selection. `LocalReplicationAuthorizer` still has the Selection mode, `StorageRuntime::set_policy_changes` and `idp_service::ofdb::is_token_state` for it. Only Storage tests use them now. Delete them with Selection, together with `management.replication.*` scopes.
- A connection hint that a joined Node learns is only the address of the Node that invited it. With three Nodes the group has a star shape until each `network.json` lists the others.
