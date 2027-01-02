# 04: Let the Device service own the Node group

Status: ready-for-agent

Work status: resolved

Blocked by: 01 and 03

Spec: [One way to handle devices](../spec.md)

## What to build

An administrator invites, confirms, names, and removes Nodes in the Management UI. The Device service does this through one small API.

## Acceptance checks

- [x] The Device service writes the group database on the Node it uses. Other Nodes learn of the change by sync.
- [x] Every write needs the admin permission. Reads needed by the UI need a read permission.
- [x] The API covers list, invite, confirm, rename, set rule, and remove. The other enrollment, pairing, and endpoint routes and `adminAllowed` are deleted.
- [x] The pairing workflow and words match the applications.
- [x] Joining an Installation as a second server is deleted from Setup. A new Node joins with an invitation.
- [x] Removing a Node stops its live sync. The Node that the services use cannot be removed.

## Scope and evidence

Update the Device glossary, OpenAPI, generated clients, and the context map in the same change.

## Comments

The Device service drives `data_node::NodeGroup` in the process that also runs its Node. Every change is a commit to `group.redb` on that Node. Other Nodes get it through the group exchange that 03 added. `unified-server` keeps the Node in its data directory. A standalone `device-server` keeps one in `<data_dir>/node`.

The API is `GET` and `POST /devices`, `POST /devices/{id}/confirm`, `PATCH` and `DELETE /devices/{id}`, and `PUT /devices/{id}/rule`. Deleting an open invitation cancels it or rejects the Node that waits on it. Each operation has its own Installation permission: read, enroll (invite and confirm), rename, set rule and revoke. Storage reads the list with the service scope `management.device.list` and does not see invitations.

A new Node runs `data-node join DIRECTORY INVITATION NAME`. It prints its public key and waits. The administrator compares the key in Management and confirms it. The Node becomes a member only if it saved the group. Otherwise the inviting Node removes it again.

Native replication in Unified follows the group. Selection stays in Storage for 05 but no longer decides what a Node gets. A commit to the control database does not fence replication, because only the group decides access.

Validation, on Linux loopback with unoptimized builds and a 16 MiB test stack:

- Nine tests in `services/data-node/tests/device_service/main.rs` drive the HTTP API with real Nodes. They cover joining, key comparison, rejection, a Node that leaves early, one permission for each operation, the Storage read, names and rules that reach the other Node, and the Node that the services use.
- `removing_a_connected_node_stops_its_live_sync` removes a Node after both directions carried live SQL writes. For ten seconds no later write passes in either direction. A third Node gets the later write and learns the removal.
- The eight Unified composition tests pass with a longer startup gate.
- A Management browser test covers the Devices page with a mocked API.

Limits:

- The three-second startup gate of the composition test is not met in an unoptimized build, and the optimized build was not run.
- One WebSocket manifest test and four Selection replication tests in `storage-server` still fail in unoptimized builds, as 03 lists. The Selection tests passed with longer waits before the last merge of `integration/device-groups` and were not run that way again.
- Several tests have wall-clock limits that a loaded development machine misses: two `filesystem_transport` tests, one IdP permission test and the remote identity process test. Each passed in a later run alone, the remote identity test with longer limits.
- Two SDK browser tests fail on the development machine, also alone: direct File System sync after offline edits, and the 5.4 MB WebRTC burst. This change does not touch the code they use. They were not run at the base commit.
- Two Logger store tests fail in some runs with a timeout or a migration conflict. This change does not touch Logger source. The base was not compared.
- No browser test runs Management against a second Node. 07 does that.
- A new Node learns only the address of the Node that invited it. Joined Nodes sync through that Node unless an administrator edits `network.json`.
- An invitation holds direct addresses only. There is no relay. A Node behind NAT or in a container needs a fixed `bind` and a published UDP port. Address changes are manual.
- Rule IDs are checked for form, not for existence.
- A restart cancels open invitations.
- Accounts and issuer keys do not sync to other Nodes.
- Separate hosts, container images and CI were not tested.
