# 05: Stop replication after deselection or learned revocation

Status: ready-for-agent

**Spec:** [Vault sync qualification](../spec.md) · [M3](../../../docs/goal.md#m3--two-device-offline-use-and-administration)

**Blocked by:** [03: Open a selected vault from the second Device’s native Replica](03-open-selected-vault-from-native-replica.md). Ticket 04 is not required.

**What to build:** An administrator can change Resource placement or withdraw Device approval from Management. Each action states what it stops. Learned revocation prevents later native exchanges without implying that an existing copy was erased.

## Acceptance checks

- [ ] Start from the production two-Node workflow with a usable vault on B. Make **Deselect Resource** and **Revoke Device** easy to find in their respective views. Explain the different consequences at the action; do not require entering Resource IDs or running a separate sync command.
- [ ] Deselect the exact vault from B. Verify that later vault changes do not replicate while the Resource remains live and B stays approved. Restore Selection and verify that exchange resumes automatically.
- [ ] Revoke B through Device administration. After the revocation is learned, verify that later changes do not cross in either direction. Do not conflate Device revocation with Resource Grant revocation or Resource deletion.
- [ ] Verify that B’s existing local vault still unlocks offline. The UI states that copies already delivered are not erased and does not claim immediate enforcement on an offline Device.
- [ ] Run these cases in the production native CI checks. Observe policy state and later exchange outcomes rather than treating a fixed wait or an unchanged row alone as proof.

## Limits

No remote erasure, immediate global revocation, or change to shared-vault grants.
