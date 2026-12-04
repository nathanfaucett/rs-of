# 01: Store SQL Replicas at the Device-configured root

Status: ready-for-agent

**What to build:** An operator sets the local Replica root in Device configuration. Unified and standalone use the same SQL Replica layout and open each copy through `ofdb-sql`. Password Manager still syncs by name and can restore the encrypted vault in a fresh browser without knowing the server path.

**Blocked by:** None (can start immediately).

- [ ] In either deployment, an authorized SQL upload or native sync writes only the canonical per-Resource SQL file, outside the shared Node store. A restart reopens the same copy. Two authorized Devices can use different roots for the same Resource.
- [ ] The path uses validated User subject, Application ID, and Resource ID. Catalog reads, denied requests, and invalid paths do not create a Replica. An unavailable root or missing retained copy returns an error without writes to another location.
- [x] Remove shared-host SQL Replica opens, standalone SQL placement, and generation-based SQL paths from the current flow. Preserve cleanup and stale-handle fencing on deselection, deletion, and reselection. Keep control state separate.
- [ ] Fresh stores only. Reject recognized incompatible state without changing it. No migration, version selector, fallback, or change to browser vault data, Resource identity, or sync protocol.
- [ ] Verify both deployment modes through the owner contracts. Run the real-backend Password Manager flow with a configured root: offline use, first upload, ciphertext on the server, restart, and restore and unlock in a fresh browser.

Advances M2: Single-Node encrypted synchronization.

## Comments

Work status: in progress. Storage owner tests and the focused shared-control native test passed. The Create browser test timed out at `/setup/node` before vault sync. The runtime rejects a replaced root while running; it does not bind the root to a persistent volume identity across restarts.
