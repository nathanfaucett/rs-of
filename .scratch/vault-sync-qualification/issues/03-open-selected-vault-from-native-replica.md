# 03: Open a selected vault from the second Device’s native Replica

Status: ready-for-agent

**Spec:** [Vault sync qualification](../spec.md) · [M3](../../../docs/goal.md#m3--two-device-offline-use-and-administration)

**Blocked by:** [01: Restore a browser vault after a production restart](01-restore-browser-vault-after-production-restart.md) and [02: Join an existing Unified Installation](02-join-existing-unified-installation.md).

**What to build:** Once the second Device is approved, the operator selects the vault for that Device. Native Storage starts and transfers it automatically. Password Manager opens and unlocks the vault on the second Device from its native Replica. The User does not enter a Room code, import a backup, or start a manual exchange.

## Acceptance checks

- [ ] Start the authorized local Storage runtime on the joined Node from its retained Device state. Reuse the production Create and Join flows and a real Password Manager vault. Use the public Storage placement contract, not fixture policy or direct writes to the receiving Replica.
- [ ] Select the vault for B in Management. Native replication requires the exact Selection and approval for both endpoints. B receives the selected vault automatically; an unselected control Resource does not arrive.
- [ ] Distinguish desired Selection from confirmed Replica readiness. If readiness is not reported, say so. Do not add a new readiness API or report success just because Selection was saved.
- [ ] On B, open and unlock the vault through the supported local path. Verify with the original Node’s Storage unavailable to the app that it reads the expected items from B, not from a browser restore from A or a Direct browser sync session.
- [ ] Run the two-Node workflow in CI on the named test platform, with the same documented local acceptance entry point. Reuse existing app, SDK, and SQL interfaces wherever possible. Do not add a second identity or reconciliation model.

## Limits

This slice proves first placement and use. Cold restart with the original Node unavailable and offline convergence are part of ticket 04. Placement changes and revocation are part of ticket 05.
