# 04: Converge offline edits after a cold restart

Status: ready-for-agent

**Spec:** [Vault sync qualification](../spec.md) · [M3](../../../docs/goal.md#m3--two-device-offline-use-and-administration)

**Blocked by:** [03: Open a selected vault from the second Device’s native Replica](03-open-selected-vault-from-native-replica.md).

**What to build:** A User can keep working in the vault on either Installation Device while the Devices are disconnected. The second Device can restart and open the retained vault without the original Node. On reconnect, both Devices receive both edits without a manual merge or sync action.

## Acceptance checks

- [ ] Start from the production two-Node workflow with the selected Password Manager vault usable on both Devices. Disconnect native exchange and edit distinct vault items on each Device.
- [ ] Cold-restart B from the same data root with A unavailable. Use retained Device state and local authorization. Open and unlock the local vault with its existing password and verify B’s edit. Do not require Join, reselection, online sign-in, or user repair.
- [ ] Restore connectivity and verify both Devices show both edits. Reconnect resumes the existing authorized exchange automatically. Users do not need to start a merge or enter a new Room code.
- [ ] Run the scenario in the production native CI checks. Observe the vault state on both Devices. Do not count a browser merge through the original Storage endpoint or a fixture-only runtime restart as success.

## Limits

No new offline sign-in method, conflict-resolution UI, or continuous delivery promise. Revocation behavior is part of ticket 05 and is not a blocker for this ticket.
