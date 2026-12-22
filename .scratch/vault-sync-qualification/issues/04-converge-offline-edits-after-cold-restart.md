# 04: Converge offline edits after a cold restart

Status: ready-for-agent

Work status: Resolved

**Spec:** [Vault sync qualification](../spec.md) · [M3](../../../docs/goal.md#m3--two-device-offline-use-and-administration)

**Blocked by:** [03: Open a selected vault from the second Device’s native Replica](03-open-selected-vault-from-native-replica.md).

**What to build:** A User can keep working in the vault on either Installation Device while the Devices are disconnected. The second Device can restart and open the retained vault without the original Node. On reconnect, both Devices receive both edits without a manual merge or sync action.

## Acceptance checks

- [x] Start from the production two-Node workflow with the selected Password Manager vault usable on both Devices. Disconnect native exchange and edit distinct vault items on each Device.
- [x] Cold-restart B from the same data root with A unavailable. Use retained Device state and local authorization. Open and unlock the local vault with its existing password and verify B’s edit. Do not require Join, reselection, online sign-in, or user repair.
- [x] Restore connectivity and verify both Devices show both edits. Reconnect resumes the existing authorized exchange automatically. Users do not need to start a merge or enter a new Room code.
- [x] Include cold restart and native convergence in the CI command. The scenario must observe both Devices, not an A-only browser merge or a fixture restart.
- [ ] Verify hosted execution of the cold restart and native convergence scenario.

## Limits

No new offline sign-in method, conflict-resolution UI, or continuous delivery promise. Revocation behavior is part of ticket 05 and is not a blocker for this ticket.

## Comments

The recorded local Chromium restart run passed. It checks disconnected writes on A and B, retained native SQL data after B restarts with A down, and lock/unlock in the existing Password Manager profile without new sign-in. A separate SQL probe uses an unexpired token; this is not clean-profile offline sign-in. After reconnect, fresh profiles on both paths see both edits. Hosted execution is not verified.
