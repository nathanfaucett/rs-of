# 02: Join an existing Unified Installation

Status: ready-for-agent

**Spec:** [Vault sync qualification](../spec.md) · [M3](../../../docs/goal.md#m3--two-device-offline-use-and-administration)

**Blocked by:** None (can start immediately). Use the existing production Create path.

**What to build:** An operator starts Join with one existing Node URL. The joining Node discovers the service addresses and verifies that they belong to the existing Installation. The operator confirms trust and an authorized administrator approves the Device. Join retains the approval without creating another server authority or placing Resources.

## Acceptance checks

- [ ] Start two production Unified Nodes with fresh roots. Create the Installation on A. On B, use the public setup flow to Join A. Do not seed Installation evidence or bypass protected setup, pairing, trust confirmation, or administrator approval.
- [ ] The normal Unified flow does not ask the operator for separate IdP, Device, or Storage URLs. Show that approval is pending, and resume that same Join after approval without asking the operator to re-enter the URL or start again. Keep protected setup codes out of persisted client state.
- [ ] A registers B as an approved Device of the same Installation. B retains that approval after restart. B does not start a second identity or policy authority. Approval does not grant Resource access or create Selection.
- [ ] Verify the public Create → Join → Approve flow against the production processes. If an interface changes, update the public contract and regenerate affected clients. State where Installation Devices differ from Sync Server sign-in and Direct browser sync in the affected setup copy and docs.

## Limits

This slice ends at retained approval. Starting native Storage replication and opening a selected vault are part of ticket 03. No fixture route, compatibility path, or change to independent or desktop setup is required.
