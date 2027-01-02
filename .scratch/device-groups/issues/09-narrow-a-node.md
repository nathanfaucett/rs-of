# 09: Delete data when a Node is narrowed

Status: ready-for-agent

Work status: implemented; 08 added the accounts and keys

Blocked by: 05

Spec: [One way to handle devices](../spec.md)

## What to build

When an administrator limits a Node, it frees the data outside the new rule without losing the only copy.

## Acceptance checks

- [x] The Node deletes a Resource only after another trusted Node confirms that it holds the same history and, for filesystems, the same content.
- [x] If no Node confirms, the copy stays and the UI shows a warning. Deletion completes later when one does.
- [x] A write that arrives during the check is not lost. A restart resumes the work.
- [x] A Passthrough copy does not count as holding content.
- [x] A newly narrowed Node also deletes accounts and keys, if it had them. At least one Node keeps everything.

## Scope and evidence

Deletion affects local copies only and creates no Tombstone.

## Comments

### From 05

- A narrower rule stops sync and keeps the data on both Nodes. The Resource also stays in the Node's own inventory, so the Node can still name what lies outside its rule.
- The code that retires a local copy is kept for this ticket and has no production caller now: `reconcile_selected_copies`, `reconcile_kv_selected_copies` and `remove_unselected_projected_resources` in `storage-service`, with `local_copy.rs`. Use it or delete it. The names still say "selected".
- `hold_content` in `data-node` keeps trying to fetch missing File System content for a Resource that a rule now excludes, with a delay of up to 30 seconds. Stop it when the copy is retired.
- Two Nodes with a rule never exchange with each other. Only a full Node can confirm that it holds a copy.

### Work done

Branch `feat/free-narrowed-data`. The guide to the protocol is in `services/data-node/README.md`, "How a Node frees a copy".

- The narrowed Node sends its exact history to a full Node over the authenticated Node connection. The full Node confirms only if its history contains all of it, both Nodes have the same group revision, and the rule still excludes the Resource. For a File System it also reads and hashes all content again.
- The narrowed Node then takes exclusive access to the store, compares the history with the confirmed one, checks the group again under the group lock, and records the decision on disk. Only then does it remove files.
- A stop before the record leaves the complete copy. A stop after it lets the next start finish the removal without another Node.
- The code named in "From 05" is renamed or deleted. Content fetches run only for Resources inside the rule.
- `Device.holdsDataOutsideRule` in the Device API drives the warning on the Devices page. It is absent until the Node reports for its current rule.

### Evidence

- Real Nodes: `services/data-node/tests/device_service/narrowing.rs`. Browser: `apps/management/tests/devices.spec.ts`. Exact comparison of the confirmed history: the `retire_copy` tests in `storage-service`.
- Mutations: without the history comparison, the `storage-service` tests for SQL and File Systems fail, but the test with concurrent writes on real Nodes still passes. It does not hit that short window. With any content state accepted, the Passthrough test fails.
- At least one Node keeps everything: the Node of the services cannot get a rule and cannot be removed. Tests in `device_service/main.rs` check both.
- Accounts and keys: `a_narrowed_node_frees_its_accounts_only_when_a_full_node_holds_them` and `a_node_serves_accounts_only_after_it_received_them_and_stops_when_it_is_limited` in `services/data-node/tests/device_service/accounts.rs`. Implemented in 08.

### Limits

- Names of SQL databases and KV stores do not sync. If the full Node does not know the name of a live copy, the copy stays.
- Data that never synced before the rule was narrowed stays with its warning. Widen the rule to sync it.
- The warning state is in memory. After a restart it is unknown until the Node reports again.
- A full Node cannot prove that a narrowed Node really deleted a copy. It shows what the Node reports.
- Grant rows stay on the narrowed Node.

### Validation

2027-01-01. Each command ended with exit code 0, except the last one.

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p data-node`, `cargo test -p storage-service -p storage-server -p device-server` and the changed `db` and `fs` crates, `just test-rust`
- `just openapi-check`, `pnpm lint`, `pnpm check`, `pnpm check:docs`, `just test-web`, `just build-apps`, `just test-browser`
- Management `test:controls`, which has the warning on the Devices page
- After the merge of `c0353f363` (an SDK handshake fix, no Rust change): formatting, lint, type check, docs check, the `@ofsdk/sdk` tests, `test:controls` and `cargo test -p data-node --test device_service`
- `just test-sync`: stopped on request before its end. The password manager part (3 tests), the Logger device part (13) and 8 tests of Logger `sync.spec.ts` passed. The other tests of that file have no result.

Left to CI: the rest of `just test-sync`, CRAP and coverage, `just test-extension`, `just test-net-wasm`, and the image, desktop and mobile builds. 07 was not in the integration branch, so nothing was tested with it.
